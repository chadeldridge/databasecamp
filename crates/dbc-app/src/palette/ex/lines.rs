//! Line-oriented ex command execution: `:d`, `:y`, `:m`, `:t`, `:goto`, and `:sort`.

use std::cmp::Ordering;

use crate::editor::{Buffer, Edit};
use crate::vim::{Register, RegisterKind, VimState};

use super::range::LineRange;
use super::{ExError, ExOutcome};

pub(crate) const SORT_REV: u8 = 1;
pub(crate) const SORT_ICASE: u8 = 2;
pub(crate) const SORT_NUM: u8 = 4;
pub(crate) const SORT_UNIQ: u8 = 8;

/// Collects `range` as linewise text ending in `\n`.
#[must_use]
pub(crate) fn linewise_text(buf: &Buffer, range: LineRange) -> String {
    let mut text = (range.start..=range.end)
        .map(|i| buf.line_text(i))
        .collect::<Vec<_>>()
        .join("\n");
    text.push('\n');
    text
}

pub(crate) fn apply_delete_or_yank(
    buf: &mut Buffer,
    range: LineRange,
    register: Option<char>,
    vim: Option<&mut VimState>,
    delete: bool,
) -> Result<ExOutcome, ExError> {
    let total = buf.line_count();
    validate_range(range, total)?;
    match vim {
        Some(v) => {
            let text = linewise_text(buf, range);
            let reg = Register {
                text,
                kind: RegisterKind::Linewise,
            };
            v.registers_mut().set(register.unwrap_or('"'), reg);
        }
        None if register.is_some() => return Err(ExError::NeedsVim("registers")),
        None => {}
    }
    let n = range.end - range.start + 1;
    let s = if n == 1 { "" } else { "s" };
    if !delete {
        return Ok(ExOutcome {
            message: Some(format!("{n} line{s} yanked")),
        });
    }
    let cur_line = buf.char_to_line(buf.cursor());
    buf.apply(&Edit {
        range: delete_char_range(buf, range, total),
        text: String::new(),
    });
    let target = cur_line
        .min(range.start)
        .min(buf.line_count().saturating_sub(1));
    buf.set_cursor(buf.line_to_char(target), None);
    Ok(ExOutcome {
        message: Some(format!("{n} fewer line{s}")),
    })
}

pub(crate) fn apply_move_or_copy(
    buf: &mut Buffer,
    range: LineRange,
    dest: usize,
    is_move: bool,
) -> Result<ExOutcome, ExError> {
    let total = buf.line_count();
    validate_range(range, total)?;
    if dest > total {
        return Err(ExError::PastEnd(dest, total));
    }
    if is_move && dest > range.start && dest <= range.end {
        return Err(ExError::InvalidRange);
    }
    if is_move && (dest == range.start || dest == range.end + 1) {
        buf.set_cursor(buf.line_to_char(range.end), None);
        return Ok(ExOutcome { message: None });
    }
    let had_nl = has_trailing_newline(buf);
    let mut lines: Vec<String> = (0..total).map(|i| buf.line_text(i)).collect();
    let chunk: Vec<String> = if is_move {
        lines.drain(range.start..=range.end).collect()
    } else {
        lines[range.start..=range.end].to_vec()
    };
    let at = if is_move && dest > range.end {
        dest - chunk.len()
    } else {
        dest
    };
    let cursor_line = at + chunk.len() - 1;
    lines.splice(at..at, chunk);
    let mut text = lines.join("\n");
    if had_nl && !text.is_empty() {
        text.push('\n');
    }
    buf.apply(&Edit {
        range: 0..buf.len_chars(),
        text,
    });
    buf.set_cursor(buf.line_to_char(cursor_line), None);
    Ok(ExOutcome { message: None })
}

pub(crate) fn apply_goto(buf: &mut Buffer, line: usize) -> Result<ExOutcome, ExError> {
    let total = buf.line_count();
    if line >= total {
        return Err(ExError::PastEnd(line + 1, total));
    }
    buf.set_cursor(buf.line_to_char(line), None);
    Ok(ExOutcome { message: None })
}

pub(crate) fn apply_sort(
    buf: &mut Buffer,
    range: LineRange,
    flags: u8,
) -> Result<ExOutcome, ExError> {
    validate_range(range, buf.line_count())?;
    let mut lines: Vec<String> = (range.start..=range.end)
        .map(|i| buf.line_text(i))
        .collect();
    lines.sort_by(|a, b| sort_cmp(a, b, flags));
    if flags & SORT_UNIQ != 0 {
        lines.dedup_by(|a, b| sort_cmp(a, b, flags & !SORT_REV) == Ordering::Equal);
    }
    buf.replace_lines(range.start..range.end + 1, &lines);
    buf.set_cursor(buf.line_to_char(range.start), None);
    Ok(ExOutcome { message: None })
}

const fn validate_range(range: LineRange, total: usize) -> Result<(), ExError> {
    if range.start > range.end {
        Err(ExError::InvalidRange)
    } else if range.end >= total {
        Err(ExError::PastEnd(range.end + 1, total))
    } else {
        Ok(())
    }
}

fn has_trailing_newline(buf: &Buffer) -> bool {
    buf.len_chars() > 0 && buf.char_at(buf.len_chars() - 1) == Some('\n')
}

fn delete_char_range(buf: &Buffer, range: LineRange, total: usize) -> std::ops::Range<usize> {
    if range.start == 0 && range.end + 1 == total {
        return 0..buf.len_chars();
    }
    if range.end + 1 < total {
        return buf.line_to_char(range.start)..buf.line_to_char(range.end + 1);
    }
    let start = buf.line_to_char(range.start);
    if has_trailing_newline(buf) {
        start..buf.len_chars()
    } else {
        start.saturating_sub(1)..buf.len_chars()
    }
}

fn sort_cmp(a: &str, b: &str, flags: u8) -> Ordering {
    let text = if flags & SORT_ICASE != 0 {
        a.to_lowercase().cmp(&b.to_lowercase())
    } else {
        a.cmp(b)
    };
    let ord = if flags & SORT_NUM != 0 {
        extract_number(a).cmp(&extract_number(b)).then(text)
    } else {
        text
    };
    if flags & SORT_REV != 0 {
        ord.reverse()
    } else {
        ord
    }
}

fn extract_number(s: &str) -> Option<i128> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let neg = bytes[i] == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
        if neg || bytes[i].is_ascii_digit() {
            let start = i;
            i += usize::from(neg);
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            return s[start..i].parse::<i128>().ok();
        }
        i += 1;
    }
    None
}
