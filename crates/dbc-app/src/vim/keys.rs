//! Parser for Vim key-notation strings (such as `"iX<Esc>"`, `"<C-r>"`, `"d<lt>w"`).

use crate::input::{Key, KeyCode, Modifiers};

/// Error returned when a Vim key-notation string contains an invalid or unclosed token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid vim key token: {token:?}")]
pub struct KeyParseError {
    token: String,
}

impl KeyParseError {
    fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
        }
    }

    /// Returns the invalid token that caused parsing to fail.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }
}

/// Parses a Vim key-notation string into a sequence of normalized [`Key`] events.
///
/// # Errors
///
/// Returns [`KeyParseError`] on unclosed `<...>` sequences, invalid or duplicate modifiers, or
/// unrecognized key names.
pub fn parse(s: &str) -> Result<Vec<Key>, KeyParseError> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(ch) = rest.chars().next() {
        if ch == '<' {
            let close = rest.find('>').ok_or_else(|| KeyParseError::new(rest))?;
            out.push(parse_angle_token(&rest[..=close], &rest[1..close])?);
            rest = &rest[close + 1..];
        } else {
            out.push(Key::plain(KeyCode::Char(ch)));
            rest = &rest[ch.len_utf8()..];
        }
    }
    Ok(out)
}

fn parse_angle_token(token: &str, mut inner: &str) -> Result<Key, KeyParseError> {
    let mut mods = Modifiers::default();
    while inner.len() >= 2 && inner.as_bytes()[1] == b'-' {
        let flag = match inner.as_bytes()[0].to_ascii_lowercase() {
            b'c' => &mut mods.ctrl,
            b'm' | b'a' => &mut mods.alt,
            b's' => &mut mods.shift,
            b'd' => &mut mods.super_,
            _ => return Err(KeyParseError::new(token)),
        };
        if *flag {
            return Err(KeyParseError::new(token));
        }
        *flag = true;
        inner = &inner[2..];
    }
    let code = parse_named_code(inner).or_else(|| {
        let mut chars = inner.chars();
        (mods != Modifiers::default())
            .then(|| {
                chars
                    .next()
                    .filter(|_| chars.next().is_none())
                    .map(KeyCode::Char)
            })
            .flatten()
    });
    code.map(|c| Key::new(c, mods))
        .ok_or_else(|| KeyParseError::new(token))
}

fn parse_named_code(name: &str) -> Option<KeyCode> {
    match name.to_ascii_lowercase().as_str() {
        "esc" | "escape" => Some(KeyCode::Esc),
        "cr" | "enter" | "return" => Some(KeyCode::Enter),
        "bs" | "backspace" => Some(KeyCode::Backspace),
        "tab" => Some(KeyCode::Tab),
        "backtab" => Some(KeyCode::BackTab),
        "space" => Some(KeyCode::Char(' ')),
        "lt" => Some(KeyCode::Char('<')),
        "up" => Some(KeyCode::Up),
        "down" => Some(KeyCode::Down),
        "left" => Some(KeyCode::Left),
        "right" => Some(KeyCode::Right),
        "del" | "delete" => Some(KeyCode::Delete),
        "home" => Some(KeyCode::Home),
        "end" => Some(KeyCode::End),
        "pageup" | "pgup" => Some(KeyCode::PageUp),
        "pagedown" | "pgdn" => Some(KeyCode::PageDown),
        "insert" | "ins" => Some(KeyCode::Insert),
        other => other
            .strip_prefix('f')
            .and_then(|d| d.parse::<u8>().ok())
            .filter(|n| (1..=24).contains(n))
            .map(KeyCode::F),
    }
}

#[cfg(test)]
mod tests {
    use super::parse;
    use crate::input::Key;

    #[test]
    fn parses_vim_key_notation_and_rejects_invalid() {
        let k = |s| Key::parse(s).expect("valid key");
        assert_eq!(parse("d<lt>w"), Ok(vec![k("d"), k("<"), k("w")]));
        assert_eq!(parse("<C-r>"), Ok(vec![Key::ctrl('r')]));
        assert_eq!(parse("<C-S-t>"), Ok(vec![k("ctrl-shift-t")]));
        let want: Vec<Key> = "esc enter backspace tab space alt-1 alt-x up down left right del \
            home end pageup pagedown f1 f24"
            .split_whitespace()
            .map(k)
            .collect();
        let got = parse(
            "<Esc><CR><BS><Tab><Space><M-1><A-x><Up><Down><Left><Right><Del><Home><End><PageUp><PageDown><F1><F24>",
        );
        assert_eq!(got, Ok(want));
        for bad in ["<Bogus>", "a<Esc", "<>", "<C-C-r>", "<F0>", "<F25>"] {
            assert!(parse(bad).is_err(), "{bad} must fail");
        }
    }
}
