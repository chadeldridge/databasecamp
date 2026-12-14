//! Pure Vim operator range computation and command message generation.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::editor::{Buffer, EditorMsg};
use crate::message::Message;
use crate::vim::motion::{self, Motion, MotionKind, Target};
use crate::vim::registers::{Register, RegisterKind};
use crate::vim::{TAB_SPACES, edit, move_to};

/// Vim operator applied to a motion range, text object, or visual selection.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Operator {
    /// Delete (`d`).
    Delete,
    /// Change (`c`).
    Change,
    /// Yank (`y`).
    Yank,
    /// Indent (`>`).
    Indent,
    /// Dedent (`<`).
    Dedent,
    /// Uppercase (`gU`).
    Upper,
    /// Lowercase (`gu`).
    Lower,
}

/// Character index range and register geometry targeted by an operator.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OpRange {
    /// Half-open character range in the buffer.
    pub range: Range<usize>,
    /// Register geometry (charwise, linewise, or blockwise).
    pub kind: RegisterKind,
}

/// Computes the [`OpRange`] spanned by `target` starting from `from`.
#[must_use]
pub fn range_for(target: &Target, from: usize, buf: &Buffer) -> OpRange {
    let (f, t) = (
        from.min(buf.len_chars()),
        target.cursor.min(buf.len_chars()),
    );
    let (a, b) = (f.min(t), f.max(t));
    match target.kind {
        MotionKind::Linewise => line_range(buf, buf.char_to_line(a), buf.char_to_line(b)),
        MotionKind::Inclusive => {
            let end = if b < line_bounds(buf, b).1 {
                buf.next_grapheme(b)
            } else {
                b
            };
            OpRange {
                range: a..end,
                kind: RegisterKind::Charwise,
            }
        }
        MotionKind::Exclusive => OpRange {
            range: a..b,
            kind: RegisterKind::Charwise,
        },
    }
}

/// Resolves an operator's motion target (handling `cw`/`cW`, `dw`/`dW`, and `dl`).
pub(crate) fn motion_target(op: Operator, m: Motion, b: &Buffer, n: usize) -> Option<Target> {
    let from = b.cursor();
    match m {
        Motion::WordFwd | Motion::BigWordFwd => Some(motion::word_op_target(
            b,
            from,
            n,
            m == Motion::BigWordFwd,
            op == Operator::Change,
        )),
        Motion::Right => Some(Target {
            cursor: step(b, from, line_bounds(b, from).1, n, true),
            kind: MotionKind::Exclusive,
            desired_col: None,
        }),
        _ => motion::apply(m, b, from, n, b.goal_col()),
    }
}

/// Builds a linewise [`OpRange`] covering inclusive logical lines `start_line..=end_line`.
#[must_use]
pub(crate) fn line_range(b: &Buffer, start_line: usize, end_line: usize) -> OpRange {
    let max = b.line_count().saturating_sub(1);
    let (s, e) = (
        start_line.min(max),
        end_line.min(max).max(start_line.min(max)),
    );
    let eb = b.line_to_char(e) + b.line_len(e);
    let end = eb + usize::from(b.char_at(eb) == Some('\n'));
    OpRange {
        range: b.line_to_char(s)..end,
        kind: RegisterKind::Linewise,
    }
}

