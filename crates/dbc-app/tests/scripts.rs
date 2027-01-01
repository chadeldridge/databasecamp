use std::path::{Path, PathBuf};
use std::time::Instant;

use datapack::guard::App;
use datapack::script::{
    LibraryKind, LibraryRef, LibraryScript, LoadedLibrary, TrustState, parse_approvals,
    parse_script,
};
use dbc_app::input::{Key, KeyCode, Modifiers};
use dbc_app::settings::{ScriptSettings, Settings};
use dbc_app::{Effect, Level, Message, Overlay, OverlayKind, RunState, State, update};

fn sample_approval_toml() -> &'static str {
    r#"
[[approval]]
script = "report.sql"
fingerprint = "sha256:0000000000000000000000000000000000000000000000000000000000000000"
modes = ["view"]
connections = ["prod"]
approved_by = "Alice"
approved_at = 2026-12-10T00:00:00Z
"#
}

#[test]
fn libraries_loaded_sets_state_and_approvals() {
    let mut state = State::new(vec![], App::Studio);
    state.scripts.loading = true;

    let approvals_src = sample_approval_toml();
    let approvals = parse_approvals(approvals_src).expect("valid approval toml");
    let script_file = parse_script("SELECT 1;").expect("valid script");

    let lib = LoadedLibrary {
        lib: LibraryRef {
            label: "personal".to_owned(),
            dir: PathBuf::from("/data/scripts"),
            kind: LibraryKind::Personal,
        },
        scripts: vec![LibraryScript {
            id: "personal/report".to_owned(),
            path: PathBuf::from("/data/scripts/report.sql"),
            file: Ok(script_file),
        }],
        trust: TrustState::Personal,
        approvals,
        approvals_src: Some(approvals_src.to_owned()),
        approvals_error: None,
    };

    let effects = update(
        &mut state,
        Message::LibrariesLoaded(vec![lib]),
        Instant::now(),
    );

    assert!(effects.is_empty());
    assert!(!state.scripts.loading);
    assert_eq!(state.scripts.approvals.len(), 1);
    assert_eq!(state.scripts.libraries.len(), 1);

    let (found_lib, found_script) = state
        .scripts
        .find("personal/report")
        .expect("script should be found by id");
    assert_eq!(found_lib.lib.label, "personal");
    assert_eq!(found_script.id, "personal/report");
    assert!(state.scripts.find("personal/missing").is_none());
}

#[test]
fn settings_library_dirs_expand() {
    let settings = Settings {
        scripts: ScriptSettings {
            libraries: vec![
                PathBuf::from("~/a"),
                PathBuf::from("rel"),
                PathBuf::from("/abs/lib"),
                PathBuf::from("~"),
            ],
        },
        ..Settings::default()
    };

    let dirs = settings.library_dirs_with_home(Path::new("/cfg"), Some(Path::new("/h")));
    assert_eq!(
        dirs,
        vec![
            PathBuf::from("/h/a"),
            PathBuf::from("/cfg/rel"),
            PathBuf::from("/abs/lib"),
            PathBuf::from("/h"),
        ]
    );

    let no_home = settings.library_dirs_with_home(Path::new("/cfg"), None);
    assert_eq!(
        no_home,
        vec![
            PathBuf::from("~/a"),
            PathBuf::from("/cfg/rel"),
            PathBuf::from("/abs/lib"),
            PathBuf::from("~"),
        ]
    );
}

#[test]
fn started_emits_load_libraries() {
    let mut state = State::new(vec![], App::Studio);
    assert!(!state.scripts.loading);

    let effects = update(&mut state, Message::Started, Instant::now());

    assert!(state.scripts.loading);
    assert_eq!(effects, vec![Effect::LoadLibraries]);
}

fn ok_lib(label: &str, id: &str, sql: &str, src: Option<String>) -> LoadedLibrary {
    let (kind, trust) = if label == "personal" {
        (LibraryKind::Personal, TrustState::Personal)
    } else {
        (LibraryKind::Shared, TrustState::Untrusted)
    };
    let approvals = src
        .as_deref()
        .map_or_else(datapack::script::ApprovalsFile::default, |s| {
            parse_approvals(s).expect("approvals")
        });
    let path = PathBuf::from(format!("/{label}/{id}.sql"));
    let script = LibraryScript {
        id: id.into(),
        path,
        file: Ok(parse_script(sql).expect("script")),
    };
    LoadedLibrary {
        lib: LibraryRef {
            label: label.into(),
            dir: PathBuf::from(format!("/{label}")),
            kind,
        },
        scripts: vec![script],
        trust,
        approvals,
        approvals_src: src,
        approvals_error: None,
    }
}

