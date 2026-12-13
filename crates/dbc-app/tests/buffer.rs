use dbc_app::editor::{Buffer, Selection, SelectionKind};
use proptest::prelude::*;
use unicode_segmentation::UnicodeSegmentation;

#[test]
fn grapheme_stepping_combining_and_zwj_emoji() {
    let combining = Buffer::from_text("e\u{301}x");
    assert_eq!(combining.len_chars(), 3);
    assert_eq!(combining.next_grapheme(0), 2);
    assert_eq!(combining.next_grapheme(2), 3);
    assert_eq!(combining.next_grapheme(3), 3);
    assert_eq!(combining.prev_grapheme(3), 2);
    assert_eq!(combining.prev_grapheme(2), 0);
    assert_eq!(combining.prev_grapheme(0), 0);

    let family = Buffer::from_text("a👨‍👩‍👧b");
    let family_end = family.len_chars() - 1;
    assert_eq!(family.next_grapheme(0), 1);
    assert_eq!(family.next_grapheme(1), family_end);
    assert_eq!(family.next_grapheme(family_end), family.len_chars());
    assert_eq!(family.prev_grapheme(family.len_chars()), family_end);
    assert_eq!(family.prev_grapheme(family_end), 1);
    assert_eq!(family.prev_grapheme(1), 0);
}

#[test]
fn line_col_and_to_index_round_trip_with_trailing_newline() {
    let buf = Buffer::from_text("abc\ndef\nghi\n");
    for idx in 0..=buf.len_chars() {
        let (line, col) = buf.line_col(idx);
        assert_eq!(
            buf.to_index(line, col),
            idx,
            "round-trip failed at idx={idx} (line={line}, col={col})"
        );
    }
    assert_eq!(buf.line_col(0), (0, 0));
    assert_eq!(buf.line_col(3), (0, 3));
    assert_eq!(buf.line_col(4), (1, 0));
    assert_eq!(buf.line_col(11), (2, 3));
    assert_eq!(buf.line_col(12), (3, 0));
}

#[test]
fn line_count_and_basic_accessors() {
    let buf = Buffer::from_text("a\nb\n");
    assert_eq!(buf.line_count(), 2);
    assert_eq!(buf.len_lines(), 3);
    assert_eq!(buf.text(), "a\nb\n");
    assert_eq!(buf.line_text(0), "a");
    assert_eq!(buf.line_text(1), "b");
    assert_eq!(buf.line_text(2), "");
    assert_eq!(buf.line_len(0), 1);
    assert_eq!(buf.line_len(1), 1);
    assert_eq!(buf.line_len(2), 0);
    assert_eq!(buf.line_to_char(1), 2);
    assert_eq!(buf.char_to_line(2), 1);
    assert_eq!(buf.char_at(0), Some('a'));
    assert_eq!(buf.char_at(99), None);
    assert_eq!(buf.slice(0..3), "a\nb");

    let empty = Buffer::new();
    assert_eq!(empty.line_count(), 1);
    assert_eq!(empty.len_lines(), 1);
    assert_eq!(empty.len_chars(), 0);
    assert_eq!(empty.text(), "");
}

#[test]
fn to_index_clamps_out_of_bounds() {
    let with_nl = Buffer::from_text("ab\ncd\n");
    assert_eq!(with_nl.to_index(99, 99), with_nl.len_chars());
    assert_eq!(with_nl.to_index(0, 99), 2);

    let without_nl = Buffer::from_text("ab\ncd");
    assert_eq!(without_nl.to_index(99, 99), without_nl.len_chars());
}

#[test]
fn display_col_and_char_at_display_col_handle_wide_chars() {
    let buf = Buffer::from_text("表a");
    assert_eq!(buf.display_col(0), 0);
    assert_eq!(buf.display_col(1), 2);
    assert_eq!(buf.display_col(2), 3);

    assert_eq!(buf.char_at_display_col(0, 0), 0);
    assert_eq!(buf.char_at_display_col(0, 1), 0);
    assert_eq!(buf.char_at_display_col(0, 2), 1);
    assert_eq!(buf.char_at_display_col(0, 3), 2);
    assert_eq!(buf.char_at_display_col(0, 99), 2);
}

#[test]
fn word_motions_over_sql() {
    let sql = "SELECT a.b, c_1 FROM t";
    let buf = Buffer::from_text(sql);

    let mut forward = vec![0];
    let mut pos = 0;
    loop {
        let next = buf.next_word_start(pos);
        if next == pos || next == buf.len_chars() {
            break;
        }
        forward.push(next);
        pos = next;
    }

    let expected_starts: Vec<usize> = ["SELECT", "a", ".", "b", ",", "c_1", "FROM", "t"]
        .into_iter()
        .scan(0usize, |cursor, tok| {
            let rel = sql[*cursor..].find(tok).expect("token present");
            let byte_idx = *cursor + rel;
            *cursor = byte_idx + tok.len();
            Some(sql[..byte_idx].chars().count())
        })
        .collect();
    assert_eq!(forward, expected_starts);

    let mut backward = Vec::new();
    let mut pos = buf.len_chars();
    while pos > 0 {
        let prev = buf.prev_word_start(pos);
        backward.push(prev);
        if prev == 0 {
            break;
        }
        pos = prev;
    }
    backward.reverse();
    assert_eq!(backward, expected_starts);
}

#[test]
fn cursor_snaps_to_grapheme_boundary_and_tracks_selection() {
    let mut buf = Buffer::from_text("e\u{301}a");
    buf.set_cursor(1, Some(4));
    assert_eq!(buf.cursor(), 0);
    assert_eq!(buf.goal_col(), Some(4));

    let sel = Selection {
        anchor: 0,
        head: 2,
        kind: SelectionKind::Char,
    };
    buf.set_selection(Some(sel));
    assert_eq!(buf.selection(), Some(&sel));
    buf.set_selection(None);
    assert_eq!(buf.selection(), None);
}

fn grapheme_boundaries(text: &str) -> Vec<usize> {
    let mut boundaries = vec![0];
    let mut char_offset = 0;
    for g in text.graphemes(true) {
        char_offset += g.chars().count();
        boundaries.push(char_offset);
    }
    boundaries
}

proptest! {
    #[test]
    fn next_of_prev_grapheme_is_always_cluster_boundary(
        text in "[a-z\n\r \u{301}表👨👩👧\u{200d}]{0,40}",
        raw_idx in 0usize..=45,
    ) {
        let buf = Buffer::from_text(&text);
        let boundaries = grapheme_boundaries(&text);
        let idx = raw_idx.min(buf.len_chars());
        let stepped = buf.next_grapheme(buf.prev_grapheme(idx));
        prop_assert!(
            boundaries.contains(&stepped),
            "stepped={stepped} not in boundaries={boundaries:?} for text={text:?} idx={idx}"
        );
    }
}
