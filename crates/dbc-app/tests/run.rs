mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use datagear::{
    AccessMode, Classified, Column, DriverError, ExecOpts, StatementKind, StatementResult, Value,
};
use datapack::config::parse_profiles;
use datapack::credential::{CredentialKey, MemoryStore, SecretStore, SecretString};
use datapack::guard::App;
use datapack::registry::GearRegistry;
use datapack::session::{RunOutcome, SessionContext};
use dbc_app::editor::{Buffer, EditorMsg, Selection, SelectionKind};
use dbc_app::input::Key;
use dbc_app::{
    Conn, ConnInfo, Effect, Focus, Level, Message, Overlay, OverlayKind, RunChoice, RunState,
    Runtime, State, update,
};
use support::fake_driver::FakeDriver;
use tokio::sync::mpsc;

fn adhoc(sql: &str) -> Vec<Effect> {
    let opts = ExecOpts::default();
    vec![Effect::RunAdhoc {
        text: sql.into(),
        opts,
    }]
}

fn with_sql(sql: &str, driver: &str) -> State {
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Editor;
    s.editor.current_mut().buffer = Buffer::from_text(sql);
    s.conn = Conn::Connected(ConnInfo {
        profile: "dev".into(),
        driver: driver.into(),
        environment: None,
        mode: AccessMode::View,
        max_mode: AccessMode::Edit,
    });
    s
}

fn outcome(sqls: &[&str]) -> RunOutcome {
    let col = Column {
        name: "a".into(),
        type_name: None,
    };
    let res = StatementResult {
        columns: vec![col],
        rows: vec![vec![Value::Int(1)]],
        rows_affected: None,
        truncated: false,
        total_rows: None,
    };
    let statements = sqls
        .iter()
        .enumerate()
        .map(|(index, &sql)| Classified {
            index,
            kind: StatementKind::Read,
            sql: sql.into(),
        })
        .collect();
    RunOutcome {
        results: vec![res; sqls.len()],
        statements,
        login_mode: AccessMode::View,
        approval: None,
        elapsed: Duration::ZERO,
    }
}

#[test]
fn run_and_run_at_cursor_single_selection_and_choice() {
    let now = Instant::now();
    let send = |s: &mut State, m| update(s, m, now);
    let press = |s: &mut State, k| update(s, Message::Key(Key::parse(k).expect("key")), now);

    let mut s = with_sql("SELECT 1", "postgres");
    assert_eq!(send(&mut s, Message::Run), adhoc("SELECT 1"));
    assert_eq!(s.run, RunState::Running { started: now });

    let mut s = with_sql("SELECT 1; SELECT 2", "postgres");
    s.editor.current_mut().buffer.set_selection(Some(Selection {
        anchor: 10,
        head: 18,
        kind: SelectionKind::Char,
    }));
    let fx = send(&mut s, Message::RunAtCursor);
    assert!(fx == adhoc("SELECT 2") && s.overlay_kind() == OverlayKind::None);

    let mut s = with_sql("  -- lead\nSELECT 1; ", "postgres");
    let fx = send(&mut s, Message::RunAtCursor);
    assert!(fx == adhoc("SELECT 1") && s.overlay_kind() == OverlayKind::None);

    let pg = "SELECT 'é表' || $$a;b$$;  -- same\n  -- next\nSELECT 2;\n  -- tail";
    let s1 = "SELECT 'é表' || $$a;b$$";
    let next = pg[..pg.find("-- next").expect("m")].chars().count();
    let in_s2 = pg[..pg.find("SELECT 2").expect("s2")].chars().count() + 2;
    for (pos, idx, want) in [
        (3, 0, s1),
        (s1.chars().count() + 4, 0, s1),
        (next, 1, "SELECT 2"),
        (in_s2, 1, "SELECT 2"),
        (pg.chars().count(), 1, "SELECT 2"),
    ] {
        let mut s = with_sql(pg, "postgres");
        s.editor.current_mut().buffer.set_cursor(pos, None);
        assert!(send(&mut s, Message::RunAtCursor).is_empty());
        assert!(matches!(&s.overlay, Overlay::RunChoice(rc)
            if rc.single_index == idx && rc.total_statements == 2 && rc.selected == 0
                && rc.single == want && rc.sequence == pg));
    }
    let my = "SELECT `a;b`; # comment;\nSELECT 3";
    let mut s = with_sql(my, "mysql");
    let p = my[..my.find("SELECT 3").expect("s3")].chars().count();
    s.editor.current_mut().buffer.set_cursor(p, None);
    assert!(send(&mut s, Message::RunAtCursor).is_empty());
    let Overlay::RunChoice(rc) = &s.overlay else {
        panic!("expected RunChoice")
    };
    assert!(rc.single == "SELECT 3" && rc.single_index == 1 && rc.total_statements == 2);

    let sql = "SELECT 1; SELECT 2";
    let open = || {
        let mut s = with_sql(sql, "postgres");
        s.editor.current_mut().buffer.set_cursor(12, None);
        assert!(send(&mut s, Message::RunAtCursor).is_empty());
        s
    };
    let mut s = open();
    let fx = send(&mut s, Message::ConfirmRunChoice(RunChoice::Single));
    assert!(fx == adhoc("SELECT 2") && s.overlay_kind() == OverlayKind::None);
    let fx = send(&mut open(), Message::ConfirmRunChoice(RunChoice::Sequence));
    assert_eq!(fx, adhoc(sql));
    for &(keys, want) in &[
        (&["1"][..], "SELECT 2"),
        (&["s"], "SELECT 2"),
        (&["enter"], "SELECT 2"),
        (&["2"], sql),
        (&["a"], sql),
        (&["down", "enter"], sql),
    ] {
        let mut s = open();
        let last = keys.iter().fold(Vec::new(), |_, k| press(&mut s, k));
        assert!(last == adhoc(want) && s.overlay_kind() == OverlayKind::None);
    }
    let mut s = open();
    assert!(press(&mut s, "escape").is_empty() && s.overlay_kind() == OverlayKind::None);
    assert_eq!(s.run, RunState::Idle);
}

