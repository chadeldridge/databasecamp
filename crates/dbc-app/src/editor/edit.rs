//! Non-modal editing, motions, selection updates, internal clipboard, and vim edit primitives.

use std::ops::Range;

use crate::editor::buffer::Buffer;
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
    /// Applies `edit` to the buffer, moves the cursor to the end of `edit.text`, and clears selection.
    pub fn apply(&mut self, edit: &Edit) {
        let new_cursor = self.replace_raw(edit.range.clone(), &edit.text);
        self.set_cursor(new_cursor, None);
        self.set_selection(None);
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
            EditorMsg::Insert(text) => self.replace_selection_or_insert(text),
            EditorMsg::Newline => self.replace_selection_or_insert("\n".to_string()),
            EditorMsg::Tab => self.replace_selection_or_insert(TAB_SPACES.to_string()),
            EditorMsg::Backspace => self.delete_grapheme(true),
            EditorMsg::Delete => self.delete_grapheme(false),
            EditorMsg::Move { motion, extend } => self.move_cursor(motion, extend),
            EditorMsg::SelectAll => {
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
            } => self.buffer.set_cursor(cursor, desired_col),
            EditorMsg::Edit(edit) => self.buffer.apply(&edit),
            EditorMsg::SetSelection(sel) => self.buffer.set_selection(sel),
            EditorMsg::Undo(_)
            | EditorMsg::Redo(_)
            | EditorMsg::BeginUndoGroup
            | EditorMsg::EndUndoGroup => {}
        }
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
