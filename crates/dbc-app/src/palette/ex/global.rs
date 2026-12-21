//! `:g`/`:v` global command parsing and line-marking execution.

use super::pattern::{CaseMode, Pattern, parse_pattern};
use super::range::LineRange;
use super::substitute::split_delimited;
use super::{ExCommand, ExCtx, ExError, parse_command_with_opts};

/// Parsed `:g/pattern/command` or `:v/pattern/command`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GlobalCmd {
    pub range: LineRange,
    pub pattern: Pattern,
    pub invert: bool,
    pub command: Box<ExCommand>,
}

/// Parses `:g[lobal]/pattern/cmd` or `:v[global]/pattern/cmd`.
///
/// # Errors
/// Returns [`ExError`] if the delimiter is missing, pattern is empty/invalid, or the
/// sub-command is not one of `d`, `m`, `t`, `s`, `normal`, or `y`.
pub fn parse_global(
    rest: &str,
    range: LineRange,
    ctx: &ExCtx,
    smartcase: bool,
    last_search: Option<&str>,
) -> Result<GlobalCmd, ExError> {
    let (invert, body) = if let Some(b) = rest
        .strip_prefix("vglobal")
        .or_else(|| rest.strip_prefix('v'))
    {
        (true, b)
    } else if let Some(b) = rest
        .strip_prefix("global")
        .or_else(|| rest.strip_prefix('g'))
    {
        (false, b)
    } else {
        return Err(ExError::Syntax("expected `:g` or `:v`".to_owned()));
    };
    let delim = body
        .chars()
        .next()
        .filter(|c| !c.is_ascii_alphanumeric() && !c.is_ascii_whitespace())
        .ok_or_else(|| ExError::Syntax("missing delimiter for `:g`".to_owned()))?;
    let (raw_pat, after_pat) = split_delimited(&body[delim.len_utf8()..], delim, false)?;
    let sub_rest = after_pat
        .ok_or_else(|| ExError::Syntax("missing closing delimiter for `:g`".to_owned()))?
        .trim_start();
    let pat_src = if raw_pat.is_empty() {
        last_search.ok_or_else(|| ExError::Syntax("no previous pattern".to_owned()))?
    } else {
        &raw_pat
    };
    let case = if smartcase {
        CaseMode::Smart
    } else {
        CaseMode::Sensitive
    };
    let pattern = parse_pattern(pat_src, case)?;
    let sub_ctx = ExCtx {
        cursor_line: 0,
        len_lines: ctx.len_lines,
        visual: ctx.visual.clone(),
    };
    let (cmd, _) = parse_command_with_opts(None, sub_rest, &sub_ctx, smartcase, last_search)?;
    if !matches!(
        cmd,
        ExCommand::Delete { .. }
            | ExCommand::Yank { .. }
            | ExCommand::Move { .. }
            | ExCommand::Copy { .. }
            | ExCommand::Substitute(_)
            | ExCommand::Normal { .. }
    ) {
        return Err(ExError::Syntax(
            "unsupported sub-command for `:global`".to_owned(),
        ));
    }
    Ok(GlobalCmd {
        range,
        pattern,
        invert,
        command: Box::new(cmd),
    })
}

/// Retargets a `:global` sub-command to execute on single line `line`.
#[must_use]
pub fn retarget_to_line(cmd: &ExCommand, line: usize) -> ExCommand {
    let r = LineRange {
        start: line,
        end: line,
    };
    match cmd {
        ExCommand::Delete { register, .. } => ExCommand::Delete {
            range: r,
            register: *register,
        },
        ExCommand::Yank { register, .. } => ExCommand::Yank {
            range: r,
            register: *register,
        },
        ExCommand::Move { dest, .. } => ExCommand::Move {
            range: r,
            dest: *dest,
        },
        ExCommand::Copy { dest, .. } => ExCommand::Copy {
            range: r,
            dest: *dest,
        },
        ExCommand::Substitute(sub) => {
            let mut s = sub.clone();
            s.range = r;
            s.confirm = false;
            ExCommand::Substitute(s)
        }
        ExCommand::Normal { keys, .. } => ExCommand::Normal {
            range: r,
            keys: keys.clone(),
        },
        other => other.clone(),
    }
}
