use std::time::Instant;

use datagear::AccessMode;
use datapack::guard::App;
use dbc_app::command::{Args, CommandId, for_app};
use dbc_app::keymap::{Context, Keymap, Resolution, parse_keymap, parse_keys};
use dbc_app::palette::rank_commands;
use dbc_app::{Conn, ConnInfo, Focus, Level, Message, Overlay, OverlayKind, State, update};

fn ctx_editor(connected: bool) -> Context {
    Context {
        focus: Focus::Editor,
        overlay: OverlayKind::None,
        vim: None,
        connected,
    }
}

fn scout_connected() -> State {
    let mut state = State::new(vec![], App::Scout);
    state.focus = Focus::Editor;
    state.conn = Conn::Connected(ConnInfo {
        profile: "prod".into(),
        driver: "postgres".into(),
        environment: Some("production".into()),
        mode: AccessMode::View,
        max_mode: AccessMode::Admin,
    });
    state
}

#[test]
fn scout_palette_has_no_mode() {
    let names: Vec<&str> = for_app(App::Scout).map(|s| s.name).collect();
    assert!(
        names.iter().all(|n| !n.starts_with("mode")),
        "expected no mode* command in Scout: {names:?}"
    );
    for forbidden in ["approve-script", "revoke-approval", "save-script"] {
        assert!(
            !names.contains(&forbidden),
            "expected {forbidden} to be omitted from Scout"
        );
    }
    for allowed in [
        "run",
        "scripts",
        "run-script",
        "trust-library",
        "untrust-library",
        "reload-scripts",
        "history",
    ] {
        assert!(
            names.contains(&allowed),
            "expected {allowed} to remain available in Scout"
        );
    }

    let state = scout_connected();
    let palette_names: Vec<&str> = rank_commands("", &ctx_editor(true), &state)
        .into_iter()
        .map(|item| item.name)
        .collect();
    assert!(palette_names.iter().all(|n| !n.starts_with("mode")));
    for forbidden in ["approve-script", "revoke-approval", "save-script"] {
        assert!(!palette_names.contains(&forbidden));
    }
    for allowed in ["run", "scripts", "run-script", "history"] {
        assert!(palette_names.contains(&allowed));
    }
}

#[test]
fn scout_ignores_request_mode() {
    let now = Instant::now();
    for target in [
        AccessMode::View,
        AccessMode::Edit,
        AccessMode::Manage,
        AccessMode::Admin,
    ] {
        let mut state = scout_connected();
        let effects = update(&mut state, Message::RequestMode(target), now);
        assert!(effects.is_empty(), "target {target:?} emitted {effects:?}");
        assert_eq!(state.overlay, Overlay::None);
        let msg = state
            .status
            .message
            .as_ref()
            .unwrap_or_else(|| panic!("expected error status for {target:?}"));
        assert_eq!(msg.level, Level::Error);
        assert_eq!(msg.text, "DataScout is locked to VIEW");
    }
}

#[test]
fn scout_keymap_unbinds_forbidden() {
    let toml = r#"
[[bind]]
context = "editor"
keys = "ctrl-shift-m"
command = "mode edit"

[[bind]]
context = "editor"
keys = "ctrl-shift-r"
command = "run"
"#;
    let user = parse_keymap(toml, "keymap.toml").unwrap_or_else(|e| panic!("parse_keymap: {e}"));
    let km = Keymap::from_registry().with_user(user);
    let ctx = ctx_editor(true);

    let alt_e = parse_keys("alt-e").unwrap_or_else(|e| panic!("keys: {e}"));
    let ctrl_s = parse_keys("ctrl-s").unwrap_or_else(|e| panic!("keys: {e}"));
    let custom_mode = parse_keys("ctrl-shift-m").unwrap_or_else(|e| panic!("keys: {e}"));
    let custom_run = parse_keys("ctrl-shift-r").unwrap_or_else(|e| panic!("keys: {e}"));

    let mode_edit = Resolution::Command(
        CommandId::Mode,
        Args {
            bang: false,
            values: vec!["edit".to_owned()],
        },
    );
    let save_script = Resolution::Command(CommandId::SaveScript, Args::default());
    let run = Resolution::Command(CommandId::Run, Args::default());

    assert_eq!(km.resolve_for_app(App::Studio, &ctx, &alt_e), mode_edit);
    assert_eq!(
        km.resolve_for_app(App::Scout, &ctx, &alt_e),
        Resolution::Unbound
    );

    assert_eq!(km.resolve_for_app(App::Studio, &ctx, &ctrl_s), save_script);
    assert_eq!(
        km.resolve_for_app(App::Scout, &ctx, &ctrl_s),
        Resolution::Unbound
    );

    assert_eq!(
        km.resolve_for_app(App::Studio, &ctx, &custom_mode),
        mode_edit
    );
    assert_eq!(
        km.resolve_for_app(App::Scout, &ctx, &custom_mode),
        Resolution::Unbound
    );

    assert_eq!(km.resolve_for_app(App::Scout, &ctx, &custom_run), run);

    let mut state = scout_connected();
    state.keymap = km;
    let effects = update(&mut state, Message::Key(custom_mode[0]), Instant::now());
    assert!(effects.is_empty());
    assert_eq!(state.overlay, Overlay::None);
    assert!(state.status.message.is_none());
}