fn two_libs_state() -> State {
    let mut s = State::new(vec![], App::Studio);
    let libs = vec![
        ok_lib("personal", "personal/monthly", "SELECT 1;", None),
        ok_lib("team", "team/find-person", "SELECT 2;", None),
    ];
    let _ = update(&mut s, Message::LibrariesLoaded(libs), Instant::now());
    s
}

fn open_browser(s: &mut State) {
    let args = dbc_app::command::Args::default();
    let msg = dbc_app::command::to_message(dbc_app::command::CommandId::Scripts, &args).expect("c");
    assert!(update(s, msg, Instant::now()).is_empty());
    assert_eq!(s.overlay_kind(), dbc_app::OverlayKind::ScriptBrowser);
}

#[test]
fn typing_filters() {
    use dbc_app::input::{Key, KeyCode};
    let mut s = two_libs_state();
    open_browser(&mut s);
    for ch in ['f', 'p'] {
        let _ = update(
            &mut s,
            Message::Key(Key::plain(KeyCode::Char(ch))),
            Instant::now(),
        );
    }
    assert!(matches!(
        &s.overlay,
        dbc_app::Overlay::ScriptBrowser(b)
            if b.query == "fp" && b.selected == 0 && b.matches.first() == Some(&1)
    ));
    let bs = Message::Key(Key::plain(KeyCode::Backspace));
    let _ = update(&mut s, bs, Instant::now());
    assert!(matches!(&s.overlay, dbc_app::Overlay::ScriptBrowser(b) if b.query == "f"));
    let esc = Message::Key(Key::plain(KeyCode::Esc));
    let _ = update(&mut s, esc, Instant::now());
    assert_eq!(s.overlay_kind(), dbc_app::OverlayKind::None);
}

#[test]
fn enter_opens_tab_with_origin() {
    use datagear::{AccessMode, sql::SqlDialect};
    use datapack::script::{load_script, prepare};
    use dbc_app::editor::TabOrigin;
    use dbc_app::input::{Key, KeyCode};
    let mut s = two_libs_state();
    open_browser(&mut s);
    let _ = update(
        &mut s,
        Message::Key(Key::plain(KeyCode::Down)),
        Instant::now(),
    );
    let enter = Message::Key(Key::plain(KeyCode::Enter));
    assert!(update(&mut s, enter.clone(), Instant::now()).is_empty());
    assert_eq!(s.overlay_kind(), dbc_app::OverlayKind::None);
    let tab = &s.editor.tabs[s.editor.active];
    let expected = TabOrigin::Script {
        id: "team/find-person".into(),
        path: "/team/team/find-person.sql".into(),
        approved_fps: vec![],
    };
    assert_eq!(tab.origin, expected);
    assert_eq!(tab.editor.buffer.text(), "SELECT 2;");

    let (sql, d) = ("SELECT 42;", SqlDialect::postgres());
    let fp = prepare(load_script(sql, &d).expect("load"), &d)
        .expect("prep")
        .fingerprint()
        .clone();
    let appr = format!(
        "[[approval]]\nscript = \"a.sql\"\nfingerprint = \"{fp}\"\nmodes = [\"view\"]\n\
         connections = [\"prod\"]\napproved_by = \"Alice\"\napproved_at = 2026-12-10T00:00:00Z\n"
    );
    let mut c = State::new(vec![], App::Studio);
    c.conn = dbc_app::Conn::Connected(dbc_app::ConnInfo {
        profile: "prod".into(),
        driver: "postgres".into(),
        environment: Some("prod".into()),
        mode: AccessMode::View,
        max_mode: AccessMode::Admin,
    });
    let p = ok_lib("personal", "personal/a", sql, Some(appr));
    let _ = update(&mut c, Message::LibrariesLoaded(vec![p]), Instant::now());
    open_browser(&mut c);
    let _ = update(&mut c, enter, Instant::now());
    assert_eq!(
        c.editor.tabs[c.editor.active].origin,
        TabOrigin::Script {
            id: "personal/a".into(),
            path: "/personal/personal/a.sql".into(),
            approved_fps: vec![fp],
        }
    );
}

