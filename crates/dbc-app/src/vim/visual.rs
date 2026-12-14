//! Pure Vim visual selection geometry and operator application over a read-only [`Buffer`].

use std::ops::{Range, RangeInclusive};

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::editor::{Buffer, EditorMsg, Selection, SelectionKind};
use crate::message::Message;
use crate::vim::operator::{self, OpRange, Operator};
use crate::vim::registers::{Register, RegisterKind};
use crate::vim::{VisualKind, edit, move_to};

#[derive(Clone, Copy)]
pub(crate) struct VisualSel {
    pub(crate) kind: VisualKind,
    pub(crate) anchor: usize,
    pub(crate) head: usize,
    pub(crate) dollar: bool,
}

#[derive(Clone, Copy)]
struct BlockSpan {
    min_line: usize,
    max_line: usize,
    min_col: usize,
    max_col: usize,
    dollar: bool,
}

pub(crate) const fn set_selection(anchor: usize, head: usize, kind: VisualKind) -> Message {
    let kind = match kind {
        VisualKind::Char => SelectionKind::Char,
        VisualKind::Line => SelectionKind::Line,
        VisualKind::Block => SelectionKind::Block,
    };
    Message::Editor(EditorMsg::SetSelection(Some(Selection {
        anchor,
        head,
        kind,
    })))
}

pub(crate) const fn clear_selection() -> Message {
    Message::Editor(EditorMsg::SetSelection(None))
}

/// Returns the normalized inclusive line span (`min..=max`) covered by `anchor` and `head`.
#[must_use]
pub fn line_span(buf: &Buffer, anchor: usize, head: usize) -> RangeInclusive<usize> {
    let len = buf.len_chars();
    let a = buf.char_to_line(anchor.min(len));
    let b = buf.char_to_line(head.min(len));
    a.min(b)..=a.max(b)
}

fn flat_range(buf: &Buffer, sel: VisualSel) -> OpRange {
    if sel.kind == VisualKind::Line {
        let sp = line_span(buf, sel.anchor, sel.head);
        return operator::line_range(buf, *sp.start(), *sp.end());
    }
    let len = buf.len_chars();
    let (a, b) = (sel.anchor.min(len), sel.head.min(len));
    let end = if len == 0 {
        0
    } else {
        buf.next_grapheme(a.max(b))
    };
    OpRange {
        range: a.min(b)..end,
        kind: RegisterKind::Charwise,
    }
}

fn block_span(buf: &Buffer, sel: VisualSel) -> BlockSpan {
    let len = buf.len_chars();
    let (a, b) = (sel.anchor.min(len), sel.head.min(len));
    let (la, lb) = (buf.char_to_line(a), buf.char_to_line(b));
    let (ca, cb) = (buf.display_col(a), buf.display_col(b));
    BlockSpan {
        min_line: la.min(lb),
        max_line: la.max(lb),
        min_col: ca.min(cb),
        max_col: ca.max(cb),
        dollar: sel.dollar,
    }
}

fn block_slice(buf: &Buffer, line: usize, sp: BlockSpan) -> Range<usize> {
    let ls = buf.line_to_char(line);
    let le = ls + buf.line_len(line);
    if ls == le || buf.display_col(le) <= sp.min_col {
        return le..le;
    }
    let start = buf.char_at_display_col(line, sp.min_col);
    let end = if sp.dollar {
        le
    } else {
        let ec = buf.char_at_display_col(line, sp.max_col);
        if ec < le { buf.next_grapheme(ec) } else { le }
    };
    start..end.max(start)
}

fn map_block(
    buf: &Buffer,
    sp: BlockSpan,
    clamp: bool,
    mut map: impl FnMut(&str) -> String,
) -> (Range<usize>, Vec<String>, usize) {
    let start = buf.line_to_char(sp.min_line);
    let end = buf.line_to_char(sp.max_line) + buf.line_len(sp.max_line);
    let lines: Vec<String> = (sp.min_line..=sp.max_line)
        .map(|l| {
            let ls = buf.line_to_char(l);
            let le = ls + buf.line_len(l);
            let r = block_slice(buf, l, sp);
            let mid = map(&buf.slice(r.clone()));
            format!("{}{mid}{}", buf.slice(ls..r.start), buf.slice(r.end..le))
        })
        .collect();
    let off = lines.first().map_or(0, |s| col_off(s, sp.min_col, clamp));
    (start..end, lines, start + off)
}

pub(crate) fn apply_transform(
    buf: &Buffer,
    sel: VisualSel,
    mut map: impl FnMut(&str) -> String,
) -> Vec<Message> {
    if sel.kind == VisualKind::Block {
        let (bounds, lines, cur) = map_block(buf, block_span(buf, sel), true, map);
        return operator::replace_and_move(buf, bounds, lines.join("\n"), cur);
    }
    let r = flat_range(buf, sel);
    if r.range.is_empty() {
        return Vec::new();
    }
    let dst = map(&buf.slice(r.range.clone()));
    operator::replace_and_move(buf, r.range.clone(), dst, r.range.start)
}

