//! Vim mode types shared across the keymap and modal editing engine.

/// Active Vim mode when modal editing is enabled.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum VimMode {
    /// Normal command mode.
    Normal,
    /// Insert mode.
    Insert,
    /// Visual selection mode.
    Visual(VisualKind),
    /// Replace mode.
    Replace,
    /// Operator-pending mode (after an operator awaiting a motion or text object).
    OperatorPending,
}

/// Visual selection geometry in Vim mode.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum VisualKind {
    /// Character-wise selection.
    Char,
    /// Line-wise selection.
    Line,
    /// Block-wise selection.
    Block,
}
