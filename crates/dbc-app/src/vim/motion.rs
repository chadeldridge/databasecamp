//! Pure Vim cursor, line, and word motions over a read-only [`Buffer`].

use crate::editor::Buffer;
use crate::vim::search::{self, SearchState};

/// Kind of character-find motion recorded for `;` and `,` repetition.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FindKind {
    /// Forward onto match (`f`).
    Fwd,
    /// Backward onto match (`F`).
    Back,
    /// Forward up to one grapheme before match (`t`).
    TillFwd,
    /// Backward up to one grapheme after match (`T`).
    TillBack,
}

impl FindKind {
    /// Returns the reversed direction of this find kind (used by `,`).
    #[must_use]
    pub const fn reverse(self) -> Self {
        match self {
            Self::Fwd => Self::Back,
            Self::Back => Self::Fwd,
            Self::TillFwd => Self::TillBack,
            Self::TillBack => Self::TillFwd,
        }
    }
}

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
    /// Find `char` forward on the current line (`f`).
    FindFwd(char),
    /// Find `char` backward on the current line (`F`).
    FindBack(char),
    /// Move before `char` forward on the current line (`t`).
    TillFwd(char),
    /// Move after `char` backward on the current line (`T`).
    TillBack(char),
    /// Repeat the last character find in the same direction (`;`).
    RepeatFind,
    /// Repeat the last character find in the opposite direction (`,`).
    RepeatFindRev,
    /// Jump to the matching bracket pair (`%`).
    MatchPair,
    /// Move forward to the next empty line (`}`).
    ParagraphFwd,
    /// Move backward to the previous empty line (`{`).
    ParagraphBack,
    /// Repeat the last literal search in its original direction (`n` or `/<CR>`).
    SearchNext,
    /// Repeat the last literal search in the opposite direction (`N` or `?<CR>`).
    SearchPrev,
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
        Motion::FindFwd(ch) => return apply_find(FindKind::Fwd, ch, buf, from, n, false),
        Motion::FindBack(ch) => return apply_find(FindKind::Back, ch, buf, from, n, false),
        Motion::TillFwd(ch) => return apply_find(FindKind::TillFwd, ch, buf, from, n, false),
        Motion::TillBack(ch) => return apply_find(FindKind::TillBack, ch, buf, from, n, false),
        Motion::RepeatFind | Motion::RepeatFindRev | Motion::SearchNext | Motion::SearchPrev => {
            return None;
        }
        Motion::MatchPair => return match_pair(buf, from),
        Motion::ParagraphFwd => plain(
            repeat(from, n, |p| paragraph_fwd(buf, p)),
            MotionKind::Exclusive,
        ),
        Motion::ParagraphBack => plain(
            repeat(from, n, |p| paragraph_back(buf, p)),
            MotionKind::Exclusive,
        ),
    };
    Some(target)
}

/// Applies a character-find motion on the current line.
///
/// When `skip_adjacent` is `true` (used for `;`/`,` repeats), `t`/`T` skip an immediate
/// adjacent match so repetition advances instead of stalling on the current position.
#[must_use]
pub fn apply_find(
    kind: FindKind,
    ch: char,
    buf: &Buffer,
    from: usize,
    count: usize,
    skip_adjacent: bool,
) -> Option<Target> {
    let from = from.min(buf.len_chars());
    let n = count.max(1);
    let line = buf.char_to_line(from);
    let line_start = buf.line_to_char(line);
    let line_end = line_start + buf.line_len(line);
    match kind {
        FindKind::Fwd | FindKind::TillFwd => {
            let till = kind == FindKind::TillFwd;
            let mut pos = buf.next_grapheme(from);
            if till && skip_adjacent && pos < line_end && buf.char_at(pos) == Some(ch) {
                pos = buf.next_grapheme(pos);
            }
            let mut found = 0;
            while pos < line_end {
                if buf.char_at(pos) == Some(ch) {
                    found += 1;
                    if found == n {
                        let cursor = if till { buf.prev_grapheme(pos) } else { pos };
                        return Some(plain(cursor, MotionKind::Inclusive));
                    }
                }
                pos = buf.next_grapheme(pos);
            }
            None
        }
        FindKind::Back | FindKind::TillBack => {
            let till = kind == FindKind::TillBack;
            let mut pos = from;
            if till && skip_adjacent && pos > line_start {
                let prev = buf.prev_grapheme(pos);
                if buf.char_at(prev) == Some(ch) {
                    pos = prev;
                }
            }
            let mut found = 0;
            while pos > line_start {
                pos = buf.prev_grapheme(pos);
                if buf.char_at(pos) == Some(ch) {
                    found += 1;
                    if found == n {
                        let cursor = if till { buf.next_grapheme(pos) } else { pos };
                        return Some(plain(cursor, MotionKind::Exclusive));
                    }
                }
            }
            None
        }
    }
}