pub(crate) fn apply_operator(
    op: Operator,
    buf: &Buffer,
    sel: VisualSel,
    reg: char,
) -> (Vec<Message>, bool) {
    match op {
        Operator::Indent | Operator::Dedent => {
            let sp = line_span(buf, sel.anchor, sel.head);
            let r = operator::line_range(buf, *sp.start(), *sp.end());
            operator::apply_op(op, &r, buf, reg)
        }
        Operator::Upper => (apply_transform(buf, sel, str::to_uppercase), false),
        Operator::Lower => (apply_transform(buf, sel, str::to_lowercase), false),
        _ if sel.kind == VisualKind::Block => apply_block_op(op, buf, block_span(buf, sel), reg),
        _ => {
            let r = flat_range(buf, sel);
            let (mut msgs, ins) = operator::apply_op(op, &r, buf, reg);
            let moved = msgs
                .iter()
                .any(|m| matches!(m, Message::Editor(EditorMsg::MoveTo { .. })));
            if op == Operator::Yank && r.range.start != buf.cursor() && !moved {
                msgs.push(move_to(r.range.start));
            }
            (msgs, ins)
        }
    }
}

fn apply_block_op(op: Operator, buf: &Buffer, sp: BlockSpan, reg: char) -> (Vec<Message>, bool) {
    let text = (sp.min_line..=sp.max_line)
        .map(|l| buf.slice(block_slice(buf, l, sp)))
        .collect::<Vec<_>>()
        .join("\n");
    let yank = Message::Yank {
        text,
        kind: RegisterKind::Blockwise,
        register: reg,
        is_yank: op == Operator::Yank,
    };
    if op == Operator::Yank {
        let first = buf.line_text(sp.min_line);
        let cur = buf.line_to_char(sp.min_line) + col_off(&first, sp.min_col, true);
        let msgs = if cur == buf.cursor() {
            vec![yank]
        } else {
            vec![yank, move_to(cur)]
        };
        return (msgs, false);
    }
    let ins = op == Operator::Change;
    let (bounds, lines, cur) = map_block(buf, sp, !ins, |_| String::new());
    let mut msgs = vec![
        Message::Editor(EditorMsg::BeginUndoGroup),
        yank,
        edit(bounds, lines.join("\n")),
        move_to(cur),
    ];
    if !ins {
        msgs.push(Message::Editor(EditorMsg::EndUndoGroup));
    }
    (msgs, ins)
}

pub(crate) fn apply_replace(buf: &Buffer, sel: VisualSel, ch: char) -> Vec<Message> {
    apply_transform(buf, sel, |s| {
        s.graphemes(true)
            .map(|g| {
                if matches!(g, "\n" | "\r\n") {
                    g.to_owned()
                } else {
                    ch.to_string()
                }
            })
            .collect()
    })
}

pub(crate) fn apply_join(buf: &Buffer, sel: VisualSel) -> Vec<Message> {
    let sp = line_span(buf, sel.anchor, sel.head);
    let end = if sp.start() == sp.end() {
        sp.start().saturating_add(1)
    } else {
        *sp.end()
    };
    operator::apply_join_lines(buf, *sp.start(), end)
}

pub(crate) fn apply_block_put(
    buf: &Buffer,
    reg: &Register,
    count: usize,
    before: bool,
) -> Vec<Message> {
    if reg.text.is_empty() {
        return Vec::new();
    }
    let (n, cur) = (count.max(1), buf.cursor());
    let line = buf.char_to_line(cur);
    let ls = buf.line_to_char(line);
    let le = ls + buf.line_len(line);
    let at = if !before && cur < le {
        buf.next_grapheme(cur)
    } else {
        cur
    };
    let col = buf.display_col(at);
    let rows: Vec<&str> = reg.text.split('\n').collect();
    let max_w = rows.iter().map(|s| s.width()).max().unwrap_or(0);
    let existing = buf.line_count();
    let last = (line + rows.len() - 1).min(existing.saturating_sub(1));
    let end = if buf.is_empty() {
        0
    } else {
        buf.line_to_char(last) + buf.line_len(last)
    };
    let out: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| paste_row(buf, line + i, existing, col, &repeat_row(row, max_w, n)))
        .collect();
    let off = out.first().map_or(0, |s| col_off(s, col, true));
    vec![
        Message::Editor(EditorMsg::BeginUndoGroup),
        edit(ls..end, out.join("\n")),
        move_to(ls + off),
        Message::Editor(EditorMsg::EndUndoGroup),
    ]
}

fn repeat_row(row: &str, max_w: usize, n: usize) -> String {
    if n <= 1 {
        return row.to_owned();
    }
    let pad = " ".repeat(max_w.saturating_sub(row.width()));
    (0..n)
        .map(|k| {
            if k + 1 < n {
                format!("{row}{pad}")
            } else {
                row.to_owned()
            }
        })
        .collect()
}

fn paste_row(buf: &Buffer, target: usize, existing: usize, col: usize, chunk: &str) -> String {
    if buf.is_empty() || target >= existing {
        return format!("{}{chunk}", " ".repeat(col));
    }
    let text = buf.line_text(target);
    let w = text.width();
    if w < col {
        return format!("{text}{}{chunk}", " ".repeat(col - w));
    }
    let off = buf.char_at_display_col(target, col) - buf.line_to_char(target);
    let byte = text.char_indices().nth(off).map_or(text.len(), |(i, _)| i);
    format!("{}{chunk}{}", &text[..byte], &text[byte..])
}

fn col_off(line: &str, col: usize, clamp: bool) -> usize {
    let (mut w, mut off, mut last) = (0, 0, 0);
    for g in line.graphemes(true) {
        let gw = g.width();
        if w + gw > col && w > 0 {
            break;
        }
        if w >= col {
            return off;
        }
        last = off;
        w += gw;
        off += g.chars().count();
    }
    if clamp && off > 0 && off == line.chars().count() {
        last
    } else {
        off
    }
}
