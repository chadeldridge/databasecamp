use std::ops::RangeInclusive;
use std::time::Instant;

use datapack::guard::App;
use dbc_app::editor::{Buffer, EditorMsg};
use dbc_app::input::{Key, KeyCode};
use dbc_app::palette::cmdline::{Dispatch, dispatch_with_ctx, parse_line};
use dbc_app::palette::ex::{
    Addr, ExCommand, ExCtx, ExError, LineRange, RangeSpec, apply, parse_command, parse_range,
    resolve,
};
use dbc_app::vim::{Register, RegisterKind, VimState};
use dbc_app::{Focus, Message, Overlay, State, update};
use proptest::prelude::*;

fn t0() -> Instant {
    Instant::now()
}

fn run_ex_buf(
    cmd: &str,
    text: &str,
    cur: usize,
    visual: Option<RangeInclusive<usize>>,
) -> (String, usize) {
    let mut buf = Buffer::from_text(text);
    buf.set_cursor(buf.line_to_char(cur), None);
    let ctx = ExCtx {
        cursor_line: buf.char_to_line(buf.cursor()),
        len_lines: buf.line_count(),
        visual,
    };
    let parsed = parse_line(cmd).unwrap_or_else(|e| panic!("parse :{cmd}: {e}"));
    let (ex_cmd, _) = parse_command(parsed.range.as_ref(), &parsed.raw_rest, &ctx)
        .unwrap_or_else(|e| panic!("cmd :{cmd}: {e}"));
    let _ = apply(&ex_cmd, &mut buf, Some(&mut VimState::new()))
        .unwrap_or_else(|e| panic!("apply :{cmd}: {e}"));
    (buf.text(), buf.char_to_line(buf.cursor()))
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
    let _ = update(
        s,
        Message::Key(Key::parse("enter").unwrap_or_else(|e| panic!("{e}"))),
        t0(),
    );
}

#[test]
fn ex_table_and_sorts() {
    for (cmd, vis, want, cur) in [
        ("d", None, "a\nb\nd\ne", 2),
        ("2,3d", None, "a\nd\ne", 1),
        ("%d", None, "", 0),
        ("$d", None, "a\nb\nc\nd", 2),
        (".,+1d", None, "a\nb\ne", 2),
        ("'<,'>d", Some(0..=1), "c\nd\ne", 0),
        ("3,2d", None, "a\nd\ne", 1),
        ("1m$", None, "b\nc\nd\ne\na", 4),
        ("$m0", None, "e\na\nb\nc\nd", 0),
        ("t.", None, "a\nb\nc\nc\nd\ne", 3),
        ("4", None, "a\nb\nc\nd\ne", 3),
        ("sort!", None, "e\nd\nc\nb\na", 0),
    ] {
        let (t, c) = run_ex_buf(cmd, "a\nb\nc\nd\ne", 2, vis);
        assert_eq!((t.as_str(), c), (want, cur), ":{cmd}");
    }
    assert_eq!(run_ex_buf("sort i", "b\nA\nc\na", 0, None).0, "A\na\nb\nc");
    assert_eq!(run_ex_buf("sort nu", "10\n9\n10\nx", 0, None).0, "x\n9\n10");
    assert_eq!(run_ex_buf("$d", "a\nb\n", 0, None).0, "a\n");
    assert_eq!(run_ex_buf("sort!", "a\nb\n", 0, None).0, "b\na\n");
}

#[test]
fn errors_never_panic() {
    let ctx = ExCtx {
        cursor_line: 2,
        len_lines: 5,
        visual: None,
    };
    for (cmd, err) in [
        ("9d", ExError::PastEnd(9, 5)),
        ("'<,'>d", ExError::NoVisual),
        ("1,$+1d", ExError::PastEnd(6, 5)),
        ("0d", ExError::InvalidRange),
    ] {
        let (range, rest) = parse_range(cmd).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            parse_command(range.as_ref(), rest, &ctx).err(),
            Some(err),
            ":{cmd}"
        );
    }
    let mut buf = Buffer::from_text("a\nb\nc\nd\ne");
    let mv = ExCommand::Move {
        range: LineRange { start: 0, end: 2 },
        dest: 2,
    };
    assert_eq!(apply(&mv, &mut buf, None), Err(ExError::InvalidRange));
}