/// Applies a literal search `count` times starting at `from`.
///
/// Returns `(Target, wrapped)` with [`MotionKind::Exclusive`] for operator ranges, or `None`
/// when the pattern is empty or not found.
#[must_use]
pub fn apply_search(
    buf: &Buffer,
    from: usize,
    state: &SearchState,
    count: usize,
) -> Option<(Target, bool)> {
    let n = count.max(1);
    let mut pos = from.min(buf.len_chars());
    let mut wrapped = false;
    for _ in 0..n {
        let (next, w) = search::find(buf, pos, state)?;
        wrapped |= w;
        pos = next;
    }
    Some((plain(pos, MotionKind::Exclusive), wrapped))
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

/// Clamps `pos` to a valid Normal-mode grapheme position on `line`.
pub(crate) fn clamp_normal_cursor(buf: &Buffer, line: usize, pos: usize) -> usize {
    pos.clamp(buf.line_to_char(line), last_grapheme(buf, line))
}

/// Returns the character offset of the first non-blank on `line` (clamped for Normal mode).
pub(crate) fn first_non_blank_offset(buf: &Buffer, line: usize) -> usize {
    first_non_blank(buf, line) - buf.line_to_char(line)
}

/// Computes the operator target for `w`/`W` (`for_change = true` acts like `ce`/`cE` on non-blank).
pub(crate) fn word_op_target(
    buf: &Buffer,
    from: usize,
    count: usize,
    big: bool,
    for_change: bool,
) -> Target {
    let (mut pos, n) = (from.min(buf.len_chars()), count.max(1));
    if for_change
        && let Some(ch) = buf.char_at(pos)
        && !ch.is_whitespace()
    {
        let (limit, cls) = (effective_end(buf), char_class(ch, big));
        while let next = buf.next_grapheme(pos)
            && next < limit
            && buf.char_at(next).is_some_and(|c| char_class(c, big) == cls)
        {
            pos = next;
        }
        return plain(
            repeat(pos, n - 1, |p| word_end(buf, p, big)),
            MotionKind::Inclusive,
        );
    }
    pos = repeat(pos, n - 1, |p| word_fwd(buf, p, big));
    let line = buf.char_to_line(pos);
    let line_end = buf.line_to_char(line) + buf.line_len(line);
    let cls = buf.char_at(pos).map_or(0, |c| char_class(c, big));
    while cls != 0 && pos < line_end && buf.char_at(pos).is_some_and(|c| char_class(c, big) == cls)
    {
        pos = buf.next_grapheme(pos);
    }
    while pos < line_end && buf.char_at(pos).is_some_and(|c| matches!(c, ' ' | '\t')) {
        pos = buf.next_grapheme(pos);
    }
    plain(pos, MotionKind::Exclusive)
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

pub(crate) fn first_non_blank(buf: &Buffer, line: usize) -> usize {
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

const fn bracket_pair(c: char) -> Option<(char, bool)> {
    match c {
        '(' => Some((')', true)),
        '[' => Some((']', true)),
        '{' => Some(('}', true)),
        ')' => Some(('(', false)),
        ']' => Some(('[', false)),
        '}' => Some(('{', false)),
        _ => None,
    }
}

fn match_pair(buf: &Buffer, from: usize) -> Option<Target> {
    let line = buf.char_to_line(from);
    let line_end = buf.line_to_char(line) + buf.line_len(line);
    let (start, open, close, fwd) = (from..line_end).find_map(|p| {
        let ch = buf.char_at(p)?;
        let (other, fwd) = bracket_pair(ch)?;
        Some((p, ch, other, fwd))
    })?;
    let mut depth = 1usize;
    if fwd {
        for i in (start + 1)..buf.len_chars() {
            let c = buf.char_at(i)?;
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(plain(i, MotionKind::Inclusive));
                }
            }
        }
    } else {
        for i in (0..start).rev() {
            let c = buf.char_at(i)?;
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(plain(i, MotionKind::Inclusive));
                }
            }
        }
    }
    None
}

fn paragraph_fwd(buf: &Buffer, from: usize) -> usize {
    let max_line = buf.line_count().saturating_sub(1);
    let mut line = buf.char_to_line(from);
    while line < max_line && buf.line_len(line) == 0 {
        line += 1;
    }
    while line < max_line && buf.line_len(line) != 0 {
        line += 1;
    }
    if buf.line_len(line) == 0 {
        buf.line_to_char(line)
    } else {
        last_grapheme(buf, line)
    }
}

fn paragraph_back(buf: &Buffer, from: usize) -> usize {
    let mut line = buf.char_to_line(from);
    if line == 0 {
        return 0;
    }
    if buf.line_len(line) == 0 {
        while line > 0 && buf.line_len(line) == 0 {
            line -= 1;
        }
    } else {
        line -= 1;
        if buf.line_len(line) == 0 {
            return buf.line_to_char(line);
        }
    }
    while line > 0 && buf.line_len(line) != 0 {
        line -= 1;
    }
    buf.line_to_char(line)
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
