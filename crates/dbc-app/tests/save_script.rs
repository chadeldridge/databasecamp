use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use datapack::credential::MemoryStore;
use datapack::guard::App;
use datapack::registry::GearRegistry;
use datapack::script::{
    ApprovalsFile, LibraryKind, LibraryRef, LibraryScript, LoadedLibrary, TrustState, parse_script,
};
use datapack::session::SessionContext;
use dbc_app::command;
use dbc_app::editor::{TabId, TabOrigin};
use dbc_app::input::{Key, KeyCode};
use dbc_app::{Effect, Level, Message, Overlay, Runtime, State, update};
use tokio::sync::mpsc;

const TIMEOUT: Duration = Duration::from_secs(2);

fn t0() -> Instant {
    Instant::now()
}

fn personal_lib(dir: &Path, scripts: Vec<(&str, &str, &str)>) -> LoadedLibrary {
    let scripts = scripts
        .into_iter()
        .map(|(id, rel, sql)| LibraryScript {
            id: id.to_owned(),
            path: dir.join(rel),
            file: parse_script(sql).map_err(|e| e.to_string()),
        })
        .collect();
    LoadedLibrary {
        lib: LibraryRef {
            label: "personal".to_owned(),
            dir: dir.to_owned(),
            kind: LibraryKind::Personal,
        },
        scripts,
        trust: TrustState::Personal,
        approvals: ApprovalsFile::default(),
        approvals_src: None,
        approvals_error: None,
    }
}

fn state_with_personal(dir: &Path, scripts: Vec<(&str, &str, &str)>) -> State {
    let mut s = State::new(vec![], App::Studio);
    let _ = update(
        &mut s,
        Message::LibrariesLoaded(vec![personal_lib(dir, scripts)]),
        t0(),
    );
    s
}

fn run_cmdline(s: &mut State, line: &str) -> Vec<Effect> {
    let mut effects = update(
        s,
        Key::parse("ctrl-shift-p").map_or_else(|e| panic!("{e}"), Message::Key),
        t0(),
    );
    for ch in line.chars() {
        effects.extend(update(s, Message::Key(Key::plain(KeyCode::Char(ch))), t0()));
    }
    effects.extend(update(s, Message::Key(Key::plain(KeyCode::Enter)), t0()));
    effects
}

fn test_runtime(tmp: &Path) -> Runtime {
    let ctx = SessionContext {
        registry: GearRegistry::new(),
        secrets: Arc::new(MemoryStore::new()),
        vault: None,
        idle_revert: Duration::from_mins(1),
        runtime_dir: tmp.join("runtime"),
    };
    Runtime::new(tokio::runtime::Handle::current(), ctx, App::Studio)
        .with_trust_path(Some(tmp.join("trust.toml")))
        .with_settings_path(None)
}

#[test]
fn w_on_script_tab_saves_in_place() {
    let lib_dir = PathBuf::from("/libs/personal");
    let mut s = state_with_personal(
        &lib_dir,
        vec![("personal/sub/report", "sub/report.sql", "SELECT 1;\n")],
    );
    let tab = s.open_tab(
        "personal/sub/report".to_owned(),
        "SELECT 2;\n".to_owned(),
        TabOrigin::Script {
            id: "personal/sub/report".to_owned(),
            path: lib_dir.join("sub/report.sql"),
            approved_fps: vec![],
        },
    );

    let fx = run_cmdline(&mut s, ":w");

    assert!(matches!(s.overlay, Overlay::None));
    assert_eq!(
        fx,
        vec![Effect::SaveScript {
            lib_dir,
            rel: PathBuf::from("sub/report.sql"),
            text: "SELECT 2;\n".to_owned(),
            tab,
        }]
    );
}

#[test]
fn scratch_without_name_errors() {
    let mut s = State::new(vec![], App::Studio);

    let fx = run_cmdline(&mut s, ":w");

    assert!(fx.is_empty());
    let msg = s.status.message.as_ref().expect("status error");
    assert_eq!(msg.level, Level::Error);
    assert_eq!(
        msg.text,
        "save-script needs a name, e.g. :w personal/report.sql"
    );
}