/// Generates TEA messages for `op` over `r`, returning `(messages, enter_insert)`.
pub(crate) fn apply_op(op: Operator, r: &OpRange, b: &Buffer, reg: char) -> (Vec<Message>, bool) {
    let lw = r.kind == RegisterKind::Linewise;
    match op {
        Operator::Delete => (apply_delete(r, b, reg), false),
        Operator::Change => {
            let mut msgs = vec![Message::Editor(EditorMsg::BeginUndoGroup)];
            let end = r.range.end
                - usize::from(
                    lw && r.range.end > r.range.start && b.char_at(r.range.end - 1) == Some('\n'),
                );
            if !r.range.is_empty() || lw {
                msgs.push(yank_msg(r, b, reg, false));
            }
            if r.range.start < end {
                msgs.push(edit(r.range.start..end, String::new()));
            }
            (msgs, true)
        }
        Operator::Yank if !r.range.is_empty() || lw => {
            let mut msgs = vec![yank_msg(r, b, reg, true)];
            if !lw && r.range.start < b.cursor() {
                msgs.push(move_to(r.range.start));
            }
            (msgs, false)
        }
        Operator::Yank => (Vec::new(), false),
        Operator::Indent => (apply_shift(r, b, true), false),
        Operator::Dedent => (apply_shift(r, b, false), false),
        Operator::Upper => (apply_case(r, b, true), false),
        Operator::Lower => (apply_case(r, b, false), false),
    }
}

fn yank_msg(r: &OpRange, b: &Buffer, register: char, is_yank: bool) -> Message {
    let mut text = b.slice(r.range.clone());
    if r.kind == RegisterKind::Linewise && !text.ends_with('\n') {
        text.push('\n');
    }
    Message::Yank {
        text,
        kind: r.kind,
        register,
        is_yank,
    }
}

fn apply_delete(r: &OpRange, b: &Buffer, reg: char) -> Vec<Message> {
    if r.range.is_empty() {
        return Vec::new();
    }
    let (s, e) = (r.range.start, r.range.end);
    let (del_range, cursor) = if r.kind == RegisterKind::Linewise {
        let (sl, el) = (b.char_to_line(s), b.char_to_line(e.saturating_sub(1)));
        let no_nl = e == b.len_chars() && b.char_at(e.saturating_sub(1)) != Some('\n');
        let ds = s - usize::from(no_nl && s > 0 && b.char_at(s - 1) == Some('\n'));
        let cur = if ds == 0 && e == b.len_chars() {
            0
        } else if el + 1 < b.line_count() {
            ds + motion::first_non_blank_offset(b, el + 1)
        } else if sl > 0 {
            b.line_to_char(sl - 1) + motion::first_non_blank_offset(b, sl - 1)
        } else {
            0
        };
        (ds..e, cur)
    } else {
        let keep = b.char_at(e).is_some_and(|c| c != '\n') || s <= line_bounds(b, s).0;
        (s..e, if keep { s } else { b.prev_grapheme(s) })
    };
    vec![
        Message::Editor(EditorMsg::BeginUndoGroup),
        yank_msg(r, b, reg, false),
        edit(del_range, String::new()),
        move_to(cursor),
        Message::Editor(EditorMsg::EndUndoGroup),
    ]
}

/// Generates messages for `x` (`fwd = true`) or `X` (`fwd = false`).
pub(crate) fn apply_x(b: &Buffer, count: usize, fwd: bool, reg: char) -> Vec<Message> {
    let cur = b.cursor();
    let (s, e) = line_bounds(b, cur);
    let to = step(b, cur, if fwd { e } else { s }, count, fwd);
    let range = if fwd { cur..to } else { to..cur };
    apply_delete(
        &OpRange {
            range,
            kind: RegisterKind::Charwise,
        },
        b,
        reg,
    )
}

