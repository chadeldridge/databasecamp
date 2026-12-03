//! Finds `{{name}}` variables with a dialect's tokenizer.

use sqlparser::dialect::Dialect;
use sqlparser::tokenizer::{Location, Token, Tokenizer, Whitespace, Word};

use super::{Parameterized, PlaceholderStyle, TemplateError};

/// Replaces each `{{name}}` in `script` with a placeholder in `style`.
///
/// `dialect` decides what counts as a string literal, quoted identifier or
/// comment. A script without `{{` is returned unchanged without being
/// tokenized. See the [module docs](super) for the accepted syntax.
///
/// # Errors
///
/// - [`TemplateError::InString`] if a variable sits inside quotes or `COPY`
///   data.
/// - [`TemplateError::BadName`] if a `{{` outside quotes and comments does
///   not start a well-formed `{{name}}`.
/// - [`TemplateError::Tokenize`] if the script holds `{{` and the dialect's
///   tokenizer rejects it, or cannot report positions that match the source.
pub fn parameterize(
    dialect: &dyn Dialect,
    style: PlaceholderStyle,
    script: &str,
) -> Result<Parameterized, TemplateError> {
    if !script.contains("{{") {
        return Ok(Parameterized {
            sql: script.to_owned(),
            params: Vec::new(),
        });
    }
    let src = Source::new(script);
    let tokens = src.tokens(dialect)?;
    let mut out = Output::new(style, script.len());
    let mut copied = 0;
    let mut from = 0;
    while let Some(rel) = script[from..].find("{{") {
        let at = from + rel;
        let line = src.line_of(at);
        let k = tokens.partition_point(|t| t.end <= at);
        let tok = tokens.get(k).ok_or(TemplateError::Tokenize { line })?;
        match &tok.token {
            Token::Whitespace(
                Whitespace::SingleLineComment { .. } | Whitespace::MultiLineComment(_),
            ) => {
                from = tok.end;
            }
            Token::LBrace if tok.start == at => {
                let (name, end) =
                    placeholder(script, &tokens[k..]).ok_or(TemplateError::BadName { line })?;
                out.sql.push_str(&script[copied..at]);
                out.push(name);
                copied = end;
                from = end;
            }
            Token::LBrace
            | Token::Word(Word {
                quote_style: None, ..
            }) => {
                return Err(TemplateError::BadName { line });
            }
            // String literals of every kind, quoted identifiers and COPY
            // data. Anything unexpected lands here too, so it fails closed.
            _ => {
                return Err(match name_after(&script[at..]) {
                    Some(name) => TemplateError::InString {
                        name: name.to_owned(),
                        line,
                    },
                    None => TemplateError::BadName { line },
                });
            }
        }
    }
    out.sql.push_str(&script[copied..]);
    Ok(Parameterized {
        sql: out.sql,
        params: out.params,
    })
}

/// If `toks` starts with `{` `{` name `}` `}`, the name and the byte offset
/// just past the closing braces.
fn placeholder<'s>(script: &'s str, toks: &[Spanned]) -> Option<(&'s str, usize)> {
    let [open1, open2, word, close1, close2, ..] = toks else {
        return None;
    };
    let shape = matches!(open1.token, Token::LBrace)
        && matches!(open2.token, Token::LBrace)
        && matches!(
            word.token,
            Token::Word(Word {
                quote_style: None,
                ..
            })
        )
        && matches!(close1.token, Token::RBrace)
        && matches!(close2.token, Token::RBrace);
    let name = &script[word.start..word.end];
    (shape && is_name(name)).then_some((name, close2.end))
}

/// The name in `{{name}}` at the start of `s`, if it is well formed.
fn name_after(s: &str) -> Option<&str> {
    let rest = s.strip_prefix("{{")?;
    let name = &rest[..rest.find("}}")?];
    is_name(name).then_some(name)
}

/// Whether `s` matches `[A-Za-z_][A-Za-z0-9_]*`.
fn is_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A token and the byte range of the source it covers.
struct Spanned {
    start: usize,
    end: usize,
    token: Token,
}

