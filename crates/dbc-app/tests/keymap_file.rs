use std::time::{Duration, Instant};

use datagear::AccessMode;
use datapack::guard::App;
use dbc_app::command::{Args, CommandId};
use dbc_app::input::Key;
use dbc_app::keymap::{
    Context, KEY_SEQUENCE_TIMEOUT, Keymap, Resolution, default_keymap_path, parse_keymap,
    parse_keys,
};
use dbc_app::vim::VimMode;
use dbc_app::{Conn, ConnInfo, Effect, Focus, Message, Overlay, OverlayKind, State, update};

fn keys(spec: &str) -> Vec<Key> {
    parse_keys(spec).unwrap_or_else(|e| panic!("invalid keys {spec:?}: {e}"))
}

fn args(vals: &[&str]) -> Args {
    Args {
        bang: false,
        values: vals.iter().map(|&s| s.to_owned()).collect(),
    }
}

fn ctx(focus: Focus, vim: Option<VimMode>) -> Context {
    Context {
        focus,
        overlay: OverlayKind::None,
        vim,
        connected: true,
    }
}

fn ctx_editor() -> Context {
    ctx(Focus::Editor, None)
}

fn ctx_grid() -> Context {
    ctx(Focus::Grid, None)
}

fn ctx_grid_vim() -> Context {
    ctx(Focus::Grid, Some(VimMode::Normal))
}

fn km_with(src: &str) -> Keymap {
    let bindings = parse_keymap(src, "keymap.toml").unwrap_or_else(|e| panic!("{e}"));
    Keymap::from_registry().with_user(bindings)
}

fn connected_state(mode: AccessMode, max_mode: AccessMode) -> State {
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Editor;
    s.conn = Conn::Connected(ConnInfo {
        profile: "prod".into(),
        driver: "postgres".into(),
        environment: Some("production".into()),
        mode,
        max_mode,
    });
    s
}

#[test]
fn user_binding_overrides_default() {
    let km = km_with(
        r#"
[[bind]]
context = "editor"
keys = "ctrl-p"
command = "focus grid"
"#,
    );
    assert_eq!(
        km.resolve(&ctx_editor(), &keys("ctrl-p")),
        Resolution::Command(CommandId::Focus, args(&["grid"]))
    );
    assert!(matches!(
        km.resolve(&ctx_grid(), &keys("ctrl-p")),
        Resolution::Command(CommandId::Palette, _)
    ));
}

#[test]
fn unbind_removes() {
    let km = km_with(
        r#"
[[bind]]
keys = "ctrl-p"
unbind = true
"#,
    );
    assert_eq!(
        km.resolve(&ctx_editor(), &keys("ctrl-p")),
        Resolution::Unbound
    );
    assert_eq!(
        km.resolve(&ctx_grid(), &keys("ctrl-p")),
        Resolution::Unbound
    );
}

#[test]
fn later_user_binding_wins() {
    let km = km_with(
        r#"
[[bind]]
context = "editor"
keys = "ctrl-k"
command = "focus grid"

[[bind]]
context = "editor"
keys = "ctrl-k"
command = "focus schema"
"#,
    );
    assert_eq!(
        km.resolve(&ctx_editor(), &keys("ctrl-k")),
        Resolution::Command(CommandId::Focus, args(&["schema"]))
    );
}

#[test]
fn prefix_collision_resolves_pending_then_single() {
    let km = km_with(
        r#"
[[bind]]
context = "grid"
keys = "g"
command = "focus editor"
"#,
    );
    assert_eq!(
        km.resolve(&ctx_grid_vim(), &keys("g")),
        Resolution::Ambiguous(CommandId::Focus, args(&["editor"]))
    );
    assert_eq!(
        km.resolve(&ctx_grid_vim(), &keys("g g")),
        Resolution::Command(CommandId::GridMove, args(&["first-row"]))
    );

    let t0 = Instant::now();
    let mut s = State::new(vec![], App::Studio);
    s.set_vim_mode(true);
    s.focus = Focus::Grid;
    s.keymap = km;

    let _ = update(&mut s, Message::Key(keys("g")[0]), t0);
    assert_eq!(s.focus, Focus::Grid);
    assert_eq!(s.pending_keys, keys("g"));

    let before = t0 + KEY_SEQUENCE_TIMEOUT.saturating_sub(Duration::from_millis(1));
    let _ = update(&mut s, Message::Tick(before), before);
    assert_eq!(s.focus, Focus::Grid);

    let at = t0 + KEY_SEQUENCE_TIMEOUT;
    let _ = update(&mut s, Message::Tick(at), at);
    assert_eq!(s.focus, Focus::Editor);
    assert!(s.pending_keys.is_empty());

    // Unbinding a prefix leaves longer default sequences intact.
    let unbound_prefix = km_with(
        r#"
[[bind]]
context = "grid"
keys = "g"
unbind = true
"#,
    );
    assert_eq!(
        unbound_prefix.resolve(&ctx_grid_vim(), &keys("g")),
        Resolution::Pending
    );
    assert_eq!(
        unbound_prefix.resolve(&ctx_grid_vim(), &keys("g g")),
        Resolution::Command(CommandId::GridMove, args(&["first-row"]))
    );
}

