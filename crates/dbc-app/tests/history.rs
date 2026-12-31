mod support;

use std::{collections::BTreeMap, fs, path::PathBuf, sync::Arc, time::Duration, time::Instant};

use datagear::{AccessMode, ExecOpts, TlsMode, sql::SqlDialect};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::credential::MemoryStore;
use datapack::guard::App;
use datapack::history::{HistoryEntry, HistoryOutcome as Ho, HistoryStore};
use datapack::registry::GearRegistry;
use datapack::script::{TrustStore, load_script, prepare};
use datapack::session::SessionContext;
use dbc_app::command::{Args, CommandId, to_message};
use dbc_app::editor::TabOrigin;
use dbc_app::input::{Key, KeyCode};
use dbc_app::{Effect, Message, Overlay, OverlayKind, Runtime, State, update};
use secrecy::SecretString;
use support::fake_driver::FakeDriver;
use tokio::sync::mpsc;

fn profile(name: &str, history: bool) -> ConnectionProfile {
    ConnectionProfile {
        name: name.into(),
        driver: "fake".into(),
        host: Some("h".into()),
        port: None,
        database: Some("app".into()),
        user: Some("alice".into()),
        environment: Some("prod".into()),
        default_mode: AccessMode::View,
        max_mode: AccessMode::Edit,
        db_guard: true,
        tls: TlsMode::VerifyFull,
        credential: CredentialRef::None,
        mode_credentials: BTreeMap::new(),
        ssh: None,
        history,
    }
}

fn runtime(history_path: Option<PathBuf>) -> Runtime {
    let (driver, _) = FakeDriver::new();
    let mut registry = GearRegistry::new();
    registry.register(Arc::new(driver));
    let ctx = SessionContext {
        registry,
        secrets: Arc::new(MemoryStore::new()),
        vault: None,
        idle_revert: Duration::from_mins(5),
        runtime_dir: std::env::temp_dir().join("dbc-app-history-test"),
    };
    Runtime::new(tokio::runtime::Handle::current(), ctx, App::Studio)
        .with_history_path(history_path)
}

async fn recv(rx: &mut mpsc::UnboundedReceiver<Message>) -> Message {
    tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("timeout")
        .expect("closed")
}

