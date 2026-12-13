use dbc_app::editor::{Edit, EditorMsg, EditorState, Motion, Selection, SelectionKind};

const fn mv(motion: Motion, extend: bool) -> EditorMsg {
    EditorMsg::Move { motion, extend }
}

#[test]
fn insert_combining_and_emoji_then_backspace_removes_whole_grapheme() {
    let mut ed = EditorState::new();
    ed.apply(EditorMsg::Insert("e\u{301}".into()));
    ed.apply(EditorMsg::Backspace);
    assert_eq!(ed.buffer.text(), "");

    ed.apply(EditorMsg::Insert("👍".into()));
    ed.apply(EditorMsg::Backspace);
    assert_eq!(ed.buffer.text(), "");
}

#[test]
fn extend_selection_cut_and_paste() {
    let mut ed = EditorState::from_text("abcdef");
    for _ in 0..3 {
        ed.apply(mv(Motion::Right, true));
    }
    assert_eq!(ed.selected_text().as_deref(), Some("abc"));

    ed.apply(EditorMsg::Cut);
    assert_eq!(ed.buffer.text(), "def");
    assert_eq!(ed.clipboard, "abc");
    assert_eq!(ed.selected_text(), None);

    ed.apply(mv(Motion::DocEnd, false));
    ed.apply(EditorMsg::Paste);
    assert_eq!(ed.buffer.text(), "defabc");
}

#[test]
fn insert_replaces_selection_and_copy_preserves_text() {
    let mut ed = EditorState::from_text("abcdef");
    ed.apply(EditorMsg::MoveTo {
        cursor: 3,
        desired_col: None,
    });
    ed.apply(mv(Motion::Right, true));
    ed.apply(mv(Motion::Right, true));
    assert_eq!(ed.selected_text().as_deref(), Some("de"));

    ed.apply(EditorMsg::Copy);
    assert_eq!(ed.clipboard, "de");
    ed.apply(EditorMsg::Insert("x".into()));
    assert_eq!(ed.buffer.text(), "abcxf");
    assert_eq!(ed.selected_text(), None);
}

#[test]
fn vertical_motion_preserves_goal_col_across_short_line() {
    let mut ed = EditorState::from_text("abc\n0123456789xyz");
    ed.apply(EditorMsg::MoveTo {
        cursor: ed.buffer.to_index(1, 10),
        desired_col: None,
    });
    ed.apply(mv(Motion::Up, false));
    assert_eq!(ed.buffer.line_col(ed.buffer.cursor()), (0, 3));
    assert_eq!(ed.buffer.goal_col(), Some(10));

    ed.apply(mv(Motion::Down, false));
    assert_eq!(ed.buffer.line_col(ed.buffer.cursor()), (1, 10));
}

#[test]
fn select_all_delete_at_eof_newline_and_tab() {
    let mut ed = EditorState::from_text("SELECT 1");
    ed.apply(EditorMsg::SelectAll);
    assert_eq!(ed.selected_text().as_deref(), Some("SELECT 1"));

    ed.apply(mv(Motion::DocEnd, false));
    assert_eq!(ed.selected_text(), None);
    ed.apply(EditorMsg::Delete);
    assert_eq!(ed.buffer.text(), "SELECT 1");

    ed.apply(EditorMsg::Newline);
    ed.apply(EditorMsg::Tab);
    assert_eq!(ed.buffer.text(), "SELECT 1\n    ");
}

#[test]
fn vim_primitives_move_to_edit_and_set_selection() {
    let mut ed = EditorState::from_text("abcd");
    ed.apply(EditorMsg::MoveTo {
        cursor: 2,
        desired_col: Some(5),
    });
    assert_eq!((ed.buffer.cursor(), ed.buffer.goal_col()), (2, Some(5)));

    ed.apply(EditorMsg::Edit(Edit {
        range: 1..3,
        text: "XY".into(),
    }));
    assert_eq!((ed.buffer.text().as_str(), ed.buffer.cursor()), ("aXYd", 3));

    let sel = Selection {
        anchor: 0,
        head: 2,
        kind: SelectionKind::Line,
    };
    ed.apply(EditorMsg::SetSelection(Some(sel)));
    assert_eq!(ed.buffer.selection(), Some(&sel));
}
