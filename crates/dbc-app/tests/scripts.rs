use std::path::{Path, PathBuf};
use std::time::Instant;

use datapack::guard::App;
use datapack::script::{
    LibraryKind, LibraryRef, LibraryScript, LoadedLibrary, TrustState, parse_approvals,
    parse_script,
};
use dbc_app::settings::{ScriptSettings, Settings};
use dbc_app::{Effect, Message, State, update};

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
