//! Dialect-aware splitting of SQL scripts into statement byte spans.

use sqlparser::dialect::{
    BigQueryDialect, Dialect, GenericDialect, MySqlDialect, PostgreSqlDialect,
};
use sqlparser::tokenizer::{Location, Token, Tokenizer};

/// Byte range `[start..end)` of a single non-empty SQL statement in a script.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StatementSpan {
    /// Inclusive start byte offset in the source script.
    pub start: usize,
    /// Exclusive end byte offset in the source script.
    pub end: usize,
}

/// Splits `script` into trimmed statement byte spans at top-level semicolons.
///
/// Uses the [`sqlparser`] tokenizer matching `dialect_id` (`"postgres"`,
/// `"mysql"`, `"bigquery"`, or [`GenericDialect`] for any other or absent ID)
/// so semicolons inside string literals, dollar-quoted strings, quoted
/// identifiers, comments, and parentheses do not split a statement.
///
/// Leading and trailing whitespace and comments are excluded from each span,
/// and empty or comment-only segments yield no span. If tokenization fails (or
/// reports locations that do not tile `script`, such as MySQL executable
/// `/*! ... */` comments) and `script` is not whitespace-only, a single span
/// covering `0..script.len()` is returned.
#[must_use]
pub fn split_spans(dialect_id: Option<&str>, script: &str) -> Vec<StatementSpan> {
    if script.trim().is_empty() {
        return Vec::new();
    }

    let dialect: &dyn Dialect = match dialect_id {
        Some("postgres") => &PostgreSqlDialect {},
        Some("mysql") => &MySqlDialect {},
        Some("bigquery") => &BigQueryDialect {},
        _ => &GenericDialect {},
    };

    let Some(tokens) = Source::new(script).tokens(dialect) else {
        return vec![StatementSpan {
            start: 0,
            end: script.len(),
        }];
    };

    let mut spans = Vec::new();
    let mut depth = 0usize;
    let mut current_start: Option<usize> = None;
    let mut current_end = 0usize;

    for tok in tokens {
        match tok.token {
            Token::Whitespace(_) | Token::EOF => {}
            Token::SemiColon if depth == 0 => {
                if let Some(start) = current_start.take() {
                    push_trimmed(script, &mut spans, start, current_end);
                }
            }
            token => {
                match token {
                    Token::LParen => depth += 1,
                    Token::RParen => depth = depth.saturating_sub(1),
                    _ => {}
                }
                if current_start.is_none() {
                    current_start = Some(tok.start);
                }
                current_end = tok.end;
            }
        }
    }

    if let Some(start) = current_start {
        push_trimmed(script, &mut spans, start, current_end);
    }

    spans
}

fn push_trimmed(script: &str, spans: &mut Vec<StatementSpan>, start: usize, end: usize) {
    let slice = &script[start..end];
    let trimmed_start = slice.len() - slice.trim_start().len();
    let trimmed_end = slice.trim_end().len();
    if trimmed_start < trimmed_end {
        spans.push(StatementSpan {
            start: start + trimmed_start,
            end: start + trimmed_end,
        });
    }
}

/// A token paired with its exact source byte range.
struct Spanned {
    start: usize,
    end: usize,
    token: Token,
}

/// Indexes `text` by line and `char` to convert 1-based [`Location`]s into byte offsets.
struct Source<'s> {
    text: &'s str,
    /// Byte offset of each `char`, followed by `text.len()`.
    char_bytes: Vec<usize>,
    /// Index into `char_bytes` of the first `char` on each `\n`-delimited line.
    line_chars: Vec<usize>,
}

impl<'s> Source<'s> {
    fn new(text: &'s str) -> Self {
        let mut char_bytes = Vec::with_capacity(text.len() + 1);
        let mut line_chars = vec![0];
        for (i, (byte, c)) in text.char_indices().enumerate() {
            char_bytes.push(byte);
            if c == '\n' {
                line_chars.push(i + 1);
            }
        }
        char_bytes.push(text.len());
        Self {
            text,
            char_bytes,
            line_chars,
        }
    }

    fn offset(&self, loc: Location) -> Option<usize> {
        let line = usize::try_from(loc.line).ok()?.checked_sub(1)?;
        let col = usize::try_from(loc.column).ok()?.checked_sub(1)?;
        let first = *self.line_chars.get(line)?;
        let last = self
            .line_chars
            .get(line + 1)
            .map_or(self.char_bytes.len() - 1, |next| next - 1);
        let idx = first.checked_add(col).filter(|&i| i <= last)?;
        self.char_bytes.get(idx).copied()
    }

    fn tokens(&self, dialect: &dyn Dialect) -> Option<Vec<Spanned>> {
        let raw = Tokenizer::new(dialect, self.text)
            .tokenize_with_location()
            .ok()?;
        let mut tokens = Vec::with_capacity(raw.len());
        for t in raw {
            let start = self.offset(t.span.start)?;
            let end = self.offset(t.span.end)?;
            tokens.push(Spanned {
                start,
                end,
                token: t.token,
            });
        }
        tokens.sort_by_key(|t| (t.start, t.end));
        let end = tokens
            .iter()
            .try_fold(0usize, |pos, t| (t.start == pos).then_some(t.end))?;
        (end == self.text.len()).then_some(tokens)
    }
}