#[test]
fn errored_script_cannot_open() {
    use dbc_app::input::{Key, KeyCode};
    let mut s = State::new(vec![], App::Studio);
    let err = "invalid script header: missing field `name` (line 2)";
    let mut p = ok_lib("personal", "personal/broken", "SELECT 1;", None);
    p.scripts[0].file = Err(err.into());
    let _ = update(&mut s, Message::LibrariesLoaded(vec![p]), Instant::now());
    open_browser(&mut s);
    let tabs = s.editor.tabs.len();
    let enter = Message::Key(Key::plain(KeyCode::Enter));
    assert!(update(&mut s, enter, Instant::now()).is_empty());
    assert_eq!(s.overlay_kind(), dbc_app::OverlayKind::ScriptBrowser);
    assert_eq!(s.editor.tabs.len(), tabs);
    assert!(
        s.status
            .message
            .as_ref()
            .expect("notice")
            .text
            .contains(err)
    );
}

#[test]
fn reload_scripts_emits_load_libraries() {
    use dbc_app::command::{self, Args, CommandId};
    let mut s = State::new(vec![], App::Studio);
    let msg = command::to_message(CommandId::ReloadScripts, &Args::default()).expect("reload");
    assert_eq!(
        update(&mut s, msg, Instant::now()),
        vec![Effect::LoadLibraries]
    );
    assert!(s.scripts.loading);
    assert!(command::spec(CommandId::Scripts).scout);
    assert!(command::spec(CommandId::ReloadScripts).scout);
    assert!(command::spec(CommandId::RunScript).scout);
}

fn send(s: &mut State, msg: Message) -> Vec<Effect> {
    update(s, msg, Instant::now())
}

fn type_str(s: &mut State, text: &str) {
    for c in text.chars() {
        assert!(send(s, Message::Key(Key::plain(KeyCode::Char(c)))).is_empty());
    }
}

fn open_form(id: &str, sql: &str) -> State {
    let mut s = State::new(vec![], App::Studio);
    let lib = ok_lib("personal", id, sql, None);
    let _ = send(&mut s, Message::LibrariesLoaded(vec![lib]));
    assert!(send(&mut s, Message::RunScript(Some(id.into()))).is_empty());
    s
}

#[test]
fn form_validates_before_run() {
    let sql = "-- dbc:script\n-- name = \"n\"\n-- [vars.N]\n-- type = \"integer\"\nSELECT {{N}};\n";
    let mut s = open_form("personal/num", sql);
    assert_eq!(s.overlay_kind(), OverlayKind::VarForm);
    type_str(&mut s, "12x");
    assert!(send(&mut s, Message::Key(Key::plain(KeyCode::Enter))).is_empty());
    let want = Some("the value for variable N is not a valid Integer");
    let Overlay::VarForm(f) = &s.overlay else {
        panic!("VarForm")
    };
    assert_eq!((f.focus, f.fields[0].error.as_deref()), (0, want));
}

#[test]
fn default_applies_when_field_untouched() {
    use datagear::template::{ParamValue, bind};
    let sql = "-- dbc:script\n-- name = \"d\"\n-- [vars.DAY]\n-- type = \"date\"\n-- default = \"2020-01-01\"\nSELECT {{DAY}};\n";
    let mut s = open_form("personal/day", sql);
    let Overlay::VarForm(ref mut form) = s.overlay else {
        panic!("VarForm")
    };
    assert!(form.validate());
    let inputs = form.inputs();
    assert!(inputs.is_empty());
    let d = datagear::sql::SqlDialect::postgres();
    let loaded = datapack::script::load_script(sql, &d).expect("load");
    let bound = bind(&loaded.parameterized, &loaded.file.vars, &inputs).expect("bind");
    assert!(matches!(bound.as_slice(), [ParamValue::Date(x)] if x == "2020-01-01"));
}

