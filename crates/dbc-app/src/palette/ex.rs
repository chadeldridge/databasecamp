//! Ex range parsing and resolution.

pub mod range;

pub use range::{
    Addr, ExCtx, LineRange, RangeSpec, parse_addr, parse_range, resolve, resolve_dest,
    resolve_with_note,
};

/// Errors returned when parsing, resolving, or executing an ex command.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ExError {
    /// Range syntax or address value was invalid (for example `:0d`).
    #[error("invalid range")]
    InvalidRange,
    /// `'<` or `'>` was referenced without a prior visual selection.
    #[error("no visual selection")]
    NoVisual,
    /// Resolved 1-based line number exceeded buffer line count.
    #[error("line {0} is past the end ({1} lines)")]
    PastEnd(usize, usize),
    /// Other ex command syntax error.
    #[error("{0}")]
    Syntax(String),
    /// Command or feature requires modal Vim mode.
    #[error("{0} needs vim mode")]
    NeedsVim(&'static str),
}
