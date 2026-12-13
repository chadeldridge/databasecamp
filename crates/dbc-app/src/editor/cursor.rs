//! Grapheme-aware cursor, word motion, and display-column helpers.

use ropey::{Rope, RopeSlice};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Cursor position (char index) and sticky visual goal column for vertical motion.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cursor {
    /// Zero-based character index into the buffer rope.
    pub pos: usize,
    /// Sticky display column preserved across vertical motions.
    pub goal_col: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Whitespace,
    Word,
    Punct,
}

fn char_class(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

/// Returns the character length of `slice` excluding any trailing line break.
pub(crate) fn line_len_without_break(slice: RopeSlice<'_>) -> usize {
    let mut len = slice.len_chars();
    if len > 0 && slice.char(len - 1) == '\n' {
        len -= 1;
        if len > 0 && slice.char(len - 1) == '\r' {
            len -= 1;
        }
    } else if len > 0 && slice.char(len - 1) == '\r' {
        len -= 1;
    }
    len
}

/// Returns `slice` as a `String` without its trailing line break.
pub(crate) fn line_text_without_break(slice: RopeSlice<'_>) -> String {
    let len = line_len_without_break(slice);
    slice.slice(..len).into()
}

/// Snaps `at` (clamped to `rope.len_chars()`) backward to the nearest grapheme boundary.
pub(crate) fn snap_to_grapheme_boundary(rope: &Rope, at: usize) -> usize {
    let len = rope.len_chars();
    if at >= len {
        return len;
    }
    let line = rope.char_to_line(at);
    let line_start = rope.line_to_char(line);
    let rel = at - line_start;
    if rel == 0 {
        return line_start;
    }
    let line_str: String = rope.line(line).into();
    let mut offset = 0;
    for g in line_str.graphemes(true) {
        let next = offset + g.chars().count();
        if rel < next {
            return line_start + offset;
        }
        offset = next;
    }
    line_start + offset
}

/// Advances from `at` to the end of the grapheme cluster containing `at`, clamped to `len_chars`.
pub(crate) fn next_grapheme(rope: &Rope, at: usize) -> usize {
    let len = rope.len_chars();
    if at >= len {
        return len;
    }
    let line = rope.char_to_line(at);
    let line_start = rope.line_to_char(line);
    let rel = at - line_start;
    let line_str: String = rope.line(line).into();
    let mut offset = 0;
    for g in line_str.graphemes(true) {
        let next = offset + g.chars().count();
        if next > rel {
            return (line_start + next).min(len);
        }
        offset = next;
    }
    len
}

/// Moves backward from `at` to the start of the preceding grapheme cluster, clamped to `0`.
pub(crate) fn prev_grapheme(rope: &Rope, at: usize) -> usize {
    let clamped = at.min(rope.len_chars());
    if clamped == 0 {
        return 0;
    }
    let line = rope.char_to_line(clamped);
    let line_start = rope.line_to_char(line);
    if clamped == line_start {
        let prev_line = line - 1;
        let prev_str: String = rope.line(prev_line).into();
        let last_len = prev_str
            .graphemes(true)
            .next_back()
            .map_or(0, |g| g.chars().count());
        return clamped.saturating_sub(last_len);
    }
    let rel = clamped - line_start;
    let line_str: String = rope.line(line).into();
    let mut offset = 0;
    for g in line_str.graphemes(true) {
        let next = offset + g.chars().count();
        if next >= rel {
            return line_start + offset;
        }
        offset = next;
    }
    line_start
}

/// Returns the char index of the next word start after `at`.
pub(crate) fn next_word_start(rope: &Rope, at: usize) -> usize {
    let len = rope.len_chars();
    let mut i = snap_to_grapheme_boundary(rope, at);
    if i >= len {
        return len;
    }
    let start_class = char_class(rope.char(i));
    if start_class != CharClass::Whitespace {
        while i < len && char_class(rope.char(i)) == start_class {
            i = next_grapheme(rope, i);
        }
    }
    while i < len && char_class(rope.char(i)) == CharClass::Whitespace {
        i = next_grapheme(rope, i);
    }
    i
}

/// Returns the char index of the previous word start before `at`.
pub(crate) fn prev_word_start(rope: &Rope, at: usize) -> usize {
    let mut i = at.min(rope.len_chars());
    if i == 0 {
        return 0;
    }
    while i > 0 {
        let prev = prev_grapheme(rope, i);
        if char_class(rope.char(prev)) == CharClass::Whitespace {
            i = prev;
        } else {
            break;
        }
    }
    if i == 0 {
        return 0;
    }
    let first = prev_grapheme(rope, i);
    let target_class = char_class(rope.char(first));
    i = first;
    while i > 0 {
        let prev = prev_grapheme(rope, i);
        if char_class(rope.char(prev)) == target_class {
            i = prev;
        } else {
            break;
        }
    }
    i
}

/// Computes the Unicode display width of the line prefix before `at`.
pub(crate) fn display_col(rope: &Rope, at: usize) -> usize {
    let clamped = at.min(rope.len_chars());
    let line = rope.char_to_line(clamped);
    let line_start = rope.line_to_char(line);
    let prefix: String = rope.slice(line_start..clamped).into();
    prefix.graphemes(true).map(UnicodeWidthStr::width).sum()
}

/// Returns the char index of the grapheme boundary on `line` at or before display column `col`.
pub(crate) fn char_at_display_col(rope: &Rope, line: usize, col: usize) -> usize {
    let max_line = rope.len_lines().saturating_sub(1);
    let clamped_line = line.min(max_line);
    let line_start = rope.line_to_char(clamped_line);
    let text = line_text_without_break(rope.line(clamped_line));
    let mut char_offset = 0;
    let mut width = 0;
    for g in text.graphemes(true) {
        let gw = g.width();
        if width + gw > col {
            break;
        }
        width += gw;
        char_offset += g.chars().count();
    }
    line_start + char_offset
}
