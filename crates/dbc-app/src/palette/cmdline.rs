//! Parsing and dispatch for `:` palette command lines.

use crate::command::{self, Args, CommandError};
use crate::message::Message;
pub use crate::palette::ex::ExCommand;
use crate::palette::ex::{self, ExCtx, ExError, RangeSpec};

/// Parsed `:` command line without the leading `:`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ParsedLine {
    /// Parsed leading range specification (for example `1,3`, `%`, or `'<,'>`).
    pub range: Option<RangeSpec>,
    /// Command name or alias.
    pub name: String,
    /// `true` when `!` immediately followed the command name.
    pub bang: bool,
    /// Tokenised command arguments.
    pub args: Vec<String>,
    /// Raw trailing text after the range (used by delimiter-based ex commands).
    pub raw_rest: String,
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
    let (range, after_range) =
        ex::parse_range(trimmed).map_err(|err| CmdlineError::Invalid(err.to_string()))?;
    let rest = after_range.trim_start();
    if rest.is_empty() {
        return Ok(ParsedLine {
            range,
            name: String::new(),
            bang: false,
            args: Vec::new(),
            raw_rest: String::new(),
        });
    }
    let (name, bang, after_name) = parse_name(rest)?;
    let is_delim_ex = rest
        .strip_prefix("substitute")
        .or_else(|| rest.strip_prefix('s'))
        .or_else(|| rest.strip_prefix("vglobal"))
        .or_else(|| rest.strip_prefix("global"))
        .or_else(|| rest.strip_prefix('g'))
        .or_else(|| rest.strip_prefix('v'))
        .is_some_and(|after| {
            after
                .chars()
                .next()
                .is_some_and(|c| !c.is_ascii_alphanumeric() && !c.is_ascii_whitespace())
        })
        || rest.starts_with("normal ")
        || rest.starts_with("norm ");
    let args = if is_delim_ex {
        Vec::new()
    } else {
        parse_args(after_name)?
    };
    Ok(ParsedLine {
        range,
        name,
        bang,
        args,
        raw_rest: rest.to_owned(),
    })
}

/// Resolves a parsed command line into an application message or ex command.
///
/// Uses a minimal single-line [`ExCtx`] when falling through to ex commands; callers with an
/// active buffer should prefer [`dispatch_with_ctx`].
///
/// # Errors
///
/// Returns [`CommandError::Unknown`] if the command is not registered,
/// [`CommandError::Unavailable`] if a range was supplied to an app command or ex resolution
/// fails, or argument validation errors from [`command::to_message`].
pub fn dispatch(line: &ParsedLine) -> Result<Dispatch, CommandError> {
    let ctx = ExCtx {
        cursor_line: 0,
        len_lines: 1,
        visual: None,
    };
    dispatch_with_ctx(line, &ctx).map(|(d, _)| d)
}

/// Resolves a parsed command line against `ctx`, returning `(dispatch, range_swapped)`.
///
/// # Errors
///
/// Returns [`CommandError::Unknown`] if the command is neither a registered app command nor a
/// known ex command, [`CommandError::Unavailable`] if a range was supplied to an app command or
/// ex resolution failed, or argument validation errors from [`command::to_message`].
pub fn dispatch_with_ctx(line: &ParsedLine, ctx: &ExCtx) -> Result<(Dispatch, bool), CommandError> {
    dispatch_with_opts(line, ctx, true, None)
}

/// Resolves a parsed command line against `ctx` and search options for `:s`.
///
/// # Errors
///
/// Returns [`CommandError`] if the command is unknown, takes no range, or fails validation.
pub fn dispatch_with_opts(
    line: &ParsedLine,
    ctx: &ExCtx,
    smartcase: bool,
    last_search: Option<&str>,
) -> Result<(Dispatch, bool), CommandError> {
    if let Some(spec) = command::lookup(&line.name) {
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
        return command::to_message(spec.id, &args).map(|msg| (Dispatch::App(msg), false));
    }
    match ex::parse_command_with_opts(
        line.range.as_ref(),
        &line.raw_rest,
        ctx,
        smartcase,
        last_search,
    ) {
        Ok((cmd, swapped)) => Ok((Dispatch::Ex(cmd), swapped)),
        Err(ExError::Syntax(msg)) if msg.starts_with("unknown command `") => {
            Err(CommandError::Unknown(line.name.clone()))
        }
        Err(err) => Err(CommandError::Unavailable(err.to_string())),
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
