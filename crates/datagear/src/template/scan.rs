//! Finds `{{name}}` variables with a dialect's tokenizer.

use sqlparser::dialect::Dialect;
use sqlparser::tokenizer::{Location, Token, Tokenizer, Whitespace, Word};

use super::{Parameterized, PlaceholderStyle, TemplateError};

/// Replaces each `{{name}}` in `script` with a placeholder in `style`.
///
/// `dialect` decides what counts as a string literal, quoted identifier or
/// comment. A script without `{{` is returned unchanged without being
/// tokenized, so this path does not check that the script lexes. See the
/// [module docs](super) for the accepted syntax.
///
/// # Errors
///
/// - [`TemplateError::InString`] if a variable sits inside quotes or `COPY`
///   data.
/// - [`TemplateError::BadName`] if a `{{` outside quotes and comments does
///   not start a well-formed `{{name}}`.
/// - [`TemplateError::Tokenize`] if the script holds `{{` and the dialect's
///   tokenizer rejects it, or cannot report positions that match the source.
/// - [`TemplateError::NativePlaceholder`] if the script also holds the
///   driver's own placeholders (`$1`, `?`, `@name`).
/// - [`TemplateError::Adjacent`] if a placeholder would merge with the text
///   beside it, so the result would lex differently from the script.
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
    if let Some(t) = tokens.iter().find(|t| is_native(&t.token, style)) {
        let line = src.line_of(t.start);
        return Err(TemplateError::NativePlaceholder { line });
    }
    let (mut marks, mut params) = (Vec::new(), Vec::new());
    let mut sql = String::with_capacity(script.len());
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
                sql.push_str(&script[copied..at]);
                let (start, name) = (sql.len(), name.to_owned());
                sql.push_str(&placeholder_for(style, &mut params, &name));
                let end_out = sql.len();
                marks.push(Mark {
                    token: k,
                    start,
                    end: end_out,
                    name,
                    line,
                });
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
    sql.push_str(&script[copied..]);
    check_lexing(dialect, &tokens, &marks, &sql)?;
    Ok(Parameterized { sql, params })
}

/// Whether `token` is a placeholder the driver itself would bind.
fn is_native(token: &Token, style: PlaceholderStyle) -> bool {
    match token {
        Token::Placeholder(_) => true,
        Token::Word(w) => {
            style == PlaceholderStyle::Named
                && w.quote_style.is_none()
                && w.value.starts_with('@')
                && !w.value.starts_with("@@")
        }
        _ => false,
    }
}

/// A replaced variable: its first input token, its placeholder's byte range
/// in the output, its name and line.
struct Mark {
    token: usize,
    start: usize,
    end: usize,
    name: String,
    line: usize,
}

/// Re-tokenizes `sql` and checks it matches `input`, with each variable's
/// five tokens replaced by one token spanning exactly its placeholder.
fn check_lexing(
    dialect: &dyn Dialect,
    input: &[Spanned],
    marks: &[Mark],
    sql: &str,
) -> Result<(), TemplateError> {
    let Some(mut last) = marks.first() else {
        return Ok(());
    };
    let fail = |m: &Mark| TemplateError::Adjacent {
        name: m.name.clone(),
        line: m.line,
    };
    let output = Source::new(sql).tokens(dialect).map_err(|_| fail(last))?;
    let mut out = output.iter();
    let mut marks = marks.iter().peekable();
    let mut i = 0;
    while let Some(t) = input.get(i) {
        let o = out.next();
        if let Some(m) = marks.next_if(|m| m.token == i) {
            last = m;
            if o.is_none_or(|o| (o.start, o.end) != (m.start, m.end)) {
                return Err(fail(m));
            }
            i += 5;
        } else {
            if o.is_none_or(|o| o.token != t.token) {
                return Err(fail(last));
            }
            i += 1;
        }
    }
    out.next().map_or(Ok(()), |_| Err(fail(last)))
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
        let line = |loc: Location| usize::try_from(loc.line).map_or(1, |l| l.max(1));
        let raw = Tokenizer::new(dialect, self.text)
            .tokenize_with_location()
            .map_err(|e| TemplateError::Tokenize {
                line: line(e.location),
            })?;
        let mut tokens = Vec::with_capacity(raw.len());
        for t in raw {
            let (Some(start), Some(end)) = (self.offset(t.span.start), self.offset(t.span.end))
            else {
                return Err(TemplateError::Tokenize {
                    line: line(t.span.start),
                });
            };
            tokens.push(Spanned {
                start,
                end,
                token: t.token,
            });
        }
        tokens.sort_by_key(|t| (t.start, t.end));
        let tiled = tokens
            .iter()
            .try_fold(0, |pos, t| (t.start == pos).then_some(t.end).ok_or(pos));
        match tiled {
            Ok(end) if end == self.text.len() => Ok(tokens),
            Ok(pos) | Err(pos) => Err(TemplateError::Tokenize {
                line: self.line_of(pos),
            }),
        }
    }
}

/// The placeholder for variable `name` in `style`, recording it in `params`.
fn placeholder_for(style: PlaceholderStyle, params: &mut Vec<String>, name: &str) -> String {
    let seen = params.iter().position(|p| p == name);
    if style == PlaceholderStyle::Positional || seen.is_none() {
        params.push(name.to_owned());
    }
    match style {
        PlaceholderStyle::Numbered => format!("${}", seen.map_or(params.len(), |i| i + 1)),
        PlaceholderStyle::Positional => "?".to_owned(),
        PlaceholderStyle::Named => format!("@{name}"),
    }
}