async fn run_adhoc(
    rt: &Runtime,
    name: &str,
    history: bool,
    sql: &str,
) -> (Message, mpsc::UnboundedReceiver<Message>) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let p = profile(name, history);
    rt.spawn(Effect::Connect { profile: p }, tx.clone());
    assert!(matches!(recv(&mut rx).await, Message::Connected(_)));
    let opts = ExecOpts::default();
    rt.spawn(
        Effect::RunAdhoc {
            text: sql.into(),
            opts,
        },
        tx,
    );
    (recv(&mut rx).await, rx)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opted_out_profile_writes_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("history.jsonl");
    let rt = runtime(Some(path.clone()));
    let (msg, _) = run_adhoc(&rt, "private-db", false, "SELECT 1;").await;
    assert!(matches!(msg, Message::RunFinished(_)));
    assert!(!path.exists(), "opted-out profile wrote history");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_run_records_approval_without_secret() {
    let dir = tempfile::tempdir().expect("dir");
    let lib = dir.path().join("team");
    fs::create_dir(&lib).expect("mkdir");
    let script_path = lib.join("cleanup.sql");
    let src = "-- dbc:script\n-- name = \"Cleanup\"\n-- dialect = \"postgres\"\n\
        -- [vars.NAME]\n-- type = \"text\"\n-- [vars.TOKEN]\n-- type = \"text\"\n-- secret = true\n\
        DELETE FROM sessions WHERE name = {{NAME}} AND token = {{TOKEN}};\n";
    fs::write(&script_path, src).expect("script");

    let d = SqlDialect::postgres();
    let fp = prepare(load_script(src, &d).expect("load"), &d).expect("prep");
    let appr = format!(
        "[[approval]]\nscript = \"cleanup.sql\"\nfingerprint = \"{}\"\n\
         modes = [\"view\"]\nconnections = [\"prod\"]\n\
         approved_by = \"Chad Eldridge\"\napproved_at = 2026-12-10T00:00:00Z\n",
        fp.fingerprint()
    );
    fs::write(lib.join("approvals.toml"), &appr).expect("approvals");
    let settings = dir.path().join("settings.toml");
    fs::write(&settings, "[scripts]\nlibraries = [\"team\"]\n").expect("settings");
    let trust = dir.path().join("trust.toml");
    TrustStore::open(&trust, None)
        .expect("open")
        .trust(&lib, &appr)
        .expect("trust");
    let hist = dir.path().join("history.jsonl");

    let rt = runtime(Some(hist.clone()))
        .with_settings_path(Some(settings))
        .with_trust_path(Some(trust));
    let (tx, mut rx) = mpsc::unbounded_channel();
    rt.spawn(
        Effect::Connect {
            profile: profile("prod", true),
        },
        tx.clone(),
    );
    assert!(matches!(recv(&mut rx).await, Message::Connected(_)));
    let inputs = BTreeMap::from([
        ("NAME".into(), SecretString::from("alice")),
        ("TOKEN".into(), SecretString::from("s3cr3t-token-val")),
    ]);
    let effect = Effect::RunScript {
        script_id: "team/cleanup".into(),
        path: script_path,
        inputs,
        opts: ExecOpts::default(),
    };
    rt.spawn(effect, tx.clone());
    let Message::ScriptRunFinished { script_id, outcome } = recv(&mut rx).await else {
        panic!("expected ScriptRunFinished");
    };
    assert_eq!(script_id, "team/cleanup");
    assert!(outcome.approval.is_some());

    let raw = fs::read_to_string(&hist).expect("read");
    for needle in [
        r#""approved_by":"Chad Eldridge""#,
        r#""verified":true"#,
        r#""script":"team/cleanup""#,
        r#""name":"TOKEN","value":null,"secret":true"#,
    ] {
        assert!(raw.contains(needle), "missing {needle} in {raw}");
    }
    assert!(!raw.contains("s3cr3t-token-val"), "secret leaked: {raw}");

    rt.spawn(Effect::LoadHistory, tx);
    let Message::HistoryLoaded(entries) = recv(&mut rx).await else {
        panic!("expected HistoryLoaded");
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].approved_by.as_deref(), Some("Chad Eldridge"));
    assert_eq!(entries[0].verified, Some(true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn denial_recorded() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("history.jsonl");
    let rt = runtime(Some(path.clone()));
    let (msg, _) = run_adhoc(&rt, "prod", true, "DELETE FROM users;").await;
    assert!(matches!(msg, Message::RunFailed(_)));

    let entries = HistoryStore::open(path).recent(10).expect("recent");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].sql, "DELETE FROM users;");
    assert!(matches!(entries[0].outcome, Ho::Denied { .. }));
    assert!(entries[0].vars.is_empty());

    let bad = runtime(Some(dir.path().to_path_buf()));
    let (msg, mut rx) = run_adhoc(&bad, "prod", true, "SELECT 1;").await;
    assert!(matches!(msg, Message::RunFinished(_)));
    assert!(matches!(recv(&mut rx).await, Message::SetStatus(_)));
}

#[test]
fn enter_opens_sql_in_tab() {
    let now = Instant::now();
    let mut state = State::new(Vec::new(), App::Studio);
    let open = to_message(CommandId::History, &Args::default()).expect("cmd");
    assert_eq!(update(&mut state, open, now), vec![Effect::LoadHistory]);

    let entries = [
        ("2026-12-10T12:05:00Z", "SELECT id FROM orders\nLIMIT 5;", 5),
        ("2026-12-10T12:00:00Z", "SELECT * FROM users;", 12),
    ]
    .into_iter()
    .map(|(at, sql, rows)| HistoryEntry {
        at: at.into(),
        connection: "prod".into(),
        login_mode: AccessMode::View,
        sql: sql.into(),
        script: None,
        fingerprint: None,
        approved_by: None,
        verified: None,
        vars: Vec::new(),
        outcome: Ho::Ok { rows },
        elapsed_ms: 8,
    })
    .collect();
    let _ = update(&mut state, Message::HistoryLoaded(entries), now);
    assert_eq!(state.overlay_kind(), OverlayKind::History);

    for ch in "/users".chars() {
        let k = Key::plain(KeyCode::Char(ch));
        assert!(update(&mut state, Message::Key(k), now).is_empty());
    }
    let before = state.editor.tabs.len();
    let enter = Key::plain(KeyCode::Enter);
    assert!(update(&mut state, Message::Key(enter), now).is_empty());
    assert_eq!(state.overlay, Overlay::None);
    assert_eq!(state.editor.tabs.len(), before + 1);
    let tab = &state.editor.tabs[state.editor.active];
    assert_eq!(tab.origin, TabOrigin::Scratch);
    assert_eq!(tab.editor.buffer.text(), "SELECT * FROM users;");
}
