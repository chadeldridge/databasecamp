use dbc_app::editor::{Buffer, Edit, EditorMsg, EditorState, Motion};

fn type_str(ed: &mut EditorState, s: &str) {
    for ch in s.chars() {
        ed.apply(EditorMsg::Insert(ch.to_string()));
    }
}

#[test]
fn typing_word_undoes_and_redoes_as_one_group() {
    let mut ed = EditorState::new();
    type_str(&mut ed, "select");
    assert_eq!(ed.buffer.text(), "select");

    ed.apply(EditorMsg::Undo(1));
    assert_eq!(ed.buffer.text(), "");
    assert_eq!(ed.buffer.cursor(), 0);

    ed.apply(EditorMsg::Redo(1));
    assert_eq!(ed.buffer.text(), "select");
    assert_eq!(ed.buffer.cursor(), 6);
}

#[test]
fn typing_with_space_forms_exact_groups() {
    let mut ed = EditorState::new();
    type_str(&mut ed, "ab cd");
    assert_eq!(ed.buffer.text(), "ab cd");

    ed.apply(EditorMsg::Undo(1));
    assert_eq!(ed.buffer.text(), "ab ");

    ed.apply(EditorMsg::Undo(1));
    assert_eq!(ed.buffer.text(), "ab");

    ed.apply(EditorMsg::Undo(1));
    assert_eq!(ed.buffer.text(), "");
}

#[test]
fn cut_then_undo_restores_text_and_cursor() {
    let mut ed = EditorState::from_text("abcdef");
    for _ in 0..3 {
        ed.apply(EditorMsg::Move {
            motion: Motion::Right,
            extend: true,
        });
    }
    assert_eq!(ed.buffer.cursor(), 3);

    ed.apply(EditorMsg::Cut);
    assert_eq!(ed.buffer.text(), "def");
    assert_eq!(ed.buffer.cursor(), 0);

    ed.apply(EditorMsg::Undo(1));
    assert_eq!(ed.buffer.text(), "abcdef");
    assert_eq!(ed.buffer.cursor(), 3);
}

#[test]
fn edit_after_undo_clears_redo() {
    let mut ed = EditorState::new();
    type_str(&mut ed, "abc");
    assert!(ed.buffer.undo(1));
    assert_eq!(ed.buffer.text(), "");

    ed.apply(EditorMsg::Insert("z".into()));
    assert!(!ed.buffer.redo(1));
    assert_eq!(ed.buffer.text(), "z");
}

#[test]
fn history_capped_at_1000_groups() {
    let mut buf = Buffer::new();
    for _ in 0..1_001 {
        buf.apply(&Edit {
            range: buf.len_chars()..buf.len_chars(),
            text: "x".into(),
        });
    }
    assert_eq!(buf.len_chars(), 1_001);

    let mut count = 0;
    while buf.undo(1) {
        count += 1;
    }
    assert_eq!(count, 1_000);
    assert_eq!(buf.text(), "x");
}

#[test]
fn explicit_and_nested_undo_groups_undo_in_one_step() {
    let mut ed = EditorState::from_text("abcd");
    ed.apply(EditorMsg::BeginUndoGroup);
    ed.apply(EditorMsg::Edit(Edit {
        range: 0..1,
        text: "A".into(),
    }));
    ed.apply(EditorMsg::BeginUndoGroup);
    ed.apply(EditorMsg::Edit(Edit {
        range: 1..2,
        text: "B".into(),
    }));
    ed.apply(EditorMsg::EndUndoGroup);
    ed.apply(EditorMsg::Edit(Edit {
        range: 2..3,
        text: "C".into(),
    }));
    ed.apply(EditorMsg::EndUndoGroup);
    assert_eq!(ed.buffer.text(), "ABCd");

    ed.apply(EditorMsg::Undo(1));
    assert_eq!(ed.buffer.text(), "abcd");
}

#[test]
fn undo_count_undoes_multiple_steps() {
    let mut ed = EditorState::new();
    type_str(&mut ed, "one two");
    ed.apply(EditorMsg::Undo(2));
    assert_eq!(ed.buffer.text(), "one");
}

#[test]
fn replace_lines_replaces_range_and_undoes_in_one_step() {
    let mut buf = Buffer::from_text("l0\nl1\nl2\nl3");
    buf.replace_lines(1..3, &["x".into()]);
    assert_eq!(buf.text(), "l0\nx\nl3");

    assert!(buf.undo(1));
    assert_eq!(buf.text(), "l0\nl1\nl2\nl3");
}
