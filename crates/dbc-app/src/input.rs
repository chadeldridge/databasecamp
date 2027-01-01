//! Front-end-neutral key representation, canonical parsing, and formatting.

use std::fmt;

/// Front-end-neutral key code.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum KeyCode {
    /// A single Unicode scalar value.
    Char(char),
    /// Function key (`F1` through `F24`).
    F(u8),
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Enter / Return.
    Enter,
    /// Escape.
    Esc,
    /// Tab.
    Tab,
    /// Shift-Tab / `BackTab`.
    BackTab,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Home.
    Home,
    /// End.
    End,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Insert.
    Insert,
}

/// Modifier flags attached to a key press.
#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct Modifiers {
    /// Control key.
    pub ctrl: bool,
    /// Alt / Option key.
    pub alt: bool,
    /// Shift key.
    pub shift: bool,
    /// Super / Command / Windows key.
    pub super_: bool,
}

/// A normalized, front-end-neutral key chord.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    /// The key code.
    pub code: KeyCode,
    /// The modifier flags.
    pub mods: Modifiers,
}

/// Error returned when parsing a key chord string fails.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid key token: {token:?}")]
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

impl Key {
    /// Constructs a normalized [`Key`] from a key code and modifiers.
    ///
    /// Normalization rules:
    /// - When `ctrl`, `alt`, or `super_` is set, ASCII `KeyCode::Char(c)` is folded to lowercase
    ///   while preserving `shift`.
    /// - When none of `ctrl`, `alt`, or `super_` is set:
    ///   - an uppercase `KeyCode::Char(c)` sets `shift = true`;
    ///   - an ASCII lowercase `KeyCode::Char(c)` with `shift = true` is folded to uppercase.
    #[must_use]
    pub fn new(mut code: KeyCode, mut mods: Modifiers) -> Self {
        if let KeyCode::Char(c) = code {
            let has_non_shift = mods.ctrl || mods.alt || mods.super_;
            if has_non_shift {
                code = KeyCode::Char(c.to_ascii_lowercase());
            } else if c.is_uppercase() {
                mods.shift = true;
            } else if mods.shift && c.is_ascii_lowercase() {
                code = KeyCode::Char(c.to_ascii_uppercase());
            }
        }
        Self { code, mods }
    }

    /// Constructs a normalized [`Key`] with no modifiers.
    #[must_use]
    pub fn plain(code: KeyCode) -> Self {
        Self::new(code, Modifiers::default())
    }

    /// Constructs a normalized `Ctrl+<c>` key chord.
    #[must_use]
    pub fn ctrl(c: char) -> Self {
        Self::new(
            KeyCode::Char(c),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        )
    }

    /// Constructs a normalized `Alt+<c>` key chord.
    #[must_use]
    pub fn alt(c: char) -> Self {
        Self::new(
            KeyCode::Char(c),
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        )
    }

    /// Parses a `-`-separated key chord string (such as `"ctrl-shift-p"`, `"f5"`, or `"escape"`).
    ///
    /// # Errors
    ///
    /// Returns [`KeyParseError`] naming the offending token if the input is empty, has an unknown
    /// or duplicate modifier, or has an unrecognized key name.
    pub fn parse(s: &str) -> Result<Self, KeyParseError> {
        let mut mods = Modifiers::default();
        let mut rest = s;

        while let Some((head, tail)) = rest.split_once('-') {
            if head.is_empty() && tail.is_empty() {
                // `rest` is literally `"-"`, which is the hyphen key itself.
                break;
            }
            let flag = if head.eq_ignore_ascii_case("ctrl") {
                &mut mods.ctrl
            } else if head.eq_ignore_ascii_case("alt") {
                &mut mods.alt
            } else if head.eq_ignore_ascii_case("shift") {
                &mut mods.shift
            } else if head.eq_ignore_ascii_case("super") {
                &mut mods.super_
            } else {
                return Err(KeyParseError::new(head));
            };
            if *flag {
                return Err(KeyParseError::new(head));
            }
            *flag = true;
            rest = tail;
        }

        let code = parse_key_code(rest)?;
        Ok(Self::new(code, mods))
    }

