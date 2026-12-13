//! Pure Vim modal editing state machine shared across all DataBaseCamp front ends.

pub mod keys;
pub mod motion;
pub mod options;

pub use motion::{FindKind, Motion, MotionKind, Target};
pub use options::{ClipboardPolicy, VimOptions};

use crate::editor::{Buffer, Edit, EditorMsg};
use crate::input::{Key, KeyCode};
use crate::message::Message;

const TAB_SPACES: &str = "    ";

/// Active Vim mode when modal editing is enabled.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum VimMode {
    /// Normal command mode.
    Normal,
    /// Insert mode.
    Insert,
    /// Visual selection mode.
    Visual(VisualKind),
    /// Replace mode.
    Replace,
    /// Operator-pending mode (after an operator awaiting a motion or text object).
    OperatorPending,
}

/// Visual selection geometry in Vim mode.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum VisualKind {
    /// Character-wise selection.
    Char,
    /// Line-wise selection.
    Line,
    /// Block-wise selection.
    Block,
}

/// Result of passing a key event to [`handle`].
#[derive(Clone, Debug)]
pub enum VimOutcome {
    /// The Vim engine consumed the key and emitted zero or more TEA messages.
    Handled(Vec<Message>),
    /// The key should fall through to the application keymap.
    Unhandled,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PendingPrefix {
    None,
    G,
    Find(FindKind),
}

/// Mutable state for the pure Vim editing state machine.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VimState {
    mode: VimMode,
    count: Option<usize>,
    prefix: PendingPrefix,
    last_find: Option<(FindKind, char)>,
}

impl Default for VimState {
    fn default() -> Self {
        Self::new()
    }
}

impl VimState {
    /// Creates a new [`VimState`] starting in [`VimMode::Normal`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mode: VimMode::Normal,
            count: None,
            prefix: PendingPrefix::None,
            last_find: None,
        }
    }

    /// Returns the most recent character-find motion, if any.
    #[must_use]
    pub const fn last_find(&self) -> Option<(FindKind, char)> {
        self.last_find
    }

    /// Returns the currently active [`VimMode`].
    #[must_use]
    pub const fn mode(&self) -> VimMode {
        self.mode
    }

    /// Returns the status-line label for the active Vim mode.
    #[must_use]
    pub const fn mode_label(&self) -> &'static str {
        match self.mode {
            VimMode::Normal => "NORMAL",
            VimMode::Insert => "INSERT",
            VimMode::Visual(VisualKind::Char) => "VISUAL",
            VimMode::Visual(VisualKind::Line) => "V-LINE",
            VimMode::Visual(VisualKind::Block) => "V-BLOCK",
            VimMode::Replace => "REPLACE",
            VimMode::OperatorPending => "O-PENDING",
        }
    }

    /// Exits Insert or Replace mode back to Normal, returning [`EditorMsg::EndUndoGroup`]
    /// when an insert-session undo group was open.
    pub fn leave_insert(&mut self) -> Option<Message> {
        self.count = None;
        self.prefix = PendingPrefix::None;
        if matches!(self.mode, VimMode::Insert | VimMode::Replace) {
            self.mode = VimMode::Normal;
            Some(Message::Editor(EditorMsg::EndUndoGroup))
        } else {
            None
        }
    }

    fn clear_pending(&mut self) {
        self.count = None;
        self.prefix = PendingPrefix::None;
    }
}

/// Processes a single normalized `key` against the read-only `buf`, updating `vim` and
/// returning the resulting [`VimOutcome`].
#[must_use]
pub fn handle(vim: &mut VimState, buf: &Buffer, key: Key, _opts: &VimOptions) -> VimOutcome {
    let key = Key::new(key.code, key.mods);
    if is_global_chord(key) {
        return VimOutcome::Unhandled;
    }
    let msgs = match vim.mode {
        VimMode::Normal => handle_normal(vim, buf, key),
        VimMode::Insert => handle_insert(vim, buf, key, false),
        VimMode::Replace => handle_insert(vim, buf, key, true),
        VimMode::Visual(_) | VimMode::OperatorPending => Vec::new(),
    };
    VimOutcome::Handled(msgs)
}

const fn is_global_chord(key: Key) -> bool {
    key.mods.alt
        || key.mods.super_
        || matches!(key.code, KeyCode::F(_))
        || (key.mods.ctrl
            && matches!(
                key.code,
                KeyCode::Enter
                    | KeyCode::Tab
                    | KeyCode::BackTab
                    | KeyCode::PageUp
                    | KeyCode::PageDown
                    | KeyCode::Char('t' | 'w' | 'p' | 'q' | 's' | 'o')
            ))
}

