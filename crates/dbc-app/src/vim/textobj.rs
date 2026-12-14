//! Pure Vim text-object selection over a read-only [`Buffer`].

use std::ops::Range;

use crate::editor::Buffer;
use crate::vim::operator::{self, OpRange};
use crate::vim::registers::RegisterKind;

/// Text object selected after `i` (inner) or `a` (around) in Operator-pending mode.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TextObject {
    /// Word text object (`iw` / `aw`).
    Word {
        /// Whether to include adjacent whitespace (`aw`).
        around: bool,
    },
    /// Delimited quote text object on the current line (`i"` / `a"` / `i'` / `a'`).
    Quote {
        /// Quote delimiter character (`"` or `'`).
        ch: char,
        /// Whether to include the quotes and adjacent whitespace (`a"` / `a'`).
        around: bool,
    },
    /// Parenthesized block text object across lines (`i(` / `a(`).
    Paren {
        /// Whether to include the enclosing parentheses (`a(`).
        around: bool,
    },
    /// Paragraph text object (`ip` / `ap`), treating whitespace-only lines as blank.
    Paragraph {
        /// Whether to include adjacent blank lines (`ap`).
        around: bool,
    },
}

/// Computes the [`OpRange`] selected by `obj` at `cursor` with repeat `count`.
///
/// Returns `None` when no matching text object exists at or after `cursor` (for example,
/// `i(` outside any parentheses or `i"` on a line with fewer than two quotes).
#[must_use]
pub fn select(obj: TextObject, buf: &Buffer, cursor: usize, count: usize) -> Option<OpRange> {
    let (cur, n) = (cursor.min(buf.len_chars()), count.max(1));
    let cw = |range| OpRange {
        range,
        kind: RegisterKind::Charwise,
    };
    match obj {
        TextObject::Word { around } => select_word(buf, cur, n, around).map(cw),
        TextObject::Quote { ch, around } => select_quote(buf, cur, ch, around).map(cw),
        TextObject::Paren { around } => select_paren(buf, cur, n, around).map(cw),
        TextObject::Paragraph { around } => Some(select_paragraph(buf, cur, n, around)),
    }
}

fn select_word(buf: &Buffer, cur: usize, count: usize, around: bool) -> Option<Range<usize>> {
    let (ls, le) = line_bounds(buf, cur);
    let kind = (cur < le).then(|| buf.char_at(cur)).flatten().map(cls)?;
    let (mut s, mut e) = (scan_start(buf, cur, ls, kind), scan_end(buf, cur, le, kind));
    let next = |p| {
        buf.char_at(p)
            .filter(|_| p < le)
            .map_or(p, |c| scan_end(buf, p, le, cls(c)))
    };
    if !around {
        (1..count).for_each(|_| e = next(e));
        return Some(s..e);
    }
    let mut took = false;
    for i in 0..count {
        if i > 0 {
            e = next(e);
        }
        if kind == 0 {
            e = next(e);
        } else {
            let ws = scan_end(buf, e, le, 0);
            took |= ws > e;
            e = ws;
        }
    }
    if kind != 0 && !took {
        s = scan_start(buf, s, ls, 0);
    }
    Some(s..e)
}

fn select_quote(buf: &Buffer, cur: usize, ch: char, around: bool) -> Option<Range<usize>> {
    let (ls, le) = line_bounds(buf, cur);
    let qs: Vec<usize> = (ls..le)
        .filter(|&i| {
            buf.char_at(i) == Some(ch)
                && (0..(i - ls))
                    .take_while(|&k| buf.char_at(i - 1 - k) == Some('\\'))
                    .count()
                    % 2
                    == 0
        })
        .collect();
    let p = qs.chunks_exact(2).find(|p| cur <= p[1])?;
    if !around {
        return Some((p[0] + 1)..p[1]);
    }
    let (s, e) = (p[0], p[1] + 1);
    let ws = scan_end(buf, e, le, 0);
    Some(if ws > e {
        s..ws
    } else {
        scan_start(buf, s, ls, 0)..e
    })
}

fn select_paren(buf: &Buffer, cur: usize, count: usize, around: bool) -> Option<Range<usize>> {
    let on_open = usize::from(buf.char_at(cur) == Some('('));
    let open = if on_open == count {
        Some(cur)
    } else {
        find_delim(buf, (0..cur).rev(), (')', '('), count - on_open).or_else(|| {
            (cur..buf.len_chars())
                .filter(|&i| buf.char_at(i) == Some('('))
                .nth(count - 1)
        })
    }?;
    let close = find_delim(buf, (open + 1)..buf.len_chars(), ('(', ')'), 1)?;
    Some(if around {
        open..(close + 1)
    } else {
        (open + 1)..close
    })
}

fn find_delim(
    buf: &Buffer,
    mut it: impl Iterator<Item = usize>,
    (inc, dec): (char, char),
    mut n: usize,
) -> Option<usize> {
    let mut depth = 0usize;
    it.find(|&i| {
        let c = buf.char_at(i);
        if c == Some(inc) {
            depth += 1;
        } else if c == Some(dec) && depth == 0 {
            n -= 1;
            return n == 0;
        } else if c == Some(dec) {
            depth -= 1;
        }
        false
    })
}

fn select_paragraph(buf: &Buffer, cur: usize, count: usize, around: bool) -> OpRange {
    let total = buf.line_count();
    let line = buf.char_to_line(cur).min(total - 1);
    let blank = is_blank(buf, line);
    let (mut s, mut e) = (line, advance(buf, line, total, blank));
    while s > 0 && is_blank(buf, s - 1) == blank {
        s -= 1;
    }
    let extra = if around { count * 2 - 1 } else { count - 1 };
    let (mut want, mut took) = (blank, false);
    for _ in 0..extra {
        if e + 1 < total {
            want = !want;
            (e, took) = (advance(buf, e + 1, total, want), true);
        }
    }
    while around && !blank && !took && s > 0 && is_blank(buf, s - 1) {
        s -= 1;
    }
    operator::line_range(buf, s, e)
}

fn line_bounds(buf: &Buffer, pos: usize) -> (usize, usize) {
    let l = buf.char_to_line(pos);
    let s = buf.line_to_char(l);
    (s, s + buf.line_len(l))
}

fn cls(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else {
        1 + u8::from(!c.is_alphanumeric() && c != '_')
    }
}

fn scan_start(buf: &Buffer, mut p: usize, limit: usize, k: u8) -> usize {
    while p > limit
        && buf
            .char_at(buf.prev_grapheme(p))
            .is_some_and(|c| cls(c) == k)
    {
        p = buf.prev_grapheme(p);
    }
    p
}

fn scan_end(buf: &Buffer, mut p: usize, limit: usize, k: u8) -> usize {
    while p < limit && buf.char_at(p).is_some_and(|c| cls(c) == k) {
        p = buf.next_grapheme(p);
    }
    p
}

fn is_blank(buf: &Buffer, line: usize) -> bool {
    let s = buf.line_to_char(line);
    (0..buf.line_len(line)).all(|o| buf.char_at(s + o).is_some_and(char::is_whitespace))
}

fn advance(buf: &Buffer, mut l: usize, total: usize, blank: bool) -> usize {
    while l + 1 < total && is_blank(buf, l + 1) == blank {
        l += 1;
    }
    l
}
