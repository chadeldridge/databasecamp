//! `:normal` Vim key-notation parsing (R8).

use crate::input::Key;
use crate::vim;

use super::ExError;

/// Parses a Vim key-notation string (`A;<Esc>`, `<CR>`, `<Tab>`, `<BS>`, `<lt>`, `<C-x>`) per R8.
///
/// # Errors
/// Returns [`ExError::Syntax`] if the key notation contains an unclosed or unknown token.
pub fn parse_normal_keys(src: &str) -> Result<Vec<Key>, ExError> {
    vim::keys::parse(src).map_err(|err| ExError::Syntax(err.to_string()))
}