#[test]
fn form_emits_run_with_secret_inputs() {
    use secrecy::ExposeSecret;
    let sql = "-- dbc:script\n-- name = \"a\"\n-- [vars.NAME]\n-- type = \"text\"\n-- [vars.PW]\n-- type = \"text\"\n-- secret = true\nSELECT {{NAME}}, {{PW}};\n";
    let mut s = open_form("personal/auth", sql);
    type_str(&mut s, "alice");
    let _ = send(&mut s, Message::Key(Key::plain(KeyCode::Tab)));
    type_str(&mut s, "pw");
    assert!(!format!("{s:?}").contains("pw"), "state leaked secret");
    let k = Key::new(
        KeyCode::Enter,
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    );
    let fx = send(&mut s, Message::Key(k));
    assert_eq!(s.overlay_kind(), OverlayKind::None);
    assert!(matches!(s.run, RunState::Running { .. }));
    assert!(!format!("{fx:?}").contains("pw"), "effect leaked secret");
    let [
        Effect::RunScript {
            script_id,
            inputs,
            opts,
            ..
        },
    ] = fx.as_slice()
    else {
        panic!("fx")
    };
    assert_eq!(
        (script_id.as_str(), opts.max_rows),
        ("personal/auth", s.settings.max_rows)
    );
    assert_eq!(
        (inputs["NAME"].expose_secret(), inputs["PW"].expose_secret()),
        ("alice", "pw")
    );
}

#[test]
fn no_vars_runs_directly() {
    use dbc_app::editor::{EditorMsg, TabOrigin};
    let mut s = two_libs_state();
    let fx = send(&mut s, Message::RunScript(Some("personal/monthly".into())));
    assert_eq!(s.overlay_kind(), OverlayKind::None);
    assert!(matches!(s.run, RunState::Running { .. }));
    assert!(
        matches!(fx.as_slice(), [Effect::RunScript { script_id, inputs, .. }] if script_id == "personal/monthly" && inputs.is_empty())
    );
    assert!(send(&mut s, Message::RunScript(Some("personal/monthly".into()))).is_empty());
    assert_eq!(
        s.status.message.as_ref().map(|m| m.level),
        Some(Level::Warn)
    );
    s.run = RunState::Idle;
    let orig = TabOrigin::Script {
        id: "personal/monthly".into(),
        path: "/personal/personal/monthly.sql".into(),
        approved_fps: vec![],
    };
    let _ = s.open_tab("personal/monthly".into(), "SELECT 1;".into(), orig);
    let _ = send(&mut s, Message::Editor(EditorMsg::Insert(" -- x".into())));
    assert_eq!(send(&mut s, Message::RunScript(None)).len(), 1);
    let txt = s.status.message.as_ref().map_or("", |m| m.text.as_str());
    assert!(txt.contains("running saved version"));
}

#[test]
fn denial_shown_verbatim() {
    let mut s = State::new(vec![], App::Studio);
    s.run = RunState::Running {
        started: Instant::now(),
    };
    let denial = "VIEW mode does not permit 1 statement(s); no approval covers this script";
    let msg = Message::ScriptRunFailed {
        script_id: "personal/del".into(),
        error: denial.into(),
    };
    assert!(send(&mut s, msg).is_empty());
    assert_eq!(s.run, RunState::Idle);
    let st = s.status.message.as_ref().expect("status error");
    assert_eq!((st.level, st.text.as_str()), (Level::Error, denial));
}

fn fake_fp(byte: u8) -> datapack::script::Fingerprint {
    datapack::script::Fingerprint::try_from(format!("sha256:{}", format!("{byte:02x}").repeat(32)))
        .expect("valid fingerprint")
}