#[test]
fn errors_carry_location() {
    for (src, line, want_substr) in [
        (
            "[[bind]]\nkeys = \"ctrl-\"\ncommand = \"run\"\n",
            2,
            "keymap.toml:2:",
        ),
        (
            "[[bind]]\nkeys = \"x\"\ncommand = \"frob\"\n",
            3,
            "unknown command",
        ),
        (
            "[[bind]]\nkeys = \"x\"\ncommand = \"run\"\nunbind = true\n",
            1,
            "keymap.toml:1:",
        ),
        (
            "[[bind]]\nkeys = \"x\"\ncommand = \"%d\"\n",
            3,
            "keymap commands must be app commands",
        ),
        (
            "[[bind]]\nkeys = \"x\"\ncommand = \"1,3run\"\n",
            3,
            "keymap commands must be app commands",
        ),
        (
            "[[bind]]\nkeys = \"x\"\ncommand = \"sort\"\n",
            3,
            "keymap commands must be app commands",
        ),
        (
            "[[bind]]\ncontext = \"bogus\"\nkeys = \"x\"\ncommand = \"run\"\n",
            2,
            "unknown context identifier",
        ),
        ("[[bind]]\nkeys = \"x\"\n", 1, "keymap.toml:1:"),
        (
            "[[bind]]\nkeys = \"x\"\ncommand = \"run\"\nextra = 1\n",
            4,
            "extra",
        ),
    ] {
        let err = parse_keymap(src, "keymap.toml")
            .err()
            .unwrap_or_else(|| panic!("expected error for:\n{src}"));
        assert_eq!(err.line(), line, "wrong line for:\n{src}\nerr={err}");
        let msg = err.to_string();
        assert!(
            msg.contains(want_substr),
            "expected {want_substr:?} in {msg:?}"
        );
    }
}

#[test]
fn binding_to_mode_admin_still_confirms() {
    let mut s = connected_state(AccessMode::View, AccessMode::Admin);
    s.keymap = km_with(
        r#"
[[bind]]
keys = "ctrl-alt-a"
command = "mode admin"
"#,
    );
    let fx = update(&mut s, Message::Key(keys("ctrl-alt-a")[0]), Instant::now());
    assert!(
        matches!(&s.overlay, Overlay::Confirm(c) if c.to == AccessMode::Admin),
        "expected confirm overlay, got {:?}",
        s.overlay
    );
    assert!(
        !fx.iter().any(|e| matches!(e, Effect::SwitchMode { .. })),
        "must not emit SwitchMode directly"
    );
    assert!(matches!(
        &s.conn,
        Conn::Connected(info) if info.mode == AccessMode::View
    ));
}

#[test]
fn empty_file_and_default_path() {
    assert_eq!(parse_keymap("", "keymap.toml"), Ok(vec![]));
    if let Some(path) = default_keymap_path() {
        assert_eq!(
            path.file_name().and_then(|s| s.to_str()),
            Some("keymap.toml")
        );
    }
}

#[test]
fn malformed_toml_and_quoted_args() {
    let err = parse_keymap("[[bind]\nkeys = [", "keymap.toml")
        .err()
        .unwrap_or_else(|| panic!("expected TOML parse error"));
    assert_eq!(err.line(), 1);
    assert!(err.to_string().starts_with("keymap.toml:1:"));

    let km = km_with(
        r#"
[[bind]]
keys = "ctrl-e"
command = 'export! csv "/tmp/my out.csv"'
"#,
    );
    let want = Args {
        bang: true,
        values: vec!["csv".to_owned(), "/tmp/my out.csv".to_owned()],
    };
    assert_eq!(
        km.resolve(&ctx_editor(), &keys("ctrl-e")),
        Resolution::Command(CommandId::ExportCsv, want)
    );
}