/// Generates messages for `p` (`before = false`) or `P` (`before = true`).
pub(crate) fn apply_put(b: &Buffer, reg: &Register, count: usize, before: bool) -> Vec<Message> {
    if reg.text.is_empty() {
        return Vec::new();
    }
    if reg.kind == RegisterKind::Blockwise {
        return crate::vim::visual::apply_block_put(b, reg, count, before);
    }
    let (n, cur) = (count.max(1), b.cursor());
    let (ls, le) = line_bounds(b, cur);
    let (at, ins, cursor) = if reg.kind == RegisterKind::Linewise {
        let unit = reg.text.strip_suffix('\n').unwrap_or(&reg.text);
        let rep = std::iter::repeat_n(unit, n).collect::<Vec<_>>().join("\n");
        let first = unit.lines().next().unwrap_or("");
        let off = first
            .chars()
            .position(|c| !matches!(c, ' ' | '\t'))
            .unwrap_or_else(|| first.chars().count().saturating_sub(1));
        if before {
            (ls, format!("{rep}\n"), ls + off)
        } else {
            (le, format!("\n{rep}"), le + 1 + off)
        }
    } else {
        let at = if !before && cur < le {
            b.next_grapheme(cur)
        } else {
            cur
        };
        let ins = reg.text.repeat(n);
        let last = ins
            .graphemes(true)
            .next_back()
            .map_or(0, |g| g.chars().count());
        let cursor = at + ins.chars().count().saturating_sub(last);
        (at, ins, cursor)
    };
    vec![
        Message::Editor(EditorMsg::BeginUndoGroup),
        edit(at..at, ins),
        move_to(cursor),
        Message::Editor(EditorMsg::EndUndoGroup),
    ]
}

/// Generates messages for `~` (toggle case of `count` graphemes on the current line).
pub(crate) fn apply_tilde(b: &Buffer, count: usize) -> Vec<Message> {
    let cur = b.cursor();
    let line = b.char_to_line(cur);
    let (_, le) = line_bounds(b, cur);
    let end = step(b, cur, le, count, true);
    if end == cur {
        return Vec::new();
    }
    let toggled: String = b.slice(cur..end).chars().map(toggle_char_case).collect();
    let cursor = end.min(motion::last_grapheme(b, line));
    replace_and_move(b, cur..end, toggled, cursor)
}

/// Generates messages for `r<ch>` (replace `count` graphemes on the current line with `ch`).
///
/// Returns `None` if fewer than `count.max(1)` graphemes remain on the line.
pub(crate) fn apply_replace(b: &Buffer, count: usize, ch: char) -> Option<Vec<Message>> {
    let n = count.max(1);
    let cur = b.cursor();
    let (_, le) = line_bounds(b, cur);
    let mut end = cur;
    for _ in 0..n {
        if end >= le {
            return None;
        }
        end = b.next_grapheme(end);
    }
    let rep: String = std::iter::repeat_n(ch, n).collect();
    Some(replace_and_move(b, cur..end, rep, cur + n - 1))
}

/// Generates messages for `J` (join `count.max(2)` lines with one space).
pub(crate) fn apply_join(b: &Buffer, count: usize) -> Vec<Message> {
    let start_line = b.char_to_line(b.cursor());
    apply_join_lines(b, start_line, start_line.saturating_add(count.max(2) - 1))
}

/// Joins inclusive lines `start_line..=end_line` (clamped to the last logical line) with one space.
pub(crate) fn apply_join_lines(b: &Buffer, start_line: usize, end_line: usize) -> Vec<Message> {
    let max_line = b.line_count().saturating_sub(1);
    if start_line >= max_line {
        return Vec::new();
    }
    let end_line = end_line.min(max_line);
    let start = b.line_to_char(start_line);
    let end = b.line_to_char(end_line) + b.line_len(end_line);
    let mut acc = b.line_text(start_line);
    let mut join_col = 0;
    for line in (start_line + 1)..=end_line {
        let next = b.line_text(line);
        let trimmed = next.trim_start_matches([' ', '\t']);
        join_col = acc.chars().count();
        let need_space = !acc.is_empty()
            && !trimmed.is_empty()
            && !acc.ends_with([' ', '\t'])
            && !trimmed.starts_with(')');
        if need_space {
            acc.push(' ');
        }
        acc.push_str(trimmed);
    }
    let cursor = start + join_col.min(last_grapheme_offset(&acc));
    vec![
        Message::Editor(EditorMsg::BeginUndoGroup),
        edit(start..end, acc),
        move_to(cursor),
        Message::Editor(EditorMsg::EndUndoGroup),
    ]
}

