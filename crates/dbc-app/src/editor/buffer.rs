//! Rope-backed SQL text buffer with grapheme-aware cursor and selection state.

use std::ops::Range;

use ropey::Rope;

use crate::editor::cursor::{
    self, Cursor, char_at_display_col, display_col, line_len_without_break,
    line_text_without_break, next_grapheme, next_word_start, prev_grapheme, prev_word_start,
};

/// Granularity of an editor text selection.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SelectionKind {
    /// Character-wise selection.
    #[default]
    Char,
    /// Line-wise selection.
    Line,
    /// Block-wise (rectangular) selection.
    Block,
}

/// Active text selection defined by an anchor and moving head (char indices).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Selection {
    /// Fixed starting char index of the selection.
    pub anchor: usize,
    /// Active moving char index of the selection.
    pub head: usize,
    /// Selection granularity.
    pub kind: SelectionKind,
}

impl Selection {
    /// Returns the ordered half-open char range `min(anchor, head)..max(anchor, head)`.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

/// Rope-backed text document holding cursor and selection state.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct Buffer {
    rope: Rope,
    cursor: Cursor,
    selection: Option<Selection>,
}

impl Buffer {
    /// Creates an empty text buffer with the cursor at index `0`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a text buffer initialized with `s` and the cursor at index `0`.
    #[must_use]
    pub fn from_text(s: &str) -> Self {
        Self {
            rope: Rope::from_str(s),
            cursor: Cursor::default(),
            selection: None,
        }
    }

    /// Returns the entire buffer text as a `String`.
    #[must_use]
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Returns the total number of Unicode scalar values (`char`s) in the buffer.
    #[must_use]
    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    /// Returns `true` if the buffer contains no characters.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rope.len_chars() == 0
    }

    /// Returns the ropey line count (`"a\n"` has 2 lines, the second empty).
    #[must_use]
    pub fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }

    /// Returns the logical line count, excluding a final terminating `\n` (minimum `1`).
    #[must_use]
    pub fn line_count(&self) -> usize {
        let len = self.rope.len_chars();
        if len > 0 && self.rope.char(len - 1) == '\n' {
            self.rope.len_lines().saturating_sub(1).max(1)
        } else {
            self.rope.len_lines().max(1)
        }
    }

    /// Returns the text of `line` without its trailing line break.
    #[must_use]
    pub fn line_text(&self, line: usize) -> String {
        if line >= self.rope.len_lines() {
            return String::new();
        }
        line_text_without_break(self.rope.line(line))
    }

    /// Returns the character length of `line` excluding its trailing line break.
    #[must_use]
    pub fn line_len(&self, line: usize) -> usize {
        if line >= self.rope.len_lines() {
            return 0;
        }
        line_len_without_break(self.rope.line(line))
    }

    /// Returns the starting character index of `line`, clamped to `len_chars()`.
    #[must_use]
    pub fn line_to_char(&self, line: usize) -> usize {
        if line >= self.rope.len_lines() {
            return self.rope.len_chars();
        }
        self.rope.line_to_char(line)
    }

    /// Returns the zero-based line index containing character index `idx`.
    #[must_use]
    pub fn char_to_line(&self, idx: usize) -> usize {
        self.rope.char_to_line(idx.min(self.rope.len_chars()))
    }

    /// Returns the character at `idx`, or `None` if `idx >= len_chars()`.
    #[must_use]
    pub fn char_at(&self, idx: usize) -> Option<char> {
        self.rope.get_char(idx)
    }

    /// Returns the substring for character index `range`, clamped to buffer bounds.
    #[must_use]
    pub fn slice(&self, range: Range<usize>) -> String {
        let len = self.rope.len_chars();
        let start = range.start.min(len);
        let end = range.end.min(len);
        if start >= end {
            return String::new();
        }
        self.rope.slice(start..end).into()
    }

    /// Converts a character index `at` into `(line, col)` where `col` is in characters.
    #[must_use]
    pub fn line_col(&self, at: usize) -> (usize, usize) {
        let clamped = at.min(self.rope.len_chars());
        let line = self.rope.char_to_line(clamped);
        let col = clamped - self.rope.line_to_char(line);
        (line, col)
    }

    /// Converts `(line, col)` (in characters) to a character index, clamping out-of-bounds values.
    #[must_use]
    pub fn to_index(&self, line: usize, col: usize) -> usize {
        let max_line = self.rope.len_lines().saturating_sub(1);
        let clamped_line = line.min(max_line);
        let line_start = self.rope.line_to_char(clamped_line);
        let clamped_col = col.min(self.line_len(clamped_line));
        line_start + clamped_col
    }

    /// Returns the character index of the next grapheme boundary after `at`, clamped to `len_chars()`.
    #[must_use]
    pub fn next_grapheme(&self, at: usize) -> usize {
        next_grapheme(&self.rope, at)
    }

    /// Returns the character index of the previous grapheme boundary before `at`, clamped to `0`.
    #[must_use]
    pub fn prev_grapheme(&self, at: usize) -> usize {
        prev_grapheme(&self.rope, at)
    }

    /// Returns the character index of the next word start after `at`.
    #[must_use]
    pub fn next_word_start(&self, at: usize) -> usize {
        next_word_start(&self.rope, at)
    }

    /// Returns the character index of the previous word start before `at`.
    #[must_use]
    pub fn prev_word_start(&self, at: usize) -> usize {
        prev_word_start(&self.rope, at)
    }

    /// Returns the Unicode display width of the line prefix before `at`.
    #[must_use]
    pub fn display_col(&self, at: usize) -> usize {
        display_col(&self.rope, at)
    }

    /// Returns the character index of the grapheme boundary on `line` at or before display column `col`.
    #[must_use]
    pub fn char_at_display_col(&self, line: usize, col: usize) -> usize {
        char_at_display_col(&self.rope, line, col)
    }

    /// Returns the current cursor character index.
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor.pos
    }

    /// Returns the sticky visual goal column, if set.
    #[must_use]
    pub const fn goal_col(&self) -> Option<usize> {
        self.cursor.goal_col
    }

    /// Moves the cursor to `at` (snapped to a grapheme boundary) and updates `goal_col`.
    pub fn set_cursor(&mut self, at: usize, goal_col: Option<usize>) {
        self.cursor.pos = cursor::snap_to_grapheme_boundary(&self.rope, at);
        self.cursor.goal_col = goal_col;
    }

    /// Returns the active selection, if any.
    #[must_use]
    pub const fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    /// Replaces the active selection.
    pub const fn set_selection(&mut self, s: Option<Selection>) {
        self.selection = s;
    }
}