#[test]
fn badge_from_outcome() {
    use std::time::Duration;

    use datagear::AccessMode;
    use datapack::session::{ApprovalUsed, RunOutcome};
    use dbc_app::ApprovalBadge;

    let mut s = State::new(vec![], App::Studio);
    let fp = fake_fp(0);
    let unverified = RunOutcome {
        results: vec![],
        statements: vec![],
        login_mode: AccessMode::View,
        approval: Some(ApprovalUsed {
            fingerprint: fp.clone(),
            approved_by: "Alice".into(),
            verified: false,
        }),
        elapsed: Duration::from_millis(5),
    };
    let _ = send(
        &mut s,
        Message::ScriptRunFinished {
            script_id: "personal/u".into(),
            outcome: unverified,
        },
    );
    assert_eq!(s.status.approval, Some(ApprovalBadge::ApprovedUnverified));
    assert_eq!(
        s.status_view(Instant::now()).approval,
        Some(ApprovalBadge::ApprovedUnverified)
    );

    let verified = RunOutcome {
        results: vec![],
        statements: vec![],
        login_mode: AccessMode::View,
        approval: Some(ApprovalUsed {
            fingerprint: fp,
            approved_by: "Alice".into(),
            verified: true,
        }),
        elapsed: Duration::from_millis(5),
    };
    let _ = send(
        &mut s,
        Message::ScriptRunFinished {
            script_id: "personal/v".into(),
            outcome: verified,
        },
    );
    assert_eq!(s.status.approval, Some(ApprovalBadge::Approved));

    s.editor.current_mut().buffer = dbc_app::editor::Buffer::from_text("SELECT 1;");
    let _ = send(&mut s, Message::Run);
    assert_eq!(s.status.approval, None);
    assert_eq!(s.status_view(Instant::now()).approval, None);

    let verified_again = RunOutcome {
        results: vec![],
        statements: vec![],
        login_mode: AccessMode::View,
        approval: Some(ApprovalUsed {
            fingerprint: fake_fp(1),
            approved_by: "Alice".into(),
            verified: true,
        }),
        elapsed: Duration::from_millis(5),
    };
    let _ = send(
        &mut s,
        Message::ScriptRunFinished {
            script_id: "personal/v".into(),
            outcome: verified_again,
        },
    );
    assert_eq!(s.status.approval, Some(ApprovalBadge::Approved));

    let _ = send(
        &mut s,
        Message::Editor(dbc_app::editor::EditorMsg::Insert("x".into())),
    );
    assert_eq!(s.status.approval, None);
}

#[test]
fn check_debounced() {
    use std::time::Duration;

    use dbc_app::editor::{EditorMsg, TabOrigin};

    let mut s = State::new(vec![], App::Studio);
    let fp = fake_fp(7);
    let tab_id = s.open_tab(
        "personal/q".into(),
        "SELECT 1;".into(),
        TabOrigin::Script {
            id: "personal/q".into(),
            path: "/personal/q.sql".into(),
            approved_fps: vec![fp.clone()],
        },
    );
    let t0 = Instant::now();
    let fx = update(&mut s, Message::Editor(EditorMsg::Insert(" ".into())), t0);
    assert!(fx.is_empty());

    let fx = update(&mut s, Message::Tick(t0 + Duration::from_millis(100)), t0);
    assert!(fx.is_empty());

    let fx = update(&mut s, Message::Tick(t0 + Duration::from_millis(150)), t0);
    assert_eq!(
        fx,
        vec![Effect::CheckScript {
            tab: tab_id,
            text: " SELECT 1;".into(),
            approved_fps: vec![fp],
        }]
    );

    let fx = update(&mut s, Message::Tick(t0 + Duration::from_millis(300)), t0);
    assert!(fx.is_empty());
}

#[test]
fn stale_notice() {
    use dbc_app::ScriptCheck;
    use dbc_app::editor::TabOrigin;

    let mut s = State::new(vec![], App::Studio);
    let tab_id = s.open_tab(
        "personal/q".into(),
        "SELECT 1;".into(),
        TabOrigin::Script {
            id: "personal/q".into(),
            path: "/personal/q.sql".into(),
            approved_fps: vec![fake_fp(2)],
        },
    );
    let fx = send(
        &mut s,
        Message::ScriptChecked {
            tab: tab_id,
            check: ScriptCheck::NoLongerApplies,
        },
    );
    assert!(fx.is_empty());
    let tab = &s.editor.tabs[s.editor.active];
    assert_eq!(tab.check, ScriptCheck::NoLongerApplies);
    assert_eq!(
        tab.display_title(),
        "personal/q — approval no longer applies"
    );
}

#[test]
fn help_modes_shows_notice() {
    let mut s = State::new(vec![], App::Studio);
    let fx = send(&mut s, Message::Help(Some("modes".into())));
    assert!(fx.is_empty());
    let Overlay::Info { body, .. } = &s.overlay else {
        panic!("expected Overlay::Info, got {:?}", s.overlay);
    };
    assert!(
        body.contains(dbc_app::SAFEGUARD_NOTICE),
        "help modes body missing safeguard notice: {body}"
    );
}

