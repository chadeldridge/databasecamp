//! Non-modal editing, motions, selection updates, internal clipboard, and vim edit primitives.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::editor::buffer::Buffer;
use crate::editor::history::{GroupHint, UndoRecord};
use crate::editor::selection::{Selection, SelectionKind};

const TAB_SPACES: &str = "    ";

/// A single text replacement against a [`Buffer`] in character indices.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Edit {
    /// Half-open character range to remove before inserting `text`.
    pub range: Range<usize>,
    /// Replacement text inserted at `range.start`.
    pub text: String,
}

impl Buffer {
    /// Applies `edit` with [`GroupHint::Other`], moves cursor to end of `edit.text`, and clears selection.
    pub fn apply(&mut self, edit: &Edit) {
        self.apply_with_hint(edit, GroupHint::Other);
    }

    /// Applies `edit`, records it in undo history using `hint`, moves cursor, and clears selection.
    pub fn apply_with_hint(&mut self, edit: &Edit, hint: GroupHint) {
        let len = self.len_chars();
        let start = edit.range.start.min(len);
        let end = edit.range.end.min(len).max(start);
        let removed = self.slice(start..end);
        let cursor_before = self.cursor();
        let new_cursor = self.replace_raw(start..end, &edit.text);
        self.set_cursor(new_cursor, None);
        let cursor_after = self.cursor();
        self.set_selection(None);
        self.history_mut().record(
            UndoRecord {
                at: start,
                removed,
                inserted: edit.text.clone(),
                cursor_before,
                cursor_after,
            },
            hint,
        );
    }

    /// Starts (or nests) an explicit undo group.
    pub fn begin_undo_group(&mut self) {
        self.history_mut().begin_group();
    }

    /// Ends an explicit undo group; the outermost end closes the group.
    pub fn end_undo_group(&mut self) {
        self.history_mut().end_group();
    }

    /// Closes any open implicit typing undo group.
    pub fn break_group(&mut self) {
        self.history_mut().break_group();
    }

    /// Undoes up to `n` history groups, returning `true` if at least one group was undone.
    pub fn undo(&mut self, n: usize) -> bool {
        let mut undone = false;
        for _ in 0..n {
            let Some(group) = self.history_mut().pop_undo() else {
                break;
            };
            for rec in group.iter().rev() {
                let end = rec.at + rec.inserted.chars().count();
                let _ = self.replace_raw(rec.at..end, &rec.removed);
                self.set_cursor(rec.cursor_before, None);
            }
            self.set_selection(None);
            self.history_mut().push_redo(group);
            undone = true;
        }
        undone
    }

    /// Redoes up to `n` history groups, returning `true` if at least one group was redone.
    pub fn redo(&mut self, n: usize) -> bool {
        let mut redone = false;
        for _ in 0..n {
            let Some(group) = self.history_mut().pop_redo() else {
                break;
            };
            for rec in &group {
                let end = rec.at + rec.removed.chars().count();
                let _ = self.replace_raw(rec.at..end, &rec.inserted);
                self.set_cursor(rec.cursor_after, None);
            }
            self.set_selection(None);
            self.history_mut().push_undo_group(group);
            redone = true;
        }
        redone
    }

    /// Replaces logical line range `lines` with `new` as a single undoable [`Edit`].
    pub fn replace_lines(&mut self, lines: Range<usize>, new: &[String]) {
        let total = self.line_count();
        let start_line = lines.start.min(total);
        let end_line = lines.end.min(total).max(start_line);
        let start = self.line_to_char(start_line);
        let end = if end_line < total {
            self.line_to_char(end_line)
        } else {
            self.len_chars()
        };
        let mut text = new.join("\n");
        let had_trailing_nl = end > start && self.char_at(end - 1) == Some('\n');
        if !new.is_empty() && had_trailing_nl {
            text.push('\n');
        }
        self.apply(&Edit {
            range: start..end,
            text,
        });
    }
}

/// Cursor motion targets for non-modal navigation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    PageUp(usize),
    PageDown(usize),
}

/// Editing intents routed to the active [`EditorState`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum EditorMsg {
    Insert(String),
    Newline,
    Tab,
    Backspace,
    Delete,
    Move {
        motion: Motion,
        extend: bool,
    },
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo(usize),
    Redo(usize),
    MoveTo {
        cursor: usize,
        desired_col: Option<usize>,
    },
    Edit(Edit),
    BeginUndoGroup,
    EndUndoGroup,
    SetSelection(Option<Selection>),
}

/// State of a single editor tab: buffer, internal clipboard, and viewport scroll offset.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct EditorState {
    /// Text buffer with cursor and selection.
    pub buffer: Buffer,
    /// Internal clipboard text for copy/cut/paste.
    pub clipboard: String,
    /// Viewport scroll offset `(row, col)`.
    pub scroll: (usize, usize),
}

