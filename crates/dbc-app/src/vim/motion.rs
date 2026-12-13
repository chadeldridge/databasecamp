//! Pure Vim cursor, line, and word motions over a read-only [`Buffer`].

use crate::editor::Buffer;

/// Cursor motion supported by the Vim engine.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Motion {
    /// Move left by grapheme (`h`).
    Left,
    /// Move right by grapheme (`l`).
    Right,
    /// Move up preserving desired display column (`k`).
    Up,
    /// Move down preserving desired display column (`j`).
    Down,
    /// Jump to column 0 of the current line (`0`).
    LineStart,
    /// Jump to the first non-blank character on the current line (`^`).
    FirstNonBlank,
    /// Jump to the last character on the line (`$`, with count moving down `count - 1` lines).
    LineEnd,
    /// Jump to the first non-blank of line `count` (default line 1, `gg`).
    FileStart,
    /// Jump to the first non-blank of line `count` (default last line, `G`).
    FileEnd,
    /// Move forward to the start of the next word (`w`).
    WordFwd,
    /// Move backward to the start of the previous word (`b`).
    WordBack,
    /// Move forward to the end of the current or next word (`e`).
    WordEnd,
    /// Move forward to the start of the next whitespace-delimited WORD (`W`).
    BigWordFwd,
    /// Move backward to the start of the previous whitespace-delimited WORD (`B`).
    BigWordBack,
    /// Move forward to the end of the current or next whitespace-delimited WORD (`E`).
    BigWordEnd,
}

/// How an operator interprets the range between the start cursor and [`Target::cursor`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum MotionKind {
    /// Target character is excluded from the operated range.
    Exclusive,
    /// Target character is included in the operated range.
    Inclusive,
    /// Operation spans whole lines from start line through target line.
    Linewise,
}

/// Destination computed by [`apply`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Target {
    /// Resulting cursor character index on a grapheme boundary.
    pub cursor: usize,
    /// Range inclusivity/linewise classification for operators.
    pub kind: MotionKind,
    /// Updated sticky display column (`Some` for vertical motions, `None` otherwise).
    pub desired_col: Option<usize>,
}

/// Computes the target cursor position for `motion` starting at `from` with repeat `count`.
///
/// A `count` of `0` means no explicit count was given (defaulting to `1` for repeatable
/// motions, line `1` for [`Motion::FileStart`], and the last logical line for
/// [`Motion::FileEnd`]).
#[must_use]
pub fn apply(
    motion: Motion,
    buf: &Buffer,
    from: usize,
    count: usize,
    desired_col: Option<usize>,
) -> Option<Target> {
    let from = from.min(buf.len_chars());
    let n = count.max(1);
    let max_line = buf.line_count().saturating_sub(1);
    let target = match motion {
        Motion::Left => plain(move_left(buf, from, n), MotionKind::Exclusive),
        Motion::Right => plain(move_right(buf, from, n), MotionKind::Exclusive),
        Motion::Up => move_vertical(buf, from, n, false, desired_col),
        Motion::Down => move_vertical(buf, from, n, true, desired_col),
        Motion::LineStart => plain(
            buf.line_to_char(buf.char_to_line(from)),
            MotionKind::Exclusive,
        ),
        Motion::FirstNonBlank => plain(
            first_non_blank(buf, buf.char_to_line(from)),
            MotionKind::Exclusive,
        ),
        Motion::LineEnd => {
            let line = buf.char_to_line(from).saturating_add(n - 1).min(max_line);
            plain(last_grapheme(buf, line), MotionKind::Inclusive)
        }
        Motion::FileStart => {
            let line = count.saturating_sub(1).min(max_line);
            plain(first_non_blank(buf, line), MotionKind::Linewise)
        }
        Motion::FileEnd => {
            let line = if count == 0 {
                max_line
            } else {
                count.saturating_sub(1).min(max_line)
            };
            plain(first_non_blank(buf, line), MotionKind::Linewise)
        }
        Motion::WordFwd => plain(
            repeat(from, n, |p| word_fwd(buf, p, false)),
            MotionKind::Exclusive,
        ),
        Motion::BigWordFwd => plain(
            repeat(from, n, |p| word_fwd(buf, p, true)),
            MotionKind::Exclusive,
        ),
        Motion::WordBack => plain(
            repeat(from, n, |p| word_back(buf, p, false)),
            MotionKind::Exclusive,
        ),
        Motion::BigWordBack => plain(
            repeat(from, n, |p| word_back(buf, p, true)),
            MotionKind::Exclusive,
        ),
        Motion::WordEnd => plain(
            repeat(from, n, |p| word_end(buf, p, false)),
            MotionKind::Inclusive,
        ),
        Motion::BigWordEnd => plain(
            repeat(from, n, |p| word_end(buf, p, true)),
            MotionKind::Inclusive,
        ),
    };
    Some(target)
}

