//! Error types.

use thiserror::Error;

/// Returned when a string is not a valid access mode name.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown access mode {input:?}; expected one of: view, edit, manage, admin")]
pub struct ParseModeError {
    input: String,
}

impl ParseModeError {
    pub(crate) fn new(input: &str) -> Self {
        Self {
            input: input.to_owned(),
        }
    }
}
