//! Text selection types shared across non-modal and modal editing.

use std::ops::Range;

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