    /// Formats this key chord as a concise UI label (for example `"F1"`, `"Alt+1"`, or
    /// `"Ctrl+Shift+P"`).
    #[must_use]
    pub fn display_label(&self) -> String {
        let key = Self::new(self.code, self.mods);
        let has_non_shift = key.mods.ctrl || key.mods.alt || key.mods.super_;
        let omit_shift = !has_non_shift && matches!(key.code, KeyCode::Char(c) if c.is_uppercase());
        let mut out = String::new();
        if key.mods.ctrl {
            out.push_str("Ctrl+");
        }
        if key.mods.alt {
            out.push_str("Alt+");
        }
        if key.mods.shift && !omit_shift {
            out.push_str("Shift+");
        }
        if key.mods.super_ {
            out.push_str("Super+");
        }
        match key.code {
            KeyCode::Char(' ') => out.push_str("Space"),
            KeyCode::Char(c) if has_non_shift && c.is_ascii_lowercase() => {
                out.push(c.to_ascii_uppercase());
            }
            KeyCode::Char(c) => out.push(c),
            KeyCode::F(n) => {
                out.push('F');
                out.push_str(&n.to_string());
            }
            KeyCode::Up => out.push_str("Up"),
            KeyCode::Down => out.push_str("Down"),
            KeyCode::Left => out.push_str("Left"),
            KeyCode::Right => out.push_str("Right"),
            KeyCode::Enter => out.push_str("Enter"),
            KeyCode::Esc => out.push_str("Esc"),
            KeyCode::Tab => out.push_str("Tab"),
            KeyCode::BackTab => out.push_str("Shift+Tab"),
            KeyCode::Backspace => out.push_str("Backspace"),
            KeyCode::Delete => out.push_str("Del"),
            KeyCode::Home => out.push_str("Home"),
            KeyCode::End => out.push_str("End"),
            KeyCode::PageUp => out.push_str("PgUp"),
            KeyCode::PageDown => out.push_str("PgDn"),
            KeyCode::Insert => out.push_str("Ins"),
        }
        out
    }
}

