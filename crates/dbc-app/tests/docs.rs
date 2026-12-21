use std::fs;
use std::path::Path;
use std::time::Instant;

use datapack::guard::App;
use dbc_app::command::REGISTRY;
use dbc_app::input::{Key, KeyCode};
use dbc_app::{Focus, Overlay, OverlayKind, State, update};

fn t0() -> Instant {
    Instant::now()
}

fn run_cmdline(s: &mut State, line: &str) {
    let _ = update(
        s,
        Key::parse("ctrl-shift-p").map_or_else(|e| panic!("{e}"), dbc_app::Message::Key),
        t0(),
    );
    for ch in line.chars() {
        let _ = update(
            s,
            dbc_app::Message::Key(Key::plain(KeyCode::Char(ch))),
            t0(),
        );
    }
    let _ = update(s, dbc_app::Message::Key(Key::plain(KeyCode::Enter)), t0());
}

#[test]
fn docs_list_every_command() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/palette.md");
    let contents = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
    for spec in REGISTRY {
        let needle = format!("`{}`", spec.name);
        assert!(
            contents.contains(&needle),
            "docs/palette.md is missing command {needle}"
        );
    }
}

#[test]
fn help_opens_info_overlay() {
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Editor;
    run_cmdline(&mut s, ":help");
    assert_eq!(s.overlay_kind(), OverlayKind::Info);
    let Overlay::Info { title, body } = &s.overlay else {
        panic!("expected Overlay::Info");
    };
    assert_eq!(title, "Help");
    assert!(body.contains("docs/palette.md"), "body: {body}");
}

#[test]
fn help_topics_include_patterns_and_export_hints() {
    let mut s = State::new(vec![], App::Studio);
    run_cmdline(&mut s, ":help patterns");
    let Overlay::Info { title, body } = &s.overlay else {
        panic!("expected Overlay::Info for patterns");
    };
    assert!(title.contains("patterns"), "title: {title}");
    assert!(body.contains("literal"), "body: {body}");
    assert!(body.contains("docs/palette.md"), "body: {body}");

    let _ = update(
        &mut s,
        dbc_app::Message::Key(Key::plain(KeyCode::Esc)),
        t0(),
    );
    run_cmdline(&mut s, ":help export");
    let Overlay::Info { title, body } = &s.overlay else {
        panic!("expected Overlay::Info for export");
    };
    assert!(title.contains("export"), "title: {title}");
    assert!(body.contains("RFC 4180"), "body: {body}");
    assert!(body.contains("formula"), "body: {body}");
}
