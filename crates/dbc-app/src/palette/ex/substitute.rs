//! `:s` substitution parsing, line rewriting, and confirmation overlay state.

use std::ops::Range;

use super::ExError;
use super::pattern::{CaseMode, Pattern, parse_pattern};
use super::range::LineRange;
use crate::editor::Buffer;

/// Status-line notice shown whenever unescaped regex metacharacters are matched literally (R1).
pub const LITERAL_PATTERNS_MSG: &str = "patterns are literal (see :help-patterns)";

/// Parsed `:s/pattern/replacement/flags` command.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SubstituteCmd {
    pub range: LineRange,
    pub pattern: Pattern,
    pub replacement: String,
    pub global: bool,
    pub confirm: bool,
}

/// Interactive confirmation state for `:s/.../.../c`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SubstituteConfirmState {
    pub cmd: SubstituteCmd,
    pub line: usize,
    pub byte: usize,
    pub done: usize,
}

/// Parses `:s/pattern/replacement/flags` from `rest` (starting at `s` or delimiter).
///
/// # Errors
/// Returns [`ExError`] if the delimiter is missing, escaping is malformed, or flags are invalid.
pub fn parse_substitute(
    rest: &str,
    range: LineRange,
    smartcase: bool,
) -> Result<SubstituteCmd, ExError> {
    parse_substitute_with_last(rest, range, smartcase, None)
}

/// Parses `:s/pattern/replacement/flags`, falling back to `last_search` for an empty pattern.
///
/// # Errors
/// Returns [`ExError`] if no pattern is available or syntax/flags are invalid.
pub fn parse_substitute_with_last(
    rest: &str,
    range: LineRange,
    smartcase: bool,
    last_search: Option<&str>,
) -> Result<SubstituteCmd, ExError> {
    let body = rest
        .strip_prefix("substitute")
        .or_else(|| rest.strip_prefix('s'))
        .unwrap_or(rest);
    let delim = body
        .chars()
        .next()
        .filter(|c| !c.is_ascii_alphanumeric() && !c.is_ascii_whitespace())
        .ok_or_else(|| ExError::Syntax("missing delimiter for `:s`".to_owned()))?;
    let (raw_pat, after_pat) = split_delimited(&body[delim.len_utf8()..], delim, false)?;
    let (replacement, flags_str) = if let Some(after) = after_pat {
        let (repl, f) = split_delimited(after, delim, true)?;
        (repl, f.unwrap_or(""))
    } else {
        (String::new(), "")
    };
    let (global, confirm, case) = parse_flags(flags_str, smartcase)?;
    let pat_src = if raw_pat.is_empty() {
        last_search.ok_or_else(|| ExError::Syntax("no previous pattern".to_owned()))?
    } else {
        &raw_pat
    };
    Ok(SubstituteCmd {
        range,
        pattern: parse_pattern(pat_src, case)?,
        replacement,
        global,
        confirm,
    })
}

/// Rewrites `line` according to `cmd` without rescanning replaced text.
///
/// Returns `(rewritten_line, substitution_count)`.
#[must_use]
pub fn substitute_line(line: &str, cmd: &SubstituteCmd) -> (String, usize) {
    let (mut out, mut last, mut count) = (String::with_capacity(line.len()), 0, 0);
    for m in cmd.pattern.find_iter(line) {
        out.push_str(&line[last..m.start]);
        push_replacement(&mut out, &cmd.replacement, &line[m.clone()]);
        last = m.end;
        count += 1;
        if !cmd.global {
            break;
        }
    }
    if count == 0 {
        return (line.to_owned(), 0);
    }
    out.push_str(&line[last..]);
    (out, count)
}

