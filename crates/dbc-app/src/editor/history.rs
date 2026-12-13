//! Bounded undo/redo history with typing coalescing and nested explicit groups.

const MAX_HISTORY_GROUPS: usize = 1_000;

/// A single reversible text mutation recorded in undo/redo history.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UndoRecord {
    /// Starting character index of the edit.
    pub at: usize,
    /// Text removed at `at`.
    pub removed: String,
    /// Text inserted at `at`.
    pub inserted: String,
    /// Cursor position before the edit.
    pub cursor_before: usize,
    /// Cursor position after the edit.
    pub cursor_after: usize,
}

/// Hint describing whether an edit can coalesce with consecutive typing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupHint {
    /// Single non-whitespace grapheme insertion at the advancing cursor.
    Typing,
    /// Standalone edit that closes any pending typing group.
    Other,
}

/// Bounded undo/redo stack owned by a [`Buffer`](crate::editor::Buffer).
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub(crate) struct History {
    undo: Vec<Vec<UndoRecord>>,
    redo: Vec<Vec<UndoRecord>>,
    open: Vec<UndoRecord>,
    explicit_depth: usize,
}

impl History {
    /// Records an edit according to the active explicit group or `hint`.
    pub(crate) fn record(&mut self, rec: UndoRecord, hint: GroupHint) {
        self.redo.clear();

        if self.explicit_depth > 0 {
            self.open.push(rec);
            return;
        }

        if hint == GroupHint::Typing && rec.removed.is_empty() {
            let can_coalesce = self
                .open
                .last()
                .is_some_and(|prev| prev.removed.is_empty() && prev.cursor_after == rec.at);
            if !can_coalesce {
                self.flush_open();
            }
            self.open.push(rec);
        } else {
            self.flush_open();
            self.push_undo_group(vec![rec]);
        }
    }

    /// Starts (or nests) an explicit undo group.
    pub(crate) fn begin_group(&mut self) {
        if self.explicit_depth == 0 {
            self.flush_open();
        }
        self.explicit_depth = self.explicit_depth.saturating_add(1);
    }

    /// Ends an explicit undo group; closes and commits on the outermost end.
    pub(crate) fn end_group(&mut self) {
        self.explicit_depth = self.explicit_depth.saturating_sub(1);
        if self.explicit_depth == 0 {
            self.flush_open();
        }
    }

    /// Breaks any open implicit typing group (no-op inside explicit groups).
    pub(crate) fn break_group(&mut self) {
        if self.explicit_depth == 0 {
            self.flush_open();
        }
    }

    /// Pops the most recent undo group, flushing any pending open edits first.
    pub(crate) fn pop_undo(&mut self) -> Option<Vec<UndoRecord>> {
        self.explicit_depth = 0;
        self.flush_open();
        self.undo.pop()
    }

    /// Pops the most recent redo group.
    pub(crate) fn pop_redo(&mut self) -> Option<Vec<UndoRecord>> {
        self.redo.pop()
    }

    /// Pushes a group onto the redo stack after undoing it.
    pub(crate) fn push_redo(&mut self, group: Vec<UndoRecord>) {
        if !group.is_empty() {
            self.redo.push(group);
        }
    }

    /// Pushes a group back onto the undo stack after redoing it.
    pub(crate) fn push_undo_group(&mut self, group: Vec<UndoRecord>) {
        if group.is_empty() {
            return;
        }
        if self.undo.len() >= MAX_HISTORY_GROUPS {
            let excess = self.undo.len() + 1 - MAX_HISTORY_GROUPS;
            self.undo.drain(..excess);
        }
        self.undo.push(group);
    }

    fn flush_open(&mut self) {
        if !self.open.is_empty() {
            let group = std::mem::take(&mut self.open);
            self.push_undo_group(group);
        }
    }
}
