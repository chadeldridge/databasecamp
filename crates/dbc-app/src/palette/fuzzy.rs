//! Synchronous fuzzy matching shared by the command palette and browsers.

use nucleo::pattern::{CaseMatching, Normalization, Pattern};
use nucleo::{Config, Matcher, Utf32Str};

use crate::input::{Key, KeyCode};

/// Outcome of handling a navigation or query-edit key on a [`FuzzyList`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FuzzyKey {
    /// Pressed Escape (caller closes the overlay).
    Close,
    /// Pressed Enter (caller activates the selected match).
    Submit,
    /// Selection moved without changing the query.
    Moved,
    /// Query text changed; caller should re-rank with [`FuzzyList::refresh`].
    QueryChanged,
    /// Key was not handled by the fuzzy list.
    Ignored,
}

/// Shared query, selection, and ranked match indices for fuzzy browser overlays.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct FuzzyList {
    pub query: String,
    pub selected: usize,
    pub matches: Vec<usize>,
}

impl FuzzyList {
    /// Recomputes `matches` by ranking `haystacks` against `query` and resets `selected` to `0`.
    pub fn refresh(&mut self, haystacks: &[String]) {
        let refs: Vec<&str> = haystacks.iter().map(String::as_str).collect();
        self.matches = rank(&self.query, &refs)
            .into_iter()
            .map(|(i, _)| i)
            .collect();
        self.selected = 0;
    }

    /// Moves selection up by one row, clamping at `0`.
    pub const fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Moves selection down by one row, clamping at the last match.
    pub fn move_down(&mut self) {
        if !self.matches.is_empty() {
            self.selected = (self.selected + 1).min(self.matches.len() - 1);
        }
    }

    /// Returns the backing item index for the currently selected match, if any.
    #[must_use]
    pub fn selected_index(&self) -> Option<usize> {
        self.matches.get(self.selected).copied()
    }

    /// Applies shared fuzzy-list navigation and query-editing keys.
    ///
    /// When `ignore_leading_slash` is `true`, typing `/` into an empty query is ignored.
    pub fn handle_key(&mut self, key: Key, ignore_leading_slash: bool) -> FuzzyKey {
        let printable = !key.mods.ctrl && !key.mods.alt && !key.mods.super_;
        if key.code == KeyCode::Esc {
            FuzzyKey::Close
        } else if key.code == KeyCode::Up || key == Key::ctrl('p') {
            self.move_up();
            FuzzyKey::Moved
        } else if key.code == KeyCode::Down || key == Key::ctrl('n') {
            self.move_down();
            FuzzyKey::Moved
        } else if key.code == KeyCode::Enter {
            FuzzyKey::Submit
        } else if key.code == KeyCode::Backspace {
            if self.query.pop().is_some() {
                FuzzyKey::QueryChanged
            } else {
                FuzzyKey::Ignored
            }
        } else if let KeyCode::Char(ch) = key.code
            && printable
            && !ch.is_control()
            && !(ignore_leading_slash && ch == '/' && self.query.is_empty())
        {
            self.query.push(ch);
            FuzzyKey::QueryChanged
        } else {
            FuzzyKey::Ignored
        }
    }
}

/// Ranks `items` against `query` using synchronous fuzzy matching.
///
/// Returns `(item_index, score)` pairs ordered best first. An empty query
/// returns every index in its original order with score `0`; a query with
/// no matches returns an empty vector.
#[must_use]
pub fn rank(query: &str, items: &[&str]) -> Vec<(usize, u32)> {
    if query.is_empty() {
        return (0..items.len()).map(|i| (i, 0)).collect();
    }
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
    let mut matcher = Matcher::new(Config::DEFAULT);
    let mut buf = Vec::new();
    let mut scored: Vec<(usize, u32)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let haystack = Utf32Str::new(item, &mut buf);
            pattern.score(haystack, &mut matcher).map(|s| (i, s))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored
}

/// Scores `haystack` against a compiled `pattern` and returns sorted unique match indices.
pub(crate) fn score_with_indices(
    pattern: &Pattern,
    matcher: &mut Matcher,
    buf: &mut Vec<char>,
    haystack: &str,
) -> Option<(u32, Vec<u32>)> {
    let mut indices = Vec::new();
    let score = pattern.indices(Utf32Str::new(haystack, buf), matcher, &mut indices)?;
    indices.sort_unstable();
    indices.dedup();
    Some((score, indices))
}