#[test]
fn delete_fills_register() {
    let mut s = state_with("a\nb\nc\nd\ne");
    ex(&mut s, "2,3y y");
    let want = Register {
        text: "b\nc\n".into(),
        kind: RegisterKind::Linewise,
    };
    assert_eq!(s.vim.registers().get('y'), Some(&want));
    ex(&mut s, "2,3d x");
    assert_eq!(s.editor.current().buffer.text(), "a\nd\ne");
    assert_eq!(s.vim.registers().get('x'), Some(&want));
    assert!(matches!(s.overlay, Overlay::None));
    s.set_vim_mode(false);
    ex(&mut s, "2d");
    assert_eq!(
        (
            s.editor.current().clipboard.as_str(),
            s.editor.current().buffer.text().as_str()
        ),
        ("d\n", "a\ne")
    );
}

#[test]
fn one_undo_step() {
    let mut s = state_with("a\nb\nc\nd\ne");
    ex(&mut s, "3,2d");
    assert_eq!(s.editor.current().buffer.text(), "a\nd\ne");
    assert!(
        s.status
            .message
            .as_ref()
            .is_some_and(|m| m.text.contains("backwards range swapped"))
    );
    let _ = update(&mut s, Message::Editor(EditorMsg::Undo(1)), t0());
    assert_eq!(s.editor.current().buffer.text(), "a\nb\nc\nd\ne");
    ex(&mut s, "%d");
    assert_eq!(s.editor.current().buffer.text(), "");
    let _ = update(&mut s, Message::Editor(EditorMsg::Undo(1)), t0());
    assert_eq!(s.editor.current().buffer.text(), "a\nb\nc\nd\ne");
}

#[test]
fn cmdline_dispatch_and_noh() {
    let ctx = ExCtx {
        cursor_line: 1,
        len_lines: 4,
        visual: None,
    };
    let parsed = parse_line("2,3d x").unwrap_or_else(|e| panic!("{e}"));
    let (d, sw) = dispatch_with_ctx(&parsed, &ctx).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        parsed.range,
        Some(RangeSpec::Two(Addr::Line(2), Addr::Line(3)))
    );
    assert!(
        !sw && matches!(
            d,
            Dispatch::Ex(ExCommand::Delete {
                range: LineRange { start: 1, end: 2 },
                register: Some('x')
            })
        )
    );

    let mut s = state_with("foo\nbar\nfoo");
    for ch in ['/', 'f', 'o', 'o'] {
        let _ = update(&mut s, Message::Key(Key::plain(KeyCode::Char(ch))), t0());
    }
    let _ = update(
        &mut s,
        Message::Key(Key::parse("enter").unwrap_or_else(|e| panic!("{e}"))),
        t0(),
    );
    assert!(s.vim.search().is_some());
    ex(&mut s, "noh");
    assert!(s.vim.search().is_none() && s.vim.last_search().is_some());
}

proptest! {
    #[test]
    fn random_range_and_buffer_never_panic_and_keep_line_count(
        lines in prop::collection::vec("[a-z0-9]{0,8}", 1..12),
        trailing_nl in any::<bool>(), a in 0usize..15, b in 0usize..15, dest in 0usize..15, op in 0u8..5,
    ) {
        let mut text = lines.join("\n");
        if trailing_nl { text.push('\n'); }
        let mut buf = Buffer::from_text(&text);
        let len_lines = buf.line_count();
        let ctx = ExCtx { cursor_line: 0, len_lines, visual: None };
        let spec = RangeSpec::Two(Addr::Line(a), Addr::Line(b));
        if let Ok(range) = resolve(Some(&spec), LineRange { start: 0, end: 0 }, &ctx) {
            let cmd = match op {
                0 => ExCommand::Delete { range, register: None },
                1 => ExCommand::Yank { range, register: None },
                2 => ExCommand::Move { range, dest: dest.min(len_lines) },
                3 => ExCommand::Copy { range, dest: dest.min(len_lines) },
                _ => ExCommand::Sort { range, reverse: a % 2 == 0, ignore_case: b % 2 == 0, numeric: dest % 2 == 0, unique: op % 2 == 0 },
            };
            buf.begin_undo_group();
            let res = apply(&cmd, &mut buf, Some(&mut VimState::new()));
            buf.end_undo_group();
            if res.is_ok() {
                prop_assert_eq!(buf.line_count(), Buffer::from_text(&buf.text()).line_count());
                prop_assert!(buf.cursor() <= buf.len_chars());
                if !matches!(cmd, ExCommand::Yank { .. }) { let _ = buf.undo(1); prop_assert_eq!(buf.text(), text); }
            }
        }
    }
}
