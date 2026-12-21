//! Ex range parsing, resolution, and line-oriented editor commands.

pub mod global;
pub mod lines;
pub mod normal;
pub mod pattern;
pub mod range;
pub mod substitute;

pub use global::GlobalCmd;
pub use normal::parse_normal_keys;
pub use pattern::{CaseMode, Pattern, parse_pattern};
pub use range::{
    Addr, ExCtx, LineRange, RangeSpec, parse_addr, parse_range, resolve, resolve_dest,
    resolve_with_note,
};
pub use substitute::{SubstituteCmd, SubstituteConfirmState};

use crate::editor::Buffer;
use crate::input::Key;
use crate::vim::VimState;

/// A resolved ex command ready to apply to the active editor buffer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ExCommand {
    Delete {
        range: LineRange,
        register: Option<char>,
    },
    Yank {
        range: LineRange,
        register: Option<char>,
    },
    Move {
        range: LineRange,
        dest: usize,
    },
    Copy {
        range: LineRange,
        dest: usize,
    },
    Goto(usize),
    Sort {
        range: LineRange,
        reverse: bool,
        ignore_case: bool,
        numeric: bool,
        unique: bool,
    },
    NoHighlight,
    Substitute(SubstituteCmd),
    Global(GlobalCmd),
    Normal {
        range: LineRange,
        keys: Vec<Key>,
    },
}

/// Informational outcome returned when an ex command succeeds.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ExOutcome {
    pub message: Option<String>,
}

/// Errors returned when parsing, resolving, or executing an ex command.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ExError {
    /// Range syntax or address value was invalid (for example `:0d`).
    #[error("invalid range")]
    InvalidRange,
    /// `'<` or `'>` was referenced without a prior visual selection.
    #[error("no visual selection")]
    NoVisual,
    /// Resolved 1-based line number exceeded buffer line count.
    #[error("line {0} is past the end ({1} lines)")]
    PastEnd(usize, usize),
    /// Other ex command syntax error.
    #[error("{0}")]
    Syntax(String),
    /// Command or feature requires modal Vim mode.
    #[error("{0} needs vim mode")]
    NeedsVim(&'static str),
}

/// Parses an ex command verb and arguments given an optional range and `ctx`.
///
/// Returns `(command, swapped)` where `swapped` is `true` if a backwards range was swapped.
///
/// # Errors
/// Returns [`ExError`] if the range is invalid, visual marks are missing, or syntax fails.
pub fn parse_command(
    range: Option<&RangeSpec>,
    raw_rest: &str,
    ctx: &ExCtx,
) -> Result<(ExCommand, bool), ExError> {
    parse_command_with_opts(range, raw_rest, ctx, true, None)
}

/// Parses an ex command with editor search options for `:s`.
///
/// # Errors
/// Returns [`ExError`] if the range is invalid, visual marks are missing, or syntax fails.
pub fn parse_command_with_opts(
    range: Option<&RangeSpec>,
    raw_rest: &str,
    ctx: &ExCtx,
    smartcase: bool,
    last_search: Option<&str>,
) -> Result<(ExCommand, bool), ExError> {
    let rest = raw_rest.trim_start();
    let cur = ctx.cursor_line.min(ctx.len_lines.saturating_sub(1));
    let cur_def = LineRange {
        start: cur,
        end: cur,
    };
    if rest.is_empty() {
        let spec = range.ok_or_else(|| ExError::Syntax("empty command".to_owned()))?;
        let (r, sw) = range::resolve_with_note(Some(spec), cur_def, ctx)?;
        return Ok((ExCommand::Goto(r.end), sw));
    }
    let end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let (verb, tail) = (&rest[..end], &rest[end..]);
    let default = if matches!(verb, "sort" | "sor" | "g" | "global" | "v" | "vglobal") {
        LineRange {
            start: 0,
            end: ctx.len_lines.saturating_sub(1),
        }
    } else {
        cur_def
    };
    let resolve_it = |r| range::resolve_with_note(r, default, ctx);
    match verb {
        "d" | "delete" | "y" | "yank" => {
            let register = parse_register(tail.trim())?;
            let (r, sw) = resolve_it(range)?;
            let cmd = if verb.starts_with('d') {
                ExCommand::Delete { range: r, register }
            } else {
                ExCommand::Yank { range: r, register }
            };
            Ok((cmd, sw))
        }
        "m" | "move" | "t" | "co" | "copy" => {
            let dest = parse_dest(tail, ctx)?;
            let (r, sw) = resolve_it(range)?;
            let cmd = if verb.starts_with('m') {
                ExCommand::Move { range: r, dest }
            } else {
                ExCommand::Copy { range: r, dest }
            };
            Ok((cmd, sw))
        }
        "sort" | "sor" => {
            let flags = parse_sort_flags(tail)?;
            let (r, sw) = resolve_it(range)?;
            let (reverse, ignore_case, numeric, unique) = (
                flags & lines::SORT_REV != 0,
                flags & lines::SORT_ICASE != 0,
                flags & lines::SORT_NUM != 0,
                flags & lines::SORT_UNIQ != 0,
            );
            Ok((
                ExCommand::Sort {
                    range: r,
                    reverse,
                    ignore_case,
                    numeric,
                    unique,
                },
                sw,
            ))
        }
        "g" | "global" | "v" | "vglobal" => {
            let (r, sw) = resolve_it(range)?;
            let g = global::parse_global(rest, r, ctx, smartcase, last_search)?;
            Ok((ExCommand::Global(g), sw))
        }
        "normal" | "norm" => {
            let (r, sw) = resolve_it(range)?;
            let keys = normal::parse_normal_keys(tail.trim_start())?;
            Ok((ExCommand::Normal { range: r, keys }, sw))
        }
        "s" | "substitute" => {
            let (r, sw) = resolve_it(range)?;
            let sub = substitute::parse_substitute_with_last(rest, r, smartcase, last_search)?;
            Ok((ExCommand::Substitute(sub), sw))
        }
        "noh" | "nohlsearch" if range.is_some() => {
            Err(ExError::Syntax("`:noh` takes no range".to_owned()))
        }
        "noh" | "nohlsearch" if !tail.trim().is_empty() => {
            Err(ExError::Syntax("unexpected argument to `:noh`".to_owned()))
        }
        "noh" | "nohlsearch" => Ok((ExCommand::NoHighlight, false)),
        _ => Err(ExError::Syntax(format!("unknown command `{verb}`"))),
    }
}