fn apply_shift(r: &OpRange, b: &Buffer, indent: bool) -> Vec<Message> {
    if r.range.is_empty() && r.kind != RegisterKind::Linewise {
        return Vec::new();
    }
    let sl = b.char_to_line(r.range.start);
    let el = if r.range.is_empty() {
        sl
    } else {
        b.char_to_line(r.range.end.saturating_sub(1))
    };
    let start = b.line_to_char(sl);
    let end = b.line_to_char(el) + b.line_len(el);
    let lines: Vec<String> = (sl..=el)
        .map(|l| {
            let text = b.line_text(l);
            if indent {
                if text.is_empty() {
                    text
                } else {
                    format!("{TAB_SPACES}{text}")
                }
            } else {
                dedent_line(&text).to_owned()
            }
        })
        .collect();
    let cursor = start + first_non_blank_in_str(lines.first().map_or("", String::as_str));
    replace_and_move(b, start..end, lines.join("\n"), cursor)
}

fn apply_case(r: &OpRange, b: &Buffer, upper: bool) -> Vec<Message> {
    if r.range.is_empty() {
        return Vec::new();
    }
    let src = b.slice(r.range.clone());
    let dst = if upper {
        src.to_uppercase()
    } else {
        src.to_lowercase()
    };
    let cursor = if r.kind == RegisterKind::Linewise {
        let sl = b.char_to_line(r.range.start);
        let el = b.char_to_line(r.range.end.saturating_sub(1));
        if sl == el {
            b.line_to_char(sl) + first_non_blank_in_str(&b.line_text(sl))
        } else if b.char_to_line(b.cursor()) == sl {
            b.cursor()
        } else {
            b.line_to_char(sl)
        }
    } else {
        r.range.start
    };
    replace_and_move(b, r.range.clone(), dst, cursor)
}

pub(crate) fn replace_and_move(
    b: &Buffer,
    range: Range<usize>,
    new_text: String,
    cursor: usize,
) -> Vec<Message> {
    if b.slice(range.clone()) == new_text {
        return if cursor == b.cursor() {
            Vec::new()
        } else {
            vec![move_to(cursor)]
        };
    }
    vec![
        Message::Editor(EditorMsg::BeginUndoGroup),
        edit(range, new_text),
        move_to(cursor),
        Message::Editor(EditorMsg::EndUndoGroup),
    ]
}

fn dedent_line(line: &str) -> &str {
    if let Some(rest) = line.strip_prefix('\t') {
        return rest;
    }
    let spaces = line.bytes().take(4).take_while(|&b| b == b' ').count();
    &line[spaces..]
}

pub(crate) fn toggle_char_case(c: char) -> char {
    if c == 'ß' {
        'ẞ'
    } else if c.is_lowercase() {
        single_char(c.to_uppercase()).unwrap_or(c)
    } else if c.is_uppercase() {
        single_char(c.to_lowercase()).unwrap_or(c)
    } else {
        c
    }
}

fn single_char(mut iter: impl Iterator<Item = char>) -> Option<char> {
    let first = iter.next()?;
    iter.next().is_none().then_some(first)
}

fn last_grapheme_offset(s: &str) -> usize {
    let last = s
        .graphemes(true)
        .next_back()
        .map_or(0, |g| g.chars().count());
    s.chars().count().saturating_sub(last)
}

fn first_non_blank_in_str(s: &str) -> usize {
    s.chars()
        .position(|c| !matches!(c, ' ' | '\t'))
        .unwrap_or_else(|| last_grapheme_offset(s))
}

fn line_bounds(b: &Buffer, pos: usize) -> (usize, usize) {
    let line = b.char_to_line(pos);
    let s = b.line_to_char(line);
    (s, s + b.line_len(line))
}

fn step(b: &Buffer, mut pos: usize, bound: usize, count: usize, fwd: bool) -> usize {
    let next = if fwd {
        Buffer::next_grapheme
    } else {
        Buffer::prev_grapheme
    };
    for _ in 0..count.max(1) {
        if pos == bound {
            break;
        }
        pos = next(b, pos);
    }
    pos
}