/// Formats a sequence of key chords as a space-separated UI label.
#[must_use]
pub fn format_keys_label(keys: &[Key]) -> String {
    keys.iter()
        .map(Key::display_label)
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_key_code(token: &str) -> Result<KeyCode, KeyParseError> {
    if token.is_empty() {
        return Err(KeyParseError::new(token));
    }

    let mut chars = token.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Ok(KeyCode::Char(c));
    }

    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "space" => Ok(KeyCode::Char(' ')),
        "up" => Ok(KeyCode::Up),
        "down" => Ok(KeyCode::Down),
        "left" => Ok(KeyCode::Left),
        "right" => Ok(KeyCode::Right),
        "enter" => Ok(KeyCode::Enter),
        "escape" | "esc" => Ok(KeyCode::Esc),
        "tab" => Ok(KeyCode::Tab),
        "backtab" => Ok(KeyCode::BackTab),
        "backspace" => Ok(KeyCode::Backspace),
        "delete" | "del" => Ok(KeyCode::Delete),
        "home" => Ok(KeyCode::Home),
        "end" => Ok(KeyCode::End),
        "pageup" | "pgup" => Ok(KeyCode::PageUp),
        "pagedown" | "pgdn" => Ok(KeyCode::PageDown),
        "insert" | "ins" => Ok(KeyCode::Insert),
        other => {
            if let Some(digits) = other.strip_prefix('f')
                && let Ok(n) = digits.parse::<u8>()
                && (1..=24).contains(&n)
            {
                return Ok(KeyCode::F(n));
            }
            Err(KeyParseError::new(token))
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = Self::new(self.code, self.mods);
        let has_non_shift = key.mods.ctrl || key.mods.alt || key.mods.super_;
        let omit_shift = !has_non_shift && matches!(key.code, KeyCode::Char(c) if c.is_uppercase());

        if key.mods.ctrl {
            f.write_str("ctrl-")?;
        }
        if key.mods.alt {
            f.write_str("alt-")?;
        }
        if key.mods.shift && !omit_shift {
            f.write_str("shift-")?;
        }
        if key.mods.super_ {
            f.write_str("super-")?;
        }

        match key.code {
            KeyCode::Char(' ') => f.write_str("space"),
            KeyCode::Char(c) => write!(f, "{c}"),
            KeyCode::F(n) => write!(f, "f{n}"),
            KeyCode::Up => f.write_str("up"),
            KeyCode::Down => f.write_str("down"),
            KeyCode::Left => f.write_str("left"),
            KeyCode::Right => f.write_str("right"),
            KeyCode::Enter => f.write_str("enter"),
            KeyCode::Esc => f.write_str("escape"),
            KeyCode::Tab => f.write_str("tab"),
            KeyCode::BackTab => f.write_str("backtab"),
            KeyCode::Backspace => f.write_str("backspace"),
            KeyCode::Delete => f.write_str("delete"),
            KeyCode::Home => f.write_str("home"),
            KeyCode::End => f.write_str("end"),
            KeyCode::PageUp => f.write_str("pageup"),
            KeyCode::PageDown => f.write_str("pagedown"),
            KeyCode::Insert => f.write_str("insert"),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{Key, KeyCode, Modifiers};

    const ALL_MODIFIERS: [Modifiers; 16] = {
        let mut out = [Modifiers {
            ctrl: false,
            alt: false,
            shift: false,
            super_: false,
        }; 16];
        let mut i = 0;
        while i < 16 {
            out[i] = Modifiers {
                ctrl: (i & 1) != 0,
                alt: (i & 2) != 0,
                shift: (i & 4) != 0,
                super_: (i & 8) != 0,
            };
            i += 1;
        }
        out
    };

    fn all_non_char_codes() -> Vec<KeyCode> {
        let mut codes = vec![
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::Backspace,
            KeyCode::Delete,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::Insert,
        ];
        for n in 1..=24 {
            codes.push(KeyCode::F(n));
        }
        codes
    }

    #[test]
    fn parse_ctrl_shift_p_and_normalization() {
        let ctrl_shift = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        };
        let expected = Key {
            code: KeyCode::Char('p'),
            mods: ctrl_shift,
        };
        assert_eq!(Key::parse("ctrl-shift-p"), Ok(expected));
        assert_eq!(Key::new(KeyCode::Char('P'), ctrl_shift), expected);
        assert_eq!(Key::parse("ctrl-shift-P"), Ok(expected));
        assert_eq!(expected.to_string(), "ctrl-shift-p");
    }

    #[test]
    fn parse_function_keys_case_insensitive() {
        assert_eq!(Key::parse("F5"), Ok(Key::plain(KeyCode::F(5))));
        assert_eq!(Key::parse("f5"), Ok(Key::plain(KeyCode::F(5))));
        assert_eq!(Key::parse("f1"), Ok(Key::plain(KeyCode::F(1))));
        assert_eq!(Key::parse("F24"), Ok(Key::plain(KeyCode::F(24))));
    }

    #[test]
    fn parse_common_chords() {
        assert_eq!(
            Key::parse("ctrl-shift-t"),
            Ok(Key::new(
                KeyCode::Char('t'),
                Modifiers {
                    ctrl: true,
                    shift: true,
                    ..Modifiers::default()
                },
            ))
        );
        assert_eq!(
            Key::parse("ctrl-enter"),
            Ok(Key::new(
                KeyCode::Enter,
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
            ))
        );
        assert_eq!(
            Key::parse("ctrl-tab"),
            Ok(Key::new(
                KeyCode::Tab,
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
            ))
        );
        assert_eq!(Key::parse("alt-1"), Ok(Key::alt('1')));
        assert_eq!(Key::parse("enter"), Ok(Key::plain(KeyCode::Enter)));
        assert_eq!(Key::parse("escape"), Ok(Key::plain(KeyCode::Esc)));
        assert_eq!(Key::parse("esc"), Ok(Key::plain(KeyCode::Esc)));
        assert_eq!(Key::parse("a"), Ok(Key::plain(KeyCode::Char('a'))));
        assert_eq!(Key::parse("A"), Ok(Key::parse("shift-a").expect("shift-a")));
        assert_eq!(Key::parse("space"), Ok(Key::plain(KeyCode::Char(' '))));
        assert_eq!(Key::parse(" "), Ok(Key::plain(KeyCode::Char(' '))));
        assert_eq!(Key::parse("-"), Ok(Key::plain(KeyCode::Char('-'))));
        assert_eq!(Key::parse("ctrl--"), Ok(Key::ctrl('-')));
    }

    #[test]
    fn uppercase_char_implies_shift() {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        assert_eq!(
            Key::new(KeyCode::Char('A'), Modifiers::default()),
            Key::new(KeyCode::Char('A'), shift)
        );
        assert_eq!(
            Key::new(KeyCode::Char('a'), shift),
            Key::new(KeyCode::Char('A'), shift)
        );
        assert_eq!(Key::parse("A"), Key::parse("shift-a"));
    }

    #[test]
    fn parse_errors_name_only_bad_token() {
        let err = Key::parse("ctrl-").expect_err("trailing dash must fail");
        assert_eq!(err.token(), "");
        assert!(!err.to_string().contains("ctrl"));

        let err = Key::parse("hyper-a").expect_err("unknown modifier must fail");
        assert_eq!(err.token(), "hyper");
        assert!(err.to_string().contains("hyper"));
        assert!(!err.to_string().contains("-a"));

        assert!(Key::parse("").is_err());
        assert!(Key::parse("ctrl-ctrl-a").is_err());
        assert!(Key::parse("f0").is_err());
        assert!(Key::parse("f25").is_err());
        assert!(Key::parse("--").is_err());
        assert!(Key::parse("-a").is_err());
        assert!(Key::parse("unknown").is_err());
    }

    #[test]
    fn round_trip_all_non_char_codes_and_modifiers() {
        for code in all_non_char_codes() {
            for mods in ALL_MODIFIERS {
                let key = Key::new(code, mods);
                let formatted = key.to_string();
                let parsed = Key::parse(&formatted)
                    .unwrap_or_else(|e| panic!("failed to parse {formatted:?}: {e}"));
                assert_eq!(parsed, key, "round-trip mismatch for {formatted:?}");
            }
        }
    }

    #[test]
    fn round_trip_edge_case_chars_and_modifiers() {
        let edge_chars = [
            'a', 'A', 'z', 'Z', '0', '-', ' ', '\t', '!', 'é', 'É', 'Ω', '🎉',
        ];
        for c in edge_chars {
            for mods in ALL_MODIFIERS {
                let key = Key::new(KeyCode::Char(c), mods);
                let formatted = key.to_string();
                let parsed = Key::parse(&formatted)
                    .unwrap_or_else(|e| panic!("failed to parse {formatted:?} for {key:?}: {e}"));
                assert_eq!(parsed, key, "round-trip mismatch for {formatted:?}");
            }
        }
    }

    proptest! {
        #[test]
        fn round_trip_any_char_and_modifiers(
            c in any::<char>(),
            ctrl in any::<bool>(),
            alt in any::<bool>(),
            shift in any::<bool>(),
            super_ in any::<bool>(),
        ) {
            let mods = Modifiers { ctrl, alt, shift, super_ };
            let key = Key::new(KeyCode::Char(c), mods);
            let formatted = key.to_string();
            let parsed = Key::parse(&formatted).expect("formatted key must parse");
            prop_assert_eq!(parsed, key);
        }
    }

    #[test]
    fn display_label_formats_human_readable_chords() {
        let label = |s: &str| Key::parse(s).expect("valid key").display_label();
        assert_eq!(label("f1"), "F1");
        assert_eq!(label("alt-1"), "Alt+1");
        assert_eq!(label("ctrl-shift-p"), "Ctrl+Shift+P");
        assert_eq!(label("space"), "Space");
        assert_eq!(label("backtab"), "Shift+Tab");
        assert_eq!(label("escape"), "Esc");
        assert_eq!(label("pageup"), "PgUp");
        assert_eq!(label("pagedown"), "PgDn");
        assert_eq!(label("delete"), "Del");
        assert_eq!(label("insert"), "Ins");
        let gg = [
            Key::parse("g").expect("valid key"),
            Key::parse("g").expect("valid key"),
        ];
        assert_eq!(super::format_keys_label(&gg), "g g");
    }
}
