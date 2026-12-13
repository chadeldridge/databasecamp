//! Pure literal search over a read-only [`Buffer`].

use std::ops::Range;

use crate::editor::Buffer;

/// Direction of a Vim literal search.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SearchDir {
    /// Forward search (`/` or `*`).
    Forward,
    /// Backward search (`?` or `#`).
    Backward,
}

impl SearchDir {
    /// Returns the opposite search direction (used by `N`).
    #[must_use]
    pub const fn reverse(self) -> Self {
        match self {
            Self::Forward => Self::Backward,
            Self::Backward => Self::Forward,
        }
    }
}

/// Active or most recently executed literal search query.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SearchState {
    /// Literal pattern to search for (never treated as a regular expression).
    pub pattern: String,
    /// Direction in which the search was initiated.
    pub dir: SearchDir,
    /// When `true`, matches must sit on word boundaries (`*` and `#`).
    pub whole_word: bool,
    /// When `true`, matching folds Unicode character case.
    pub ignore_case: bool,
}

/// Searches `buf` starting after (for [`SearchDir::Forward`]) or before (for
/// [`SearchDir::Backward`]) character index `from`, wrapping around the buffer ends.
///
/// Returns `Some((char_index, wrapped))` for the first match, or `None` when the pattern is
/// empty or not present in `buf`.
#[must_use]
pub fn find(buf: &Buffer, from: usize, s: &SearchState) -> Option<(usize, bool)> {
    let pat: Vec<char> = s.pattern.chars().collect();
    if pat.is_empty() || buf.len_chars() < pat.len() {
        return None;
    }
    let chars: Vec<char> = buf.text().chars().collect();
    let (len, max_start) = (chars.len(), chars.len() - pat.len());
    let from = from.min(len);
    let hits = |i: &usize| match_at(buf, &chars, 0, *i, &pat, s);
    match s.dir {
        SearchDir::Forward => (from.saturating_add(1)..=max_start)
            .find(hits)
            .map(|p| (p, false))
            .or_else(|| (0..=from.min(max_start)).find(hits).map(|p| (p, true))),
        SearchDir::Backward => (0..from.min(max_start + 1))
            .rev()
            .find(hits)
            .map(|p| (p, false))
            .or_else(|| (from..=max_start).rev().find(hits).map(|p| (p, true))),
    }
}

/// Returns non-overlapping character index ranges for all matches of `s` within logical lines
/// `lines`.
#[must_use]
pub fn matches_in(buf: &Buffer, s: &SearchState, lines: Range<usize>) -> Vec<Range<usize>> {
    let pat: Vec<char> = s.pattern.chars().collect();
    let total = buf.len_lines();
    let (sl, el) = (lines.start.min(total), lines.end.min(total));
    if pat.is_empty() || sl >= el || buf.is_empty() {
        return Vec::new();
    }
    let start = buf.line_to_char(sl);
    let end = if el >= total {
        buf.len_chars()
    } else {
        buf.line_to_char(el)
    };
    let chars: Vec<char> = buf.slice(start..end).chars().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i + pat.len() <= chars.len() {
        if match_at(buf, &chars, start, i, &pat, s) {
            out.push(start + i..start + i + pat.len());
            i += pat.len();
        } else {
            i += 1;
        }
    }
    out
}

pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub(crate) fn word_at_or_after(buf: &Buffer, pos: usize) -> Option<(String, usize)> {
    let pos = pos.min(buf.len_chars());
    let line = buf.char_to_line(pos);
    let ls = buf.line_to_char(line);
    let le = ls + buf.line_len(line);
    let is_w = |i| buf.char_at(i).is_some_and(is_word_char);
    if pos >= le {
        return None;
    }
    let start = if is_w(pos) {
        (ls..=pos).rev().take_while(|&i| is_w(i)).last()?
    } else {
        (pos + 1..le).find(|&i| is_w(i))?
    };
    let end = (start..le).find(|&i| !is_w(i)).unwrap_or(le);
    Some((buf.slice(start..end), start))
}

pub(crate) const fn wrap_status(dir: SearchDir) -> &'static str {
    match dir {
        SearchDir::Forward => "search hit BOTTOM, continuing at TOP",
        SearchDir::Backward => "search hit TOP, continuing at BOTTOM",
    }
}

fn match_at(
    buf: &Buffer,
    chars: &[char],
    base: usize,
    rel: usize,
    pat: &[char],
    s: &SearchState,
) -> bool {
    let eq = |(&a, &b): (&char, &char)| {
        a == b || (s.ignore_case && a.to_lowercase().eq(b.to_lowercase()))
    };
    if rel + pat.len() > chars.len() || !chars[rel..rel + pat.len()].iter().zip(pat).all(eq) {
        return false;
    }
    !s.whole_word || {
        let abs = base + rel;
        (abs == 0 || !buf.char_at(abs - 1).is_some_and(is_word_char))
            && !buf.char_at(abs + pat.len()).is_some_and(is_word_char)
    }
}

#[cfg(test)]
mod tests {
    use super::{SearchDir, SearchState, find, matches_in};
    use crate::editor::Buffer;

    fn q(pat: &str, dir: SearchDir, whole_word: bool, ignore_case: bool) -> SearchState {
        SearchState {
            pattern: pat.to_owned(),
            dir,
            whole_word,
            ignore_case,
        }
    }

    #[test]
    fn find_and_matches_in_cover_wrap_whole_word_and_unicode() {
        use SearchDir::{Backward as B, Forward as F};
        let buf = Buffer::from_text("foo bar foo");
        let (fwd, back) = (q("foo", F, false, false), q("foo", B, false, false));
        assert_eq!(find(&buf, 0, &fwd), Some((8, false)));
        assert_eq!(find(&buf, 8, &fwd), Some((0, true)));
        assert_eq!(find(&buf, 8, &back), Some((0, false)));
        assert_eq!(find(&buf, 0, &back), Some((8, true)));
        assert_eq!(find(&buf, 0, &q("zzz", F, false, false)), None);
        assert_eq!(find(&buf, 0, &q("", F, false, false)), None);

        let uni = Buffer::from_text("Café foobar café_1 CAFÉ");
        assert_eq!(find(&uni, 0, &q("café", F, true, true)), Some((19, false)));
        assert_eq!(find(&uni, 0, &q("café", F, true, false)), None);

        let ml = Buffer::from_text("foo foobar foo\nbar foo\naaaa\nCafé CAFÉ");
        let ww = q("foo", F, true, false);
        assert_eq!(matches_in(&ml, &ww, 0..1), vec![0..3, 11..14]);
        assert_eq!(matches_in(&ml, &ww, 1..2), vec![19..22]);
        assert_eq!(matches_in(&ml, &ww, 0..10), vec![0..3, 11..14, 19..22]);
        assert_eq!(matches_in(&ml, &ww, 9..12), Vec::new());
        assert_eq!(
            matches_in(&ml, &q("aa", F, false, false), 2..3),
            vec![23..25, 25..27]
        );
        assert_eq!(
            matches_in(&ml, &q("café", F, false, true), 3..4),
            vec![28..32, 33..37]
        );
    }
}