const fn plain(cursor: usize, kind: MotionKind) -> Target {
    Target {
        cursor,
        kind,
        desired_col: None,
    }
}

fn repeat(mut pos: usize, n: usize, step: impl Fn(usize) -> usize) -> usize {
    for _ in 0..n {
        let next = step(pos);
        if next == pos {
            break;
        }
        pos = next;
    }
    pos
}

/// Returns the last grapheme start on `line` (or line start if the line is empty).
pub(crate) fn last_grapheme(buf: &Buffer, line: usize) -> usize {
    let start = buf.line_to_char(line);
    let len = buf.line_len(line);
    if len == 0 {
        start
    } else {
        buf.prev_grapheme(start + len)
    }
}

fn first_non_blank(buf: &Buffer, line: usize) -> usize {
    let start = buf.line_to_char(line);
    let len = buf.line_len(line);
    (0..len)
        .find(|&off| {
            buf.char_at(start + off)
                .is_some_and(|c| !matches!(c, ' ' | '\t'))
        })
        .map_or_else(|| last_grapheme(buf, line), |off| start + off)
}

fn move_left(buf: &Buffer, from: usize, n: usize) -> usize {
    let start = buf.line_to_char(buf.char_to_line(from));
    let mut pos = from;
    for _ in 0..n {
        if pos <= start {
            break;
        }
        pos = buf.prev_grapheme(pos);
    }
    pos
}

fn move_right(buf: &Buffer, from: usize, n: usize) -> usize {
    let last = last_grapheme(buf, buf.char_to_line(from));
    let mut pos = from;
    for _ in 0..n {
        if pos >= last {
            break;
        }
        pos = buf.next_grapheme(pos);
    }
    pos
}

fn move_vertical(
    buf: &Buffer,
    from: usize,
    n: usize,
    down: bool,
    desired_col: Option<usize>,
) -> Target {
    let line = buf.char_to_line(from);
    let max_line = buf.line_count().saturating_sub(1);
    let target_line = if down {
        line.saturating_add(n).min(max_line)
    } else {
        line.saturating_sub(n)
    };
    let col = desired_col.unwrap_or_else(|| buf.display_col(from));
    let start = buf.line_to_char(target_line);
    let last = last_grapheme(buf, target_line);
    let cursor = buf.char_at_display_col(target_line, col).clamp(start, last);
    Target {
        cursor,
        kind: MotionKind::Linewise,
        desired_col: Some(col),
    }
}

fn effective_end(buf: &Buffer) -> usize {
    let len = buf.len_chars();
    if len > 0 && buf.char_at(len - 1) == Some('\n') {
        len - 1
    } else {
        len
    }
}

