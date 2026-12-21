use std::time::Instant;

use datapack::guard::App;
use dbc_app::editor::{Buffer, EditorMsg};
use dbc_app::input::Key;
use dbc_app::palette::ex::pattern::{CaseMode, parse_pattern};
use dbc_app::{Focus, Message, Overlay, OverlayKind, State, update};

fn t0() -> Instant {
    Instant::now()
}

fn key(spec: &str) -> Message {
    Message::Key(Key::parse(spec).unwrap_or_else(|e| panic!("invalid key {spec:?}: {e}")))
}

fn state_with(text: &str) -> State {
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Editor;
    s.set_vim_mode(true);
    s.editor.current_mut().buffer = Buffer::from_text(text);
    s
}

fn ex(s: &mut State, cmd: &str) {
    let _ = update(
        s,
        Message::OpenPalette {
            prefill: format!(":{cmd}"),
        },
        t0(),
    );
    let _ = update(s, key("enter"), t0());
}

fn run_ex_on(cmd: &str, text: &str) -> String {
    let mut s = state_with(text);
    ex(&mut s, cmd);
    s.editor.current().buffer.text()
}

#[test]
fn substitute_table() {
    for (cmd, input, want) in [
        ("s/a/b/", "aaa", "baa"),
        ("s/a/b/g", "aaa", "bbb"),
        ("s/a/aa/g", "aa", "aaaa"),
        ("s/^//", "x", "x"),
        ("s/^/> /", "x", "> x"),
        ("s/$/;/", "x", "x;"),
        ("s#/#\\\\#g", "a/b/c", "a\\b\\c"),
        ("s/x/[&]/g", "axbx", "a[x]b[x]"),
        ("s/x/\\&/", "x", "&"),
        ("s/A/b/", "aA", "ab"),
        ("s/a/b/gI", "aA", "bA"),
        ("s/A/b/gi", "aA", "bb"),
        ("s/.*/z/", "a.*b", "azb"),
    ] {
        assert_eq!(run_ex_on(cmd, input), want, ":{cmd}");
    }
}

#[test]
fn literal_specials_warn() {
    let mut s = state_with("a.*b");
    ex(&mut s, "s/.*/z/");
    assert_eq!(s.editor.current().buffer.text(), "azb");
    assert!(
        s.status
            .message
            .as_ref()
            .is_some_and(|m| m.text.contains("literal"))
    );
    assert!(
        parse_pattern("a.*b", CaseMode::Smart)
            .unwrap_or_else(|e| panic!("{e}"))
            .has_literal_specials()
    );
}

#[test]
fn empty_pattern_reuses_last_search_or_errors() {
    let mut s = state_with("foo bar");
    ex(&mut s, "s//baz/");
    assert!(matches!(
        &s.overlay,
        Overlay::Palette(p) if p.error.as_deref().is_some_and(|e| e.contains("no previous pattern"))
    ));
    s.overlay = Overlay::None;
    for ch in ['/', 'f', 'o', 'o'] {
        let _ = update(
            &mut s,
            Message::Key(Key::plain(dbc_app::input::KeyCode::Char(ch))),
            t0(),
        );
    }
    let _ = update(&mut s, key("enter"), t0());
    ex(&mut s, "s//baz/");
    assert_eq!(s.editor.current().buffer.text(), "baz bar");
}

#[test]
fn confirm_flow() {
    let mut s = state_with("ax ax ax");
    ex(&mut s, "s/x/y/gc");
    assert_eq!(s.overlay_kind(), OverlayKind::SubstituteConfirm);
    for k in ["y", "n", "y"] {
        let _ = update(&mut s, key(k), t0());
    }
    assert_eq!(s.editor.current().buffer.text(), "ay ax ay");
    assert!(matches!(s.overlay, Overlay::None));
    let _ = update(&mut s, Message::Editor(EditorMsg::Undo(1)), t0());
    assert_eq!(s.editor.current().buffer.text(), "ax ax ax");
}

#[test]
fn confirm_all_last_and_quit() {
    let mut s = state_with("x x x x");
    ex(&mut s, "s/x/y/gc");
    let _ = update(&mut s, key("n"), t0());
    let _ = update(&mut s, key("a"), t0());
    assert_eq!(s.editor.current().buffer.text(), "x y y y");
    assert!(matches!(s.overlay, Overlay::None));

    let mut s2 = state_with("x x x");
    ex(&mut s2, "s/x/y/gc");
    let _ = update(&mut s2, key("l"), t0());
    assert_eq!(s2.editor.current().buffer.text(), "y x x");
    assert!(matches!(s2.overlay, Overlay::None));

    let mut s3 = state_with("x x x");
    ex(&mut s3, "s/x/y/gc");
    let _ = update(&mut s3, key("y"), t0());
    let _ = update(&mut s3, key("q"), t0());
    assert_eq!(s3.editor.current().buffer.text(), "y x x");
    assert!(matches!(s3.overlay, Overlay::None));
}
