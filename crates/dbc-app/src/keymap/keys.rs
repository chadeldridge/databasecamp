//! Key sequence syntax parsing and location-bearing keymap errors.

use crate::input::Key;

/// Error returned when parsing a keymap context expression or key sequence.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum KeymapError {
    /// Parse error with file, 1-based line, and 1-based column.
    #[error("{file}:{line}:{col}: {msg}")]
    At {
        file: String,
        line: usize,
        col: usize,
        msg: String,
    },
}

impl KeymapError {
    pub(crate) fn at(file: &str, line: usize, col: usize, msg: impl Into<String>) -> Self {
        Self::At {
            file: file.to_owned(),
            line,
            col,
            msg: msg.into(),
        }
    }

    /// Returns the 1-based line number of this error.
    #[must_use]
    pub const fn line(&self) -> usize {
        match self {
            Self::At { line, .. } => *line,
        }
    }
}

/// Parses a whitespace-separated sequence of key chords via [`Key::parse`].
///
/// # Errors
///
/// Returns [`KeymapError::At`] if `src` is empty or any chord token is invalid.
pub fn parse_keys(src: &str) -> Result<Vec<Key>, KeymapError> {
    let mut keys = Vec::new();
    let mut offset = 0;
    for part in src.split_whitespace() {
        let col = src[offset..].find(part).map_or(offset, |i| offset + i) + 1;
        offset = col - 1 + part.len();
        let key = Key::parse(part).map_err(|e| KeymapError::at("<keys>", 1, col, e.to_string()))?;
        keys.push(key);
    }
    if keys.is_empty() {
        return Err(KeymapError::at("<keys>", 1, 1, "empty key sequence"));
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{KeyCode, Modifiers};

    #[test]
    fn parses_chords_and_sequences() {
        assert_eq!(
            parse_keys("ctrl-shift-p"),
            Ok(vec![Key {
                code: KeyCode::Char('p'),
                mods: Modifiers {
                    ctrl: true,
                    shift: true,
                    ..Default::default()
                },
            }])
        );
        assert_eq!(parse_keys("g g").map(|v| v.len()), Ok(2));
        assert!(parse_keys("  ctrl-r   r ").is_ok_and(|v| v.len() == 2));
    }

    #[test]
    fn rejects_empty_and_invalid_tokens_with_location() {
        assert_eq!(parse_keys("").map_err(|e| e.line()), Err(1));
        assert_eq!(parse_keys("   ").map_err(|e| e.line()), Err(1));
        assert_eq!(parse_keys("g ctrl-").map_err(|e| e.line()), Err(1));
        assert!(parse_keys("g ctrl-").is_err_and(|e| e.to_string().contains("<keys>:1:3:")));
    }
}