/// The script, indexed to map tokenizer locations to byte offsets.
///
/// The tokenizer counts lines by `\n` and columns by `char`, both from 1.
struct Source<'s> {
    text: &'s str,
    /// Byte offset of each `char`, then `text.len()`.
    char_bytes: Vec<usize>,
    /// Index into `char_bytes` of the first `char` of each line.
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

    /// One-based line holding byte `at`.
    fn line_of(&self, at: usize) -> usize {
        self.line_chars
            .partition_point(|&c| self.char_bytes[c] <= at)
            .max(1)
    }

    /// Byte offset of `loc`, if it lies within the source.
    fn offset(&self, loc: Location) -> Option<usize> {
        let line = usize::try_from(loc.line).ok()?.checked_sub(1)?;
        let col = usize::try_from(loc.column).ok()?.checked_sub(1)?;
        let first = *self.line_chars.get(line)?;
        // Last `char` index a location on this line can name: the line's
        // `\n`, or the end of the text on the last line.
        let last = self
            .line_chars
            .get(line + 1)
            .map_or(self.char_bytes.len() - 1, |next| next - 1);
        let idx = first.checked_add(col).filter(|&i| i <= last)?;
        self.char_bytes.get(idx).copied()
    }

    /// Tokenizes the source and checks the tokens tile it exactly, sorted by
    /// position. Fails if the tokenizer rejects the text or reports a
    /// position that does not fit, as it does inside MySQL `/*! */` comments.
    fn tokens(&self, dialect: &dyn Dialect) -> Result<Vec<Spanned>, TemplateError> {
        let raw = Tokenizer::new(dialect, self.text)
            .tokenize_with_location()
            .map_err(|e| TemplateError::Tokenize {
                line: usize::try_from(e.location.line).map_or(1, |l| l.max(1)),
            })?;
        let mut tokens = Vec::with_capacity(raw.len());
        for t in raw {
            let start = self.offset(t.span.start);
            let end = self.offset(t.span.end);
            match (start, end) {
                (Some(start), Some(end)) if start <= end => tokens.push(Spanned {
                    start,
                    end,
                    token: t.token,
                }),
                _ => {
                    let line = usize::try_from(t.span.start.line).map_or(1, |l| l.max(1));
                    return Err(TemplateError::Tokenize { line });
                }
            }
        }
        tokens.sort_by_key(|t| (t.start, t.end));
        let mut pos = 0;
        for t in &tokens {
            if t.start != pos {
                return Err(TemplateError::Tokenize {
                    line: self.line_of(pos.min(t.start)),
                });
            }
            pos = t.end;
        }
        if pos == self.text.len() {
            Ok(tokens)
        } else {
            Err(TemplateError::Tokenize {
                line: self.line_of(pos),
            })
        }
    }
}

/// The parameterised text as it is built.
struct Output {
    style: PlaceholderStyle,
    sql: String,
    params: Vec<String>,
}

impl Output {
    fn new(style: PlaceholderStyle, capacity: usize) -> Self {
        Self {
            style,
            sql: String::with_capacity(capacity),
            params: Vec::new(),
        }
    }

    /// Appends the placeholder for variable `name`.
    fn push(&mut self, name: &str) {
        match self.style {
            PlaceholderStyle::Positional => {
                self.sql.push('?');
                self.params.push(name.to_owned());
            }
            PlaceholderStyle::Numbered => {
                let n = self.number(name);
                self.sql.push('$');
                self.sql.push_str(&n.to_string());
            }
            PlaceholderStyle::Named => {
                self.number(name);
                self.sql.push('@');
                self.sql.push_str(name);
            }
        }
    }

    /// One-based position of `name` in first-use order, adding it if new.
    fn number(&mut self, name: &str) -> usize {
        if let Some(i) = self.params.iter().position(|p| p == name) {
            return i + 1;
        }
        self.params.push(name.to_owned());
        self.params.len()
    }
}