#[test]
fn name_gets_sql_suffix() {
    let lib_dir = PathBuf::from("/libs/personal");
    let mut s = state_with_personal(&lib_dir, vec![]);
    let tab = s.open_tab(
        "Scratch 2".to_owned(),
        "SELECT 42;".to_owned(),
        TabOrigin::Scratch,
    );

    let fx = run_cmdline(&mut s, ":save-script personal/report");

    assert_eq!(
        fx,
        vec![Effect::SaveScript {
            lib_dir: lib_dir.clone(),
            rel: PathBuf::from("report.sql"),
            text: "SELECT 42;".to_owned(),
            tab,
        }]
    );

    let fx2 = run_cmdline(&mut s, ":save-script personal/sub/already.sql");
    assert_eq!(
        fx2,
        vec![Effect::SaveScript {
            lib_dir,
            rel: PathBuf::from("sub/already.sql"),
            text: "SELECT 42;".to_owned(),
            tab,
        }]
    );
}

#[test]
fn unknown_label_errors() {
    let lib_dir = PathBuf::from("/libs/personal");
    let mut s = state_with_personal(&lib_dir, vec![]);

    let fx = run_cmdline(&mut s, ":save-script nope/x");

    assert!(fx.is_empty());
    let msg = s.status.message.as_ref().expect("status error");
    assert_eq!(msg.level, Level::Error);
    assert!(msg.text.contains("nope"), "status text: {}", msg.text);
}

#[test]
fn save_script_is_not_in_scout() {
    assert!(command::for_app(App::Scout).all(|s| s.name != "save-script"));
    assert!(command::for_app(App::Studio).any(|s| s.name == "save-script"));
}

#[test]
fn script_saved_reloads_libraries_and_failure_sets_error() {
    let mut s = State::new(vec![], App::Studio);

    let fx = update(
        &mut s,
        Message::ScriptSaved {
            tab: TabId(1),
            id: "personal/report".to_owned(),
        },
        t0(),
    );
    assert_eq!(fx, vec![Effect::LoadLibraries]);
    assert!(s.scripts.loading);
    let info = s.status.message.as_ref().expect("status info");
    assert_eq!(info.level, Level::Info);
    assert!(info.text.contains("personal/report"), "info: {}", info.text);

    let fx_err = update(
        &mut s,
        Message::ScriptSaveFailed {
            tab: TabId(1),
            error: "permission denied".to_owned(),
        },
        t0(),
    );
    assert!(fx_err.is_empty());
    let err = s.status.message.as_ref().expect("status error");
    assert_eq!(err.level, Level::Error);
    assert_eq!(err.text, "permission denied");
}

#[test]
fn script_saved_clears_dirty_and_rechecks_script_tab() {
    let lib_dir = PathBuf::from("/libs/personal");
    let mut s = state_with_personal(
        &lib_dir,
        vec![("personal/report", "report.sql", "SELECT 1;\n")],
    );
    let fp = datapack::script::Fingerprint::try_from(
        "sha256:0000000000000000000000000000000000000000000000000000000000000000".to_owned(),
    )
    .expect("valid fingerprint");
    let tab = s.open_tab(
        "personal/report".to_owned(),
        "SELECT 2;\n".to_owned(),
        TabOrigin::Script {
            id: "personal/report".to_owned(),
            path: lib_dir.join("report.sql"),
            approved_fps: vec![fp.clone()],
        },
    );
    s.editor.tabs[s.editor.active].dirty_since = Some(t0());

    let fx = update(
        &mut s,
        Message::ScriptSaved {
            tab,
            id: "personal/report".to_owned(),
        },
        t0(),
    );

    assert!(s.editor.tabs[s.editor.active].dirty_since.is_none());
    assert_eq!(
        fx,
        vec![
            Effect::LoadLibraries,
            Effect::CheckScript {
                tab,
                text: "SELECT 2;\n".to_owned(),
                approved_fps: vec![fp],
            },
        ]
    );
}

#[tokio::test]
async fn runtime_save_script_roundtrips() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let lib_dir = tmp.path().join("personal");
    std::fs::create_dir(&lib_dir).expect("mkdir");
    let rt = test_runtime(tmp.path());
    let (tx, mut rx) = mpsc::unbounded_channel();

    rt.spawn(
        Effect::SaveScript {
            lib_dir: lib_dir.clone(),
            rel: PathBuf::from("sub/report.sql"),
            text: "SELECT 1;\n".to_owned(),
            tab: TabId(7),
        },
        tx,
    );

    let msg = tokio::time::timeout(TIMEOUT, rx.recv())
        .await
        .expect("timeout")
        .expect("closed");
    match msg {
        Message::ScriptSaved { tab, id } => {
            assert_eq!(tab, TabId(7));
            assert_eq!(id, "personal/sub/report");
        }
        other => panic!("expected ScriptSaved, got {other:?}"),
    }

    let on_disk = std::fs::read_to_string(lib_dir.join("sub/report.sql")).expect("read saved");
    assert_eq!(on_disk, "SELECT 1;\n");
}