/// Applies a non-interactive substitution across `cmd.range` in `buf`.
///
/// Returns `(total_replacements, lines_changed)`.
///
/// # Errors
/// Returns [`ExError::InvalidRange`] or [`ExError::PastEnd`] if `cmd.range` is out of bounds.
pub fn apply_substitute(buf: &mut Buffer, cmd: &SubstituteCmd) -> Result<(usize, usize), ExError> {
    let total = buf.line_count();
    if cmd.range.start > cmd.range.end {
        return Err(ExError::InvalidRange);
    }
    if cmd.range.end >= total {
        return Err(ExError::PastEnd(cmd.range.end + 1, total));
    }
    let (mut total_subs, mut lines_changed) = (0, 0);
    let mut new_lines = Vec::with_capacity(cmd.range.end - cmd.range.start + 1);
    for idx in cmd.range.start..=cmd.range.end {
        let (rewritten, count) = substitute_line(&buf.line_text(idx), cmd);
        if count > 0 {
            total_subs += count;
            lines_changed += 1;
        }
        new_lines.push(rewritten);
    }
    if total_subs > 0 {
        buf.replace_lines(cmd.range.start..cmd.range.end + 1, &new_lines);
    }
    Ok((total_subs, lines_changed))
}

/// Replaces a single match byte range on `line` in `buf`, returning the replacement byte length.
pub fn replace_single_match(
    buf: &mut Buffer,
    line: usize,
    m: &Range<usize>,
    replacement: &str,
) -> usize {
    let text = buf.line_text(line);
    let mut repl = String::new();
    push_replacement(&mut repl, replacement, &text[m.clone()]);
    let updated = format!("{}{repl}{}", &text[..m.start], &text[m.end..]);
    buf.replace_lines(line..line + 1, &[updated]);
    let col = text[..m.start].chars().count();
    buf.set_cursor(buf.line_to_char(line) + col, None);
    repl.len()
}

/// Finds the next match in `range` at or after `(start_line, start_byte)`.
#[must_use]
pub fn find_next_match(
    buf: &Buffer,
    cmd: &SubstituteCmd,
    start_line: usize,
    start_byte: usize,
) -> Option<(usize, Range<usize>)> {
    let end_line = cmd.range.end.min(buf.line_count().saturating_sub(1));
    (start_line..=end_line).find_map(|line| {
        let from = if line == start_line { start_byte } else { 0 };
        cmd.pattern
            .find_from(&buf.line_text(line), from)
            .map(|m| (line, m))
    })
}

/// Formats the status-line message for a completed substitution.
#[must_use]
pub fn format_outcome(cmd: &SubstituteCmd, count: usize, lines: usize) -> String {
    if cmd.pattern.has_literal_specials() {
        return LITERAL_PATTERNS_MSG.to_owned();
    }
    if count == 0 {
        return "pattern not found".to_owned();
    }
    let s = if count == 1 { "" } else { "s" };
    let l = if lines == 1 { "" } else { "s" };
    format!("{count} substitution{s} on {lines} line{l}")
}

fn push_replacement(out: &mut String, template: &str, matched: &str) {
    let mut chars = template.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '&' => out.push_str(matched),
            '\\' => out.push(chars.next().unwrap_or('\\')),
            other => out.push(other),
        }
    }
}

pub(crate) fn split_delimited(
    src: &str,
    delim: char,
    is_repl: bool,
) -> Result<(String, Option<&str>), ExError> {
    let mut out = String::new();
    let mut chars = src.char_indices();
    while let Some((idx, ch)) = chars.next() {
        if ch == delim {
            return Ok((out, Some(&src[idx + ch.len_utf8()..])));
        }
        if ch == '\\' {
            let (_, next) = chars
                .next()
                .ok_or_else(|| ExError::Syntax("trailing backslash".to_owned()))?;
            if next == delim {
                out.push(next);
            } else if is_repl && next == '\\' {
                out.push_str("\\\\");
            } else {
                out.push('\\');
                out.push(next);
            }
        } else {
            out.push(ch);
        }
    }
    Ok((out, None))
}

fn parse_flags(flags: &str, smartcase: bool) -> Result<(bool, bool, CaseMode), ExError> {
    let (mut global, mut confirm) = (false, false);
    let mut case = if smartcase {
        CaseMode::Smart
    } else {
        CaseMode::Sensitive
    };
    for ch in flags.trim().chars() {
        match ch {
            'g' => global = true,
            'c' => confirm = true,
            'i' => case = CaseMode::Insensitive,
            'I' => case = CaseMode::Sensitive,
            other => {
                return Err(ExError::Syntax(format!(
                    "unknown substitute flag `{other}`"
                )));
            }
        }
    }
    Ok((global, confirm, case))
}
