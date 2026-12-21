use std::time::Instant;

use datapack::guard::App;
use dbc_app::editor::{Buffer, EditorMsg};
use dbc_app::input::Key;
use dbc_app::palette::ex::ExError;
use dbc_app::palette::ex::normal::parse_normal_keys;
use dbc_app::vim::{Register, RegisterKind};
use dbc_app::{Focus, Message, Overlay, State, update};

fn t0() -> Instant {
    Instant::now()
}

fn state_with(text: &str, vim: bool) -> State {
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Editor;
    s.set_vim_mode(vim);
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
    let enter = Key::parse("enter").unwrap_or_else(|e| panic!("{e}"));
    let _ = update(s, Message::Key(enter), t0());
}

fn run_ex_vim_on(cmd: &str, text: &str) -> String {
    let mut s = state_with(text, true);
    ex(&mut s, cmd);
    s.editor.current().buffer.text()
}

#[test]
fn global_delete_and_invert() {
    assert_eq!(run_ex_vim_on("g/x/d", "x1\na\nx2\nb"), "a\nb");
    assert_eq!(run_ex_vim_on("v/x/d", "x1\na\nx2\nb"), "x1\nx2");
}

#[test]
fn global_yank_uppercase_appends() {
    let mut s = state_with("x1\na\nx2\nb", true);
    ex(&mut s, "g/x/y A");
    assert_eq!(
        s.vim.registers().get('a'),
        Some(&Register {
            text: "x1\nx2\n".into(),
            kind: RegisterKind::Linewise,
        })
    );
}

#[test]
fn global_substitute_and_undo() {
    let mut s = state_with("keep a\ndrop a\nkeep a", true);
    ex(&mut s, "g/keep/s/a/b/g");
    assert_eq!(s.editor.current().buffer.text(), "keep b\ndrop a\nkeep b");
    let _ = update(&mut s, Message::Editor(EditorMsg::Undo(1)), t0());
    assert_eq!(s.editor.current().buffer.text(), "keep a\ndrop a\nkeep a");
}

#[test]
fn global_normal() {
    assert_eq!(
        run_ex_vim_on("g/^-- /normal dd", "-- c\nSELECT 1;\n-- d"),
        "SELECT 1;"
    );
}

#[test]
fn normal_notation() {
    assert_eq!(
        parse_normal_keys("A;<Esc>")
            .unwrap_or_else(|e| panic!("{e}"))
            .len(),
        3
    );
    assert!(parse_normal_keys("<Nope>").is_err());
    assert_eq!(run_ex_vim_on("%normal A;", "a\nb"), "a;\nb;");
}

#[test]
fn normal_without_vim_errors() {
    let mut s = state_with("abc", false);
    ex(&mut s, "normal x");
    assert!(matches!(
        &s.overlay,
        Overlay::Palette(p) if p.error.as_deref() == Some(&ExError::NeedsVim("normal").to_string())
    ));
}

#[test]
fn global_rejects_disallowed_subcommand() {
    let mut s = state_with("a\nb", true);
    ex(&mut s, "g/a/sort");
    assert!(matches!(
        &s.overlay,
        Overlay::Palette(p) if p.error.as_deref().is_some_and(|e| e.contains("unsupported"))
    ));
}

#[test]
fn global_literal_special_warns() {
    let mut s = state_with("a.*b\ncc", true);
    ex(&mut s, "g/.*/d");
    assert_eq!(s.editor.current().buffer.text(), "cc");
    assert!(
        s.status
            .message
            .as_ref()
            .is_some_and(|m| m.text.contains("literal"))
    );
}
