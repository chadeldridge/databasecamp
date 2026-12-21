//! Parsing and dispatch for `:` palette command lines.

use crate::command::{self, Args, CommandError};
use crate::message::Message;

/// Parsed `:` command line without the leading `:`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ParsedLine {
    /// Raw leading range text (for example `1,3`, `%`, or `'<,'>`).
    pub range: Option<String>,
    /// Command name or alias.
    pub name: String,
    /// `true` when `!` immediately followed the command name.
    pub bang: bool,
    /// Tokenised command arguments.
    pub args: Vec<String>,
}

/// Error returned when parsing a command line fails.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum CmdlineError {
    /// Input contained only whitespace.
    #[error("empty command")]
    Empty,
    /// A single- or double-quoted argument was not closed.
    #[error("unterminated quote")]
    UnterminatedQuote,
    /// A double-quoted argument ended with a lone backslash.
    #[error("trailing backslash")]
    TrailingBackslash,
    /// Other syntax error in the command line.
    #[error("{0}")]
    Invalid(String),
}

/// Placeholder for ex line commands (populated in Tasks 8–10).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ExCommand {}

/// Dispatch target produced by [`dispatch`].
#[derive(Clone, Debug)]
pub enum Dispatch {
    /// Registered application command converted into a TEA [`Message`].
    App(Message),
    /// Ex editor command executed against the active buffer.
    Ex(ExCommand),
}

/// Parses a palette command line (without the leading `:`).
///
/// # Errors
///
/// Returns [`CmdlineError`] if the line is empty or has malformed quoting/syntax.
pub fn parse_line(input: &str) -> Result<ParsedLine, CmdlineError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(CmdlineError::Empty);
    }
    let (range, after_range) = split_range(trimmed);
    let rest = after_range.trim_start();
    if rest.is_empty() {
        return Ok(ParsedLine {
            range,
            name: String::new(),
            bang: false,
            args: Vec::new(),
        });
    }
    let (name, bang, after_name) = parse_name(rest)?;
    let args = parse_args(after_name)?;
    Ok(ParsedLine {
        range,
        name,
        bang,
        args,
    })
}

/// Resolves a parsed command line into an application message or ex command.
///
/// # Errors
///
/// Returns [`CommandError::Unknown`] if the command is not registered,
/// [`CommandError::Unavailable`] if a range was supplied to an app command,
/// or argument validation errors from [`command::to_message`].
pub fn dispatch(line: &ParsedLine) -> Result<Dispatch, CommandError> {
    let Some(spec) = command::lookup(&line.name) else {
        return Err(CommandError::Unknown(line.name.clone()));
    };
    if line.range.is_some() {
        return Err(CommandError::Unavailable(format!(
            "`{}` takes no range",
            spec.name
        )));
    }
    let args = Args {
        bang: line.bang,
        values: line.args.clone(),
    };
    command::to_message(spec.id, &args).map(Dispatch::App)
}

fn split_range(src: &str) -> (Option<String>, &str) {
    let mut end = 0;
    let mut chars = src.char_indices().peekable();
    while let Some(&(idx, ch)) = chars.peek() {
        match ch {
            '%' | '.' | '$' | ',' | ';' | '+' | '-' | '0'..='9' => {
                let _ = chars.next();
                end = idx + ch.len_utf8();
            }
            '\'' => {
                let _ = chars.next();
                if let Some(&(m_idx, mark)) = chars.peek() {
                    let _ = chars.next();
                    end = m_idx + mark.len_utf8();
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    if end == 0 {
        (None, src)
    } else {
        (Some(src[..end].to_owned()), &src[end..])
    }
}

fn parse_name(src: &str) -> Result<(String, bool, &str), CmdlineError> {
    let mut end = src.len();
    let mut bang = false;
    for (idx, ch) in src.char_indices() {
        if ch.is_ascii_whitespace() {
            end = idx;
            break;
        }
        if ch == '!' {
            end = idx;
            bang = true;
            break;
        }
    }
    let name = src[..end].to_owned();
    let after = if bang { &src[end + 1..] } else { &src[end..] };
    if bang && !after.is_empty() && !after.starts_with(|c: char| c.is_ascii_whitespace()) {
        return Err(CmdlineError::Invalid(
            "unexpected text after `!`".to_owned(),
        ));
    }
    Ok((name, bang, after))
}

fn parse_args(src: &str) -> Result<Vec<String>, CmdlineError> {
    let mut args = Vec::new();
    let mut chars = src.chars().peekable();
    loop {
        while chars.peek().is_some_and(char::is_ascii_whitespace) {
            let _ = chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut tok = String::new();
        while let Some(&ch) = chars.peek() {
            if ch.is_ascii_whitespace() {
                break;
            }
            let _ = chars.next();
            match ch {
                '"' => read_double_quoted(&mut chars, &mut tok)?,
                '\'' => read_single_quoted(&mut chars, &mut tok)?,
                other => tok.push(other),
            }
        }
        args.push(tok);
    }
    Ok(args)
}

fn read_double_quoted(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    out: &mut String,
) -> Result<(), CmdlineError> {
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Ok(()),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(esc) => out.push(esc),
                None => return Err(CmdlineError::TrailingBackslash),
            },
            other => out.push(other),
        }
    }
    Err(CmdlineError::UnterminatedQuote)
}

fn read_single_quoted(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    out: &mut String,
) -> Result<(), CmdlineError> {
    for ch in chars.by_ref() {
        if ch == '\'' {
            return Ok(());
        }
        out.push(ch);
    }
    Err(CmdlineError::UnterminatedQuote)
}