fn handle_normal(vim: &mut VimState, buf: &Buffer, key: Key) -> Vec<Message> {
    if key.mods.ctrl {
        vim.clear_pending();
        return Vec::new();
    }
    match vim.prefix {
        PendingPrefix::G => {
            vim.prefix = PendingPrefix::None;
            let count = vim.count.take().unwrap_or(0);
            return if key.code == KeyCode::Char('g') {
                apply_motion(buf, Motion::FileStart, count)
            } else {
                Vec::new()
            };
        }
        PendingPrefix::Find(kind) => {
            vim.prefix = PendingPrefix::None;
            let count = vim.count.take().unwrap_or(0);
            return match key.code {
                KeyCode::Char(ch) if !ch.is_control() => {
                    vim.last_find = Some((kind, ch));
                    apply_find_motion(buf, kind, ch, count, false)
                }
                _ => Vec::new(),
            };
        }
        PendingPrefix::None => {}
    }
    match key.code {
        KeyCode::Char(d @ '1'..='9') => {
            let digit = usize::from(d as u8 - b'0');
            vim.count = Some(
                vim.count
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(digit),
            );
            return Vec::new();
        }
        KeyCode::Char('0') => {
            if let Some(c) = vim.count {
                vim.count = Some(c.saturating_mul(10));
                return Vec::new();
            }
            return apply_motion(buf, Motion::LineStart, 0);
        }
        KeyCode::Char('g') => {
            vim.prefix = PendingPrefix::G;
            return Vec::new();
        }
        KeyCode::Char('f') => return set_find_prefix(vim, FindKind::Fwd),
        KeyCode::Char('F') => return set_find_prefix(vim, FindKind::Back),
        KeyCode::Char('t') => return set_find_prefix(vim, FindKind::TillFwd),
        KeyCode::Char('T') => return set_find_prefix(vim, FindKind::TillBack),
        KeyCode::Esc => {
            vim.clear_pending();
            return Vec::new();
        }
        _ => {}
    }
    let count = vim.count.take().unwrap_or(0);
    match key.code {
        KeyCode::Char(';') => vim.last_find.map_or_else(Vec::new, |(kind, ch)| {
            apply_find_motion(buf, kind, ch, count, true)
        }),
        KeyCode::Char(',') => vim.last_find.map_or_else(Vec::new, |(kind, ch)| {
            apply_find_motion(buf, kind.reverse(), ch, count, true)
        }),
        code => normal_motion(code).map_or_else(
            || handle_normal_mode_entry(vim, buf, code),
            |m| apply_motion(buf, m, count),
        ),
    }
}

fn set_find_prefix(vim: &mut VimState, kind: FindKind) -> Vec<Message> {
    vim.prefix = PendingPrefix::Find(kind);
    Vec::new()
}

fn handle_normal_mode_entry(vim: &mut VimState, buf: &Buffer, code: KeyCode) -> Vec<Message> {
    let cur = buf.cursor();
    let line = buf.char_to_line(cur);
    let line_start = buf.line_to_char(line);
    let line_end = line_start + buf.line_len(line);
    let begin = Message::Editor(EditorMsg::BeginUndoGroup);
    match code {
        KeyCode::Char('i') => enter(vim, VimMode::Insert, vec![begin]),
        KeyCode::Char('a') => {
            let mut msgs = vec![begin];
            if cur < line_end {
                msgs.push(move_to(buf.next_grapheme(cur)));
            }
            enter(vim, VimMode::Insert, msgs)
        }
        KeyCode::Char('A') => enter(vim, VimMode::Insert, vec![begin, move_to(line_end)]),
        KeyCode::Char('I') => {
            let target = first_non_blank(buf, line);
            enter(vim, VimMode::Insert, vec![begin, move_to(target)])
        }
        KeyCode::Char('o') => enter(
            vim,
            VimMode::Insert,
            vec![begin, edit(line_end..line_end, "\n".to_owned())],
        ),
        KeyCode::Char('O') => enter(
            vim,
            VimMode::Insert,
            vec![
                begin,
                edit(line_start..line_start, "\n".to_owned()),
                move_to(line_start),
            ],
        ),
        KeyCode::Char('R') => enter(vim, VimMode::Replace, vec![begin]),
        KeyCode::Char(':') => vec![Message::OpenPalette {
            prefill: ":".to_owned(),
        }],
        _ => Vec::new(),
    }
}