#[test]
fn run_guards_r3_r4_cancel_and_finished() {
    let now = Instant::now();
    let send = |s: &mut State, m| update(s, m, now);
    for msg in [Message::Run, Message::RunAtCursor, Message::RunSelection] {
        let mut s = with_sql("SELECT 1", "postgres");
        s.run = RunState::Running { started: now };
        s.editor.current_mut().apply(EditorMsg::SelectAll);
        assert!(send(&mut s, msg).is_empty());
        let txt = &s.status.message.as_ref().expect("st").text;
        assert_eq!(txt, "a query is already running — F8 cancels");
    }
    for sql in ["", "  \n\t ", "-- comment\n/* block */"] {
        for msg in [Message::Run, Message::RunAtCursor] {
            let mut s = with_sql(sql, "postgres");
            assert!(send(&mut s, msg).is_empty() && s.status.message.is_some());
        }
    }
    let mut s = with_sql("SELECT 1", "postgres");
    assert!(send(&mut s, Message::RunSelection).is_empty() && s.status.message.is_some());
    assert!(send(&mut s, Message::Cancel).is_empty() && s.status.message.is_some());
    s.run = RunState::Running { started: now };
    assert_eq!(send(&mut s, Message::Cancel), vec![Effect::Cancel]);

    for focus in [Focus::Editor, Focus::Grid] {
        let mut s = with_sql("SELECT 1; UPDATE t SET x = 1", "postgres");
        s.focus = focus;
        s.run = RunState::Running { started: now };
        s.grid.error = Some("stale".into());
        let out = outcome(&["SELECT 1", "UPDATE t"]);
        assert!(send(&mut s, Message::RunFinished(out)).is_empty());
        assert!(s.run == RunState::Idle && s.focus == focus && s.grid.error.is_none());
        let titles: Vec<&str> = s.grid.results.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["1: SELECT", "2: UPDATE"]);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_failed_retains_tabs_and_never_leaks_secret() {
    let (now, secret) = (Instant::now(), "top-s3cr3t-db-pw-99");
    let secrets = Arc::new(MemoryStore::new());
    let key = CredentialKey::new("run-pw").expect("k");
    secrets.set(&key, &SecretString::from(secret)).expect("set");
    let (driver, _) = FakeDriver::new();
    driver.push_result(Err(DriverError::Database {
        code: Some("42601".into()),
        message: "syntax error".into(),
    }));
    let mut registry = GearRegistry::new();
    registry.register(Arc::new(driver));
    let ctx = SessionContext {
        registry,
        secrets,
        vault: None,
        idle_revert: Duration::from_mins(1),
        runtime_dir: std::env::temp_dir().join("dbc-app-run-test"),
    };
    let rt = Runtime::new(tokio::runtime::Handle::current(), ctx, App::Studio);
    let toml = "[[connection]]\nname='dev'\ndriver='fake'\nhost='db.example'\ncredential={kind='keyring',key='run-pw'}";
    let profile = parse_profiles(toml).expect("toml").connections.remove(0);
    let (tx, mut rx) = mpsc::unbounded_channel();
    rt.spawn(Effect::Connect { profile }, tx.clone());
    assert!(matches!(rx.recv().await, Some(Message::Connected(_))));

    let mut s = with_sql("SELECT 1", "fake");
    let _ = update(&mut s, Message::RunFinished(outcome(&["SELECT 1"])), now);
    for e in update(&mut s, Message::Run, now) {
        rt.spawn(e, tx.clone());
    }
    let msg = rx.recv().await.expect("c");
    assert!(matches!(msg, Message::RunFailed(_)));
    let _ = update(&mut s, msg, now);

    let err = s.grid.error.as_deref().expect("grid error");
    assert!(s.run == RunState::Idle && s.grid.results.len() == 1);
    assert!(err.contains("syntax error") && !err.contains(secret));
    let st = s.status.message.as_ref().expect("status");
    assert!(st.level == Level::Error && st.text == err && !format!("{s:?}").contains(secret));
}