fn assert_rfc3339_utc(ts: &str) {
    let b = ts.as_bytes();
    assert_eq!(b.len(), 20, "expected RFC 3339 UTC timestamp, got {ts:?}");
    assert!(
        b[4] == b'-'
            && b[7] == b'-'
            && b[10] == b'T'
            && b[13] == b':'
            && b[16] == b':'
            && b[19] == b'Z',
        "expected YYYY-MM-DDTHH:MM:SSZ, got {ts:?}"
    );
    assert!(
        [0..4, 5..7, 8..10, 11..13, 14..16, 17..19]
            .into_iter()
            .all(|r| b[r].iter().all(u8::is_ascii_digit)),
        "non-digit in timestamp {ts:?}"
    );
}

#[tokio::test]
async fn approve_emits_draft_and_runtime_stamps_utc() {
    use std::sync::Arc;
    use std::time::Duration;

    use datagear::{AccessMode, Classified, StatementKind, sql::SqlDialect};
    use datapack::credential::MemoryStore;
    use datapack::registry::GearRegistry;
    use datapack::script::{load_script, prepare, read_approvals_src};
    use datapack::session::SessionContext;
    use dbc_app::{ApprovalDraft, ApproveField, ApproveState, Runtime};

    let tmp = tempfile::tempdir().expect("tempdir");
    let lib_dir = tmp.path().join("team");
    std::fs::create_dir(&lib_dir).expect("mkdir");

    let sql = "DELETE FROM sessions WHERE id = 1;";
    let d = SqlDialect::postgres();
    let fp = prepare(load_script(sql, &d).expect("load"), &d)
        .expect("prepare")
        .fingerprint()
        .clone();
    let ap = ApproveState {
        script_id: "team/cleanup".into(),
        lib_dir: lib_dir.clone(),
        sql: sql.into(),
        statements: vec![Classified {
            index: 0,
            kind: StatementKind::DataWrite,
            sql: sql.into(),
        }],
        vars: std::collections::BTreeMap::new(),
        fingerprint: fp.clone(),
        modes: vec![AccessMode::View],
        connections: vec!["prod".into()],
        environments: vec!["staging".into()],
        approved_by: "Alice".into(),
        note: "routine".into(),
        focus: ApproveField::Confirm,
        confirm: false,
    };

    let mut s = State::new(vec![], App::Studio);
    let _ = send(&mut s, Message::ApprovalPrepared(ap));
    let _ = send(&mut s, Message::Key(Key::plain(KeyCode::Char('y'))));
    let fx = send(&mut s, Message::Key(Key::plain(KeyCode::Enter)));

    let [
        Effect::WriteApproval {
            lib_dir: got_dir,
            approval,
        },
    ] = fx.as_slice()
    else {
        panic!("expected WriteApproval, got {fx:?}");
    };
    let draft: &ApprovalDraft = approval;
    assert_eq!(got_dir, &lib_dir);
    assert_eq!(
        draft,
        &ApprovalDraft {
            script: "cleanup.sql".into(),
            fingerprint: fp.clone(),
            modes: vec![AccessMode::View],
            connections: vec!["prod".into()],
            environments: vec!["staging".into()],
            approved_by: "Alice".into(),
            note: Some("routine".into()),
        }
    );

    let ctx = SessionContext {
        registry: GearRegistry::new(),
        secrets: Arc::new(MemoryStore::new()),
        vault: None,
        idle_revert: Duration::from_mins(1),
        runtime_dir: tmp.path().join("rt"),
    };
    let rt = Runtime::new(tokio::runtime::Handle::current(), ctx, App::Studio)
        .with_settings_path(None)
        .with_trust_path(None);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    rt.spawn(fx[0].clone(), tx);
    let msg = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("timeout")
        .expect("msg");
    assert!(matches!(msg, Message::ApprovalWritten { .. }));

    let src = read_approvals_src(&lib_dir)
        .expect("read approvals")
        .expect("approvals.toml created");
    let parsed = parse_approvals(&src).expect("valid approvals.toml");
    assert_eq!(parsed.approvals.len(), 1);
    let saved = &parsed.approvals[0];
    assert_eq!(saved.fingerprint, fp);
    assert_eq!(saved.script, "cleanup.sql");
    assert_eq!(saved.note.as_deref(), Some("routine"));
    assert_eq!(saved.signature, None);
    assert_rfc3339_utc(&saved.approved_at.to_string());
}
