//! Literal-with-anchors pattern matching for `:s`, `:g`, and `:v` (R1).

use std::ops::Range;

use super::ExError;

/// Case-sensitivity mode for ex pattern matching.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaseMode {
    /// Case-insensitive unless the pattern contains an uppercase character.
    Smart,
    /// Always case-sensitive (`I` flag).
    Sensitive,
    /// Always case-insensitive (`i` flag).
    Insensitive,
}

const ANCHOR_START: u8 = 1;
const ANCHOR_END: u8 = 2;
const IGNORE_CASE: u8 = 4;
const LITERAL_SPECIALS: u8 = 8;

/// Parsed R1 pattern: literal text with optional `^`/`$` anchors and `\` escapes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pattern {
    literal: String,
    flags: u8,
}

/// Parses `src` according to the R1 literal pattern subset.
///
/// # Errors
/// Returns [`ExError::Syntax`] if `src` ends with an unescaped trailing backslash.
pub fn parse_pattern(src: &str, case: CaseMode) -> Result<Pattern, ExError> {
    Pattern::parse(src, case)
}

impl Pattern {
    /// Parses `src` according to the R1 literal pattern subset.
    ///
    /// # Errors
    /// Returns [`ExError::Syntax`] if `src` ends with an unescaped trailing backslash.
    pub fn parse(src: &str, case: CaseMode) -> Result<Self, ExError> {
        let mut literal = String::new();
        let mut flags = 0_u8;
        let mut chars = src.char_indices().peekable();
        while let Some((idx, ch)) = chars.next() {
            match ch {
                '^' if idx == 0 => flags |= ANCHOR_START,
                '$' if chars.peek().is_none() => flags |= ANCHOR_END,
                '\\' => {
                    let (_, esc) = chars
                        .next()
                        .ok_or_else(|| ExError::Syntax("trailing backslash".to_owned()))?;
                    literal.push(esc);
                }
                '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '^' | '$' => {
                    flags |= LITERAL_SPECIALS;
                    literal.push(ch);
                }
                other => literal.push(other),
            }
        }
        let ignore_case = match case {
            CaseMode::Sensitive => false,
            CaseMode::Insensitive => true,
            CaseMode::Smart => !literal.chars().any(char::is_uppercase),
        };
        if ignore_case {
            flags |= IGNORE_CASE;
        }
        Ok(Self { literal, flags })
    }

    /// Returns `true` when unescaped regex metacharacters were treated literally.
    #[must_use]
    pub const fn has_literal_specials(&self) -> bool {
        self.flags & LITERAL_SPECIALS != 0
    }

    /// Returns `true` if the pattern matches anywhere in `line`.
    #[must_use]
    pub fn is_match(&self, line: &str) -> bool {
        self.find_from(line, 0).is_some()
    }

    /// Returns the first non-overlapping match byte range starting at or after `from_byte`.
    #[must_use]
    pub fn find_from(&self, line: &str, from_byte: usize) -> Option<Range<usize>> {
        let from = from_byte.min(line.len());
        let (a_start, a_end) = (self.flags & ANCHOR_START != 0, self.flags & ANCHOR_END != 0);
        let icase = self.flags & IGNORE_CASE != 0;
        if self.literal.is_empty() {
            return match (a_start, a_end) {
                (true, true) => (from == 0 && line.is_empty()).then_some(0..0),
                (true, false) => (from == 0).then_some(0..0),
                (false, true) => Some(line.len()..line.len()),
                (false, false) => None,
            };
        }
        if a_start {
            if from != 0 {
                return None;
            }
            let end = match_at(line, 0, &self.literal, icase)?;
            return (!a_end || end == line.len()).then_some(0..end);
        }
        let mut iter = line[from..].char_indices();
        loop {
            let offset = iter.next().map_or(line.len() - from, |(b, _)| b);
            let start = from + offset;
            if start > line.len() {
                return None;
            }
            if let Some(end) = match_at(line, start, &self.literal, icase)
                && (!a_end || end == line.len())
            {
                return Some(start..end);
            }
            if start == line.len() {
                return None;
            }
        }
    }

    /// Iterates non-overlapping match byte ranges across `line` from left to right.
    pub fn find_iter<'a>(&'a self, line: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        MatchIter {
            pattern: self,
            line,
            pos: 0,
            done: false,
        }
    }
}

struct MatchIter<'a> {
    pattern: &'a Pattern,
    line: &'a str,
    pos: usize,
    done: bool,
}

impl Iterator for MatchIter<'_> {
    type Item = Range<usize>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let m = self.pattern.find_from(self.line, self.pos)?;
        if self.pattern.flags & (ANCHOR_START | ANCHOR_END) != 0 || m.end == self.line.len() {
            self.done = true;
        } else if m.start == m.end {
            let step = self.line[m.end..].chars().next().map_or(1, char::len_utf8);
            self.pos = m.end + step;
        } else {
            self.pos = m.end;
        }
        Some(m)
    }
}

fn match_at(line: &str, start: usize, literal: &str, ignore_case: bool) -> Option<usize> {
    let mut hay = line[start..].char_indices();
    let mut consumed = 0;
    for pc in literal.chars() {
        let (byte_off, hc) = hay.next()?;
        let eq = if ignore_case {
            hc.to_lowercase().eq(pc.to_lowercase())
        } else {
            hc == pc
        };
        if !eq {
            return None;
        }
        consumed = byte_off + hc.len_utf8();
    }
    Some(start + consumed)
}