const fn normal_motion(code: KeyCode) -> Option<Motion> {
    match code {
        KeyCode::Char('h') => Some(Motion::Left),
        KeyCode::Char('j') => Some(Motion::Down),
        KeyCode::Char('k') => Some(Motion::Up),
        KeyCode::Char('l') => Some(Motion::Right),
        KeyCode::Char('^') => Some(Motion::FirstNonBlank),
        KeyCode::Char('$') => Some(Motion::LineEnd),
        KeyCode::Char('G') => Some(Motion::FileEnd),
        KeyCode::Char('w') => Some(Motion::WordFwd),
        KeyCode::Char('b') => Some(Motion::WordBack),
        KeyCode::Char('e') => Some(Motion::WordEnd),
        KeyCode::Char('W') => Some(Motion::BigWordFwd),
        KeyCode::Char('B') => Some(Motion::BigWordBack),
        KeyCode::Char('E') => Some(Motion::BigWordEnd),
        KeyCode::Char('%') => Some(Motion::MatchPair),
        KeyCode::Char('}') => Some(Motion::ParagraphFwd),
        KeyCode::Char('{') => Some(Motion::ParagraphBack),
        _ => None,
    }
}

fn apply_motion(buf: &Buffer, m: Motion, count: usize) -> Vec<Message> {
    target_to_msgs(motion::apply(m, buf, buf.cursor(), count, buf.goal_col()))
}

fn apply_find_motion(
    buf: &Buffer,
    kind: FindKind,
    ch: char,
    count: usize,
    skip_adjacent: bool,
) -> Vec<Message> {
    target_to_msgs(motion::apply_find(
        kind,
        ch,
        buf,
        buf.cursor(),
        count,
        skip_adjacent,
    ))
}

fn target_to_msgs(target: Option<Target>) -> Vec<Message> {
    target.map_or_else(Vec::new, |t| {
        vec![Message::Editor(EditorMsg::MoveTo {
            cursor: t.cursor,
            desired_col: t.desired_col,
        })]
    })
}

fn enter(vim: &mut VimState, mode: VimMode, msgs: Vec<Message>) -> Vec<Message> {
    vim.mode = mode;
    msgs
}