fn char_class(c: char, big: bool) -> u8 {
    if c.is_whitespace() {
        0
    } else if big || c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

fn is_empty_line_at(buf: &Buffer, pos: usize) -> bool {
    buf.char_at(pos) == Some('\n') && (pos == 0 || buf.char_at(pos - 1) == Some('\n'))
}

fn word_fwd(buf: &Buffer, from: usize, big: bool) -> usize {
    let limit = effective_end(buf);
    let max_pos = last_grapheme(buf, buf.line_count().saturating_sub(1));
    if limit == 0 || from >= limit {
        return max_pos;
    }
    let mut pos = from;
    let start_cls = buf.char_at(pos).map_or(0, |c| char_class(c, big));
    if start_cls != 0 {
        while pos < limit
            && buf
                .char_at(pos)
                .is_some_and(|c| char_class(c, big) == start_cls)
        {
            pos = buf.next_grapheme(pos);
        }
    }
    while pos < limit && buf.char_at(pos).is_some_and(char::is_whitespace) {
        if buf.char_at(pos) == Some('\n') {
            pos += 1;
            if pos == limit || buf.char_at(pos) == Some('\n') {
                return pos.min(max_pos);
            }
        } else {
            pos = buf.next_grapheme(pos);
        }
    }
    if pos >= limit { max_pos } else { pos }
}

fn word_back(buf: &Buffer, from: usize, big: bool) -> usize {
    if from == 0 {
        return 0;
    }
    let mut pos = buf.prev_grapheme(from);
    while pos > 0 && buf.char_at(pos).is_some_and(char::is_whitespace) {
        if is_empty_line_at(buf, pos) {
            return pos;
        }
        pos = buf.prev_grapheme(pos);
    }
    let Some(cls) = buf
        .char_at(pos)
        .map(|c| char_class(c, big))
        .filter(|&c| c != 0)
    else {
        return 0;
    };
    while pos > 0 {
        let prev = buf.prev_grapheme(pos);
        if buf.char_at(prev).is_some_and(|c| char_class(c, big) == cls) {
            pos = prev;
        } else {
            break;
        }
    }
    pos
}

fn word_end(buf: &Buffer, from: usize, big: bool) -> usize {
    let limit = effective_end(buf);
    let max_pos = last_grapheme(buf, buf.line_count().saturating_sub(1));
    if limit == 0 || from >= max_pos {
        return max_pos;
    }
    let mut pos = buf.next_grapheme(from);
    while pos < limit && buf.char_at(pos).is_some_and(char::is_whitespace) {
        pos = buf.next_grapheme(pos);
    }
    if pos >= limit {
        return max_pos;
    }
    let cls = buf.char_at(pos).map_or(0, |c| char_class(c, big));
    loop {
        let next = buf.next_grapheme(pos);
        if next < limit && buf.char_at(next).is_some_and(|c| char_class(c, big) == cls) {
            pos = next;
        } else {
            return pos;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use datapack::guard::App;

    use crate::Message;
    use crate::editor::Buffer;
    use crate::state::{Focus, State};
    use crate::update::update;
    use crate::vim::keys;

    fn run(text: &str, cursor: usize, seq: &str) -> usize {
        let mut s = State::new(vec![], App::Studio);
        s.focus = Focus::Editor;
        s.editor.current_mut().buffer = Buffer::from_text(text);
        s.editor.current_mut().buffer.set_cursor(cursor, None);
        let now = Instant::now();
        for k in keys::parse(seq).expect("valid keys") {
            let _ = update(&mut s, Message::Key(k), now);
        }
        s.editor.current().buffer.cursor()
    }

    #[test]
    fn count_zero_is_line_start() {
        assert_eq!(run("0123456789abcdef", 7, "0"), 0);
        assert_eq!(run("0123456789abcdef", 0, "10l"), 10);
        assert_eq!(run("a\nb\nc", 4, "gg"), 0);
        assert_eq!(run("a\nb\nc", 0, "2gg"), 2);
        assert_eq!(run("abcd\nx\nabcd", 2, "jj"), 9);
        assert_eq!(run("foo.bar baz", 10, "2B"), 0);
        assert_eq!(run("foo.bar baz", 0, "E"), 6);
        assert_eq!(run("abcde", 0, "3<Esc>l"), 1);
    }
}