impl EditorState {
    /// Creates an empty editor state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an editor state initialized with `text`.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        Self {
            buffer: Buffer::from_text(text),
            clipboard: String::new(),
            scroll: (0, 0),
        }
    }

    /// Returns the currently selected text, or `None` when there is no non-empty selection.
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        Some(self.buffer.slice(self.non_empty_selection_range()?))
    }

    /// Applies an [`EditorMsg`] to this editor state.
    pub fn apply(&mut self, msg: EditorMsg) {
        match msg {
            EditorMsg::Insert(text) => self.insert_text(text),
            EditorMsg::Newline => self.replace_selection_or_insert("\n".to_string()),
            EditorMsg::Tab => self.replace_selection_or_insert(TAB_SPACES.to_string()),
            EditorMsg::Backspace => self.delete_grapheme(true),
            EditorMsg::Delete => self.delete_grapheme(false),
            EditorMsg::Move { motion, extend } => self.move_cursor(motion, extend),
            EditorMsg::SelectAll => {
                self.buffer.break_group();
                let end = self.buffer.len_chars();
                self.buffer.set_cursor(end, None);
                self.buffer.set_selection(Some(Selection {
                    anchor: 0,
                    head: end,
                    kind: SelectionKind::Char,
                }));
            }
            EditorMsg::Copy => {
                if let Some(text) = self.selected_text() {
                    self.clipboard = text;
                }
            }
            EditorMsg::Cut => {
                if let Some(range) = self.non_empty_selection_range() {
                    self.clipboard = self.buffer.slice(range.clone());
                    self.buffer.apply(&Edit {
                        range,
                        text: String::new(),
                    });
                }
            }
            EditorMsg::Paste => {
                if !self.clipboard.is_empty() || self.non_empty_selection_range().is_some() {
                    self.replace_selection_or_insert(self.clipboard.clone());
                }
            }
            EditorMsg::MoveTo {
                cursor,
                desired_col,
            } => {
                self.buffer.break_group();
                self.buffer.set_cursor(cursor, desired_col);
            }
            EditorMsg::Edit(edit) => self.buffer.apply(&edit),
            EditorMsg::SetSelection(sel) => self.buffer.set_selection(sel),
            EditorMsg::Undo(n) => {
                let _ = self.buffer.undo(n);
            }
            EditorMsg::Redo(n) => {
                let _ = self.buffer.redo(n);
            }
            EditorMsg::BeginUndoGroup => self.buffer.begin_undo_group(),
            EditorMsg::EndUndoGroup => self.buffer.end_undo_group(),
        }
    }

    fn insert_text(&mut self, text: String) {
        if let Some(range) = self.non_empty_selection_range() {
            self.buffer
                .apply_with_hint(&Edit { range, text }, GroupHint::Other);
            return;
        }
        let hint = if is_single_non_ws_grapheme(&text) {
            GroupHint::Typing
        } else {
            GroupHint::Other
        };
        let cur = self.buffer.cursor();
        self.buffer.apply_with_hint(
            &Edit {
                range: cur..cur,
                text,
            },
            hint,
        );
    }

    fn non_empty_selection_range(&self) -> Option<Range<usize>> {
        let range = self.buffer.selection()?.range();
        (!range.is_empty()).then_some(range)
    }

    fn replace_selection_or_insert(&mut self, text: String) {
        let range = self.non_empty_selection_range().unwrap_or_else(|| {
            let cur = self.buffer.cursor();
            cur..cur
        });
        self.buffer.apply(&Edit { range, text });
    }

    fn delete_grapheme(&mut self, backward: bool) {
        if let Some(range) = self.non_empty_selection_range() {
            self.buffer.apply(&Edit {
                range,
                text: String::new(),
            });
            return;
        }
        let cur = self.buffer.cursor();
        let range = if backward && cur > 0 {
            Some(self.buffer.prev_grapheme(cur)..cur)
        } else if !backward && cur < self.buffer.len_chars() {
            Some(cur..self.buffer.next_grapheme(cur))
        } else {
            None
        };
        if let Some(range) = range {
            self.buffer.apply(&Edit {
                range,
                text: String::new(),
            });
        }
    }

    fn move_cursor(&mut self, motion: Motion, extend: bool) {
        self.buffer.break_group();
        let cur = self.buffer.cursor();
        let anchor = self.buffer.selection().map_or(cur, |s| s.anchor);
        let (target, goal_col) = match motion {
            Motion::Left => (self.buffer.prev_grapheme(cur), None),
            Motion::Right => (self.buffer.next_grapheme(cur), None),
            Motion::WordLeft => (self.buffer.prev_word_start(cur), None),
            Motion::WordRight => (self.buffer.next_word_start(cur), None),
            Motion::LineStart => (
                self.buffer.line_to_char(self.buffer.char_to_line(cur)),
                None,
            ),
            Motion::LineEnd => {
                let line = self.buffer.char_to_line(cur);
                (
                    self.buffer.line_to_char(line) + self.buffer.line_len(line),
                    None,
                )
            }
            Motion::DocStart => (0, None),
            Motion::DocEnd => (self.buffer.len_chars(), None),
            Motion::Up => self.move_vertical(cur, 1, false),
            Motion::Down => self.move_vertical(cur, 1, true),
            Motion::PageUp(n) => self.move_vertical(cur, n, false),
            Motion::PageDown(n) => self.move_vertical(cur, n, true),
        };
        self.buffer.set_cursor(target, goal_col);
        self.buffer.set_selection(extend.then(|| Selection {
            anchor,
            head: self.buffer.cursor(),
            kind: SelectionKind::Char,
        }));
    }

    fn move_vertical(&self, cur: usize, lines: usize, down: bool) -> (usize, Option<usize>) {
        let goal = self
            .buffer
            .goal_col()
            .unwrap_or_else(|| self.buffer.display_col(cur));
        let line = self.buffer.char_to_line(cur);
        let max_line = self.buffer.len_lines().saturating_sub(1);
        let target = if !down && line == 0 {
            0
        } else if down && line >= max_line {
            self.buffer.len_chars()
        } else {
            let target_line = if down {
                line.saturating_add(lines).min(max_line)
            } else {
                line.saturating_sub(lines)
            };
            self.buffer.char_at_display_col(target_line, goal)
        };
        (target, Some(goal))
    }
}

fn is_single_non_ws_grapheme(text: &str) -> bool {
    let mut graphemes = text.graphemes(true);
    match (graphemes.next(), graphemes.next()) {
        (Some(g), None) => !g.chars().all(char::is_whitespace),
        _ => false,
    }
}