fn handle_insert(vim: &mut VimState, buf: &Buffer, key: Key, replace: bool) -> Vec<Message> {
    if key.mods.ctrl {
        return Vec::new();
    }
    let cur = buf.cursor();
    match key.code {
        KeyCode::Esc => {
            vim.mode = VimMode::Normal;
            let line_start = buf.line_to_char(buf.char_to_line(cur));
            let end = Message::Editor(EditorMsg::EndUndoGroup);
            if cur > line_start {
                vec![move_to(buf.prev_grapheme(cur)), end]
            } else {
                vec![end]
            }
        }
        KeyCode::Char(c) if !c.is_control() => {
            let line = buf.char_to_line(cur);
            let line_end = buf.line_to_char(line) + buf.line_len(line);
            let end = if replace && cur < line_end {
                buf.next_grapheme(cur)
            } else {
                cur
            };
            vec![edit(cur..end, c.to_string())]
        }
        KeyCode::Enter => vec![edit(cur..cur, "\n".to_owned())],
        KeyCode::Tab => vec![edit(cur..cur, TAB_SPACES.to_owned())],
        KeyCode::Backspace if cur > 0 => vec![edit(buf.prev_grapheme(cur)..cur, String::new())],
        KeyCode::Delete if cur < buf.len_chars() => {
            vec![edit(cur..buf.next_grapheme(cur), String::new())]
        }
        _ => Vec::new(),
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
        .map_or(start + len, |off| start + off)
}

const fn move_to(cursor: usize) -> Message {
    Message::Editor(EditorMsg::MoveTo {
        cursor,
        desired_col: None,
    })
}

const fn edit(range: std::ops::Range<usize>, text: String) -> Message {
    Message::Editor(EditorMsg::Edit(Edit { range, text }))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use datapack::guard::App;

    use super::{ClipboardPolicy, VimMode, VimOptions, VimOutcome, VimState, VisualKind, handle};
    use crate::editor::{Buffer, EditorMsg, EditorTabsMsg};
    use crate::input::{Key, KeyCode};
    use crate::message::Message;
    use crate::state::{Focus, State};
    use crate::update::update;

    const ALL_MODES: [(VimMode, &str); 7] = [
        (VimMode::Normal, "NORMAL"),
        (VimMode::Insert, "INSERT"),
        (VimMode::Visual(VisualKind::Char), "VISUAL"),
        (VimMode::Visual(VisualKind::Line), "V-LINE"),
        (VimMode::Visual(VisualKind::Block), "V-BLOCK"),
        (VimMode::Replace, "REPLACE"),
        (VimMode::OperatorPending, "O-PENDING"),
    ];

    const GLOBAL_CHORDS: &str = "ctrl-enter ctrl-t ctrl-w ctrl-shift-t ctrl-tab ctrl-shift-tab \
        ctrl-backtab ctrl-pageup ctrl-pagedown ctrl-shift-p ctrl-p ctrl-q ctrl-s ctrl-o";

    #[test]
    fn default_options_match_spec() {
        let opts = VimOptions::default();
        assert_eq!(opts.use_system_clipboard, ClipboardPolicy::OnYank);
        assert!(opts.relative_line_numbers && opts.smartcase_search);
    }

    #[test]
    fn colon_opens_palette() {
        let mut vim = VimState::new();
        let out = handle(
            &mut vim,
            &Buffer::from_text("SELECT 1"),
            Key::plain(KeyCode::Char(':')),
            &VimOptions::default(),
        );
        assert!(matches!(
            out,
            VimOutcome::Handled(ref m) if matches!(m.as_slice(), [Message::OpenPalette { prefill }] if prefill == ":")
        ));
    }

    #[test]
    fn mode_labels() {
        for (mode, label) in ALL_MODES {
            assert_eq!(
                (VimState {
                    mode,
                    ..VimState::new()
                })
                .mode_label(),
                label
            );
        }
    }

    #[test]
    fn vim_on_by_default() {
        let state = State::new(vec![], App::Studio);
        assert!(state.vim_mode() && state.vim_label() == Some("NORMAL"));
    }

    #[test]
    fn vim_off_routes_to_non_modal() {
        let mut state = State::new(vec![], App::Studio);
        state.focus = Focus::Editor;
        state.set_vim_mode(false);
        assert!(!state.vim_mode() && state.vim_label().is_none());
        let _ = update(
            &mut state,
            Message::Key(Key::plain(KeyCode::Char('x'))),
            Instant::now(),
        );
        assert_eq!(state.editor.current().buffer.text(), "x");
    }

    #[test]
    fn global_chords_unhandled_in_every_mode() {
        let extra: Vec<String> = (1..=9)
            .map(|n| format!("alt-{n}"))
            .chain((1..=8).map(|n| format!("f{n}")))
            .collect();
        let (buf, opts) = (Buffer::from_text("abc"), VimOptions::default());
        for (mode, _) in ALL_MODES {
            for spec in GLOBAL_CHORDS
                .split_whitespace()
                .chain(extra.iter().map(String::as_str))
            {
                let mut vim = VimState {
                    mode,
                    ..VimState::new()
                };
                let key = Key::parse(spec).expect("valid chord");
                assert!(
                    matches!(handle(&mut vim, &buf, key, &opts), VimOutcome::Unhandled),
                    "{spec} in {mode:?}"
                );
            }
        }
    }

    fn verify_exit_closes_group(exit: impl FnOnce(&mut State, Instant)) {
        let now = Instant::now();
        let mut state = State::new(vec![], App::Studio);
        state.focus = Focus::Editor;
        state.editor.current_mut().buffer = Buffer::from_text("abc");
        for c in ['i', 'X', 'Y'] {
            let _ = update(&mut state, Message::Key(Key::plain(KeyCode::Char(c))), now);
        }
        assert_eq!(state.vim.mode(), VimMode::Insert);
        exit(&mut state, now);
        assert_eq!(state.vim.mode(), VimMode::Normal);
        let ed = state.editor.current_mut();
        ed.apply(EditorMsg::Insert("Z".to_owned()));
        ed.apply(EditorMsg::Undo(1));
        assert_eq!(ed.buffer.text(), "XYabc");
        ed.apply(EditorMsg::Undo(1));
        assert_eq!(ed.buffer.text(), "abc");
    }

    #[test]
    fn insert_exit_closes_undo_group() {
        verify_exit_closes_group(|s, _| s.set_vim_mode(false));
        verify_exit_closes_group(|s, now| {
            let _ = update(s, Message::Focus(Focus::Grid), now);
        });
        verify_exit_closes_group(|s, now| {
            let _ = update(s, Message::Tabs(EditorTabsMsg::Close), now);
            let _ = update(s, Message::Tabs(EditorTabsMsg::ReopenClosed), now);
        });
    }
}
