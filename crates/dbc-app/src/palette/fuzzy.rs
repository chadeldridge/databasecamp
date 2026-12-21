//! Synchronous fuzzy matching shared by the command palette and browsers.

use nucleo::pattern::{CaseMatching, Normalization, Pattern};
use nucleo::{Config, Matcher, Utf32Str};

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