/// Applies `cmd` to `buf` and optionally `vim`.
///
/// # Errors
/// Returns [`ExError`] if bounds are invalid or the command requires Vim mode.
pub fn apply(
    cmd: &ExCommand,
    buf: &mut Buffer,
    vim: Option<&mut VimState>,
) -> Result<ExOutcome, ExError> {
    match cmd {
        ExCommand::Delete { range, register } => {
            lines::apply_delete_or_yank(buf, *range, *register, vim, true)
        }
        ExCommand::Yank { range, register } => {
            lines::apply_delete_or_yank(buf, *range, *register, vim, false)
        }
        ExCommand::Move { range, dest } => lines::apply_move_or_copy(buf, *range, *dest, true),
        ExCommand::Copy { range, dest } => lines::apply_move_or_copy(buf, *range, *dest, false),
        ExCommand::Goto(line) => lines::apply_goto(buf, *line),
        ExCommand::Sort {
            range,
            reverse,
            ignore_case,
            numeric,
            unique,
        } => {
            let flags = (u8::from(*reverse) * lines::SORT_REV)
                | (u8::from(*ignore_case) * lines::SORT_ICASE)
                | (u8::from(*numeric) * lines::SORT_NUM)
                | (u8::from(*unique) * lines::SORT_UNIQ);
            lines::apply_sort(buf, *range, flags)
        }
        ExCommand::NoHighlight => {
            vim.ok_or(ExError::NeedsVim(":noh"))?
                .clear_search_highlight();
            Ok(ExOutcome { message: None })
        }
        ExCommand::Substitute(sub) => {
            let (count, lines) = substitute::apply_substitute(buf, sub)?;
            Ok(ExOutcome {
                message: Some(substitute::format_outcome(sub, count, lines)),
            })
        }
        ExCommand::Normal { .. } => Err(ExError::NeedsVim("normal")),
        ExCommand::Global(_) => Err(ExError::Syntax(
            "`:global` requires editor state".to_owned(),
        )),
    }
}

fn parse_register(arg: &str) -> Result<Option<char>, ExError> {
    if arg.is_empty() {
        return Ok(None);
    }
    match arg.chars().collect::<Vec<_>>().as_slice() {
        [ch] if *ch == '"' || ch.is_ascii_alphabetic() => Ok(Some(*ch)),
        _ => Err(ExError::Syntax(format!("invalid register `{arg}`"))),
    }
}

fn parse_dest(tail: &str, ctx: &ExCtx) -> Result<usize, ExError> {
    let (addr, after) = range::parse_addr(tail.trim())?.ok_or(ExError::InvalidRange)?;
    if after.trim().is_empty() {
        range::resolve_dest(&addr, ctx)
    } else {
        Err(ExError::InvalidRange)
    }
}

fn parse_sort_flags(tail: &str) -> Result<u8, ExError> {
    let mut rest = tail.trim_start();
    let mut flags = u8::from(rest.strip_prefix('!').is_some_and(|a| {
        rest = a;
        true
    })) * lines::SORT_REV;
    for ch in rest.chars().filter(|c| !c.is_ascii_whitespace()) {
        match ch {
            'i' => flags |= lines::SORT_ICASE,
            'n' => flags |= lines::SORT_NUM,
            'u' => flags |= lines::SORT_UNIQ,
            other => return Err(ExError::Syntax(format!("unknown sort flag `{other}`"))),
        }
    }
    Ok(flags)
}
