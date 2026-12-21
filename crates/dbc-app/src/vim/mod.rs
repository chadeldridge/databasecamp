//! Pure Vim modal editing state machine shared across all DataBaseCamp front ends.

pub mod keys;
pub mod motion;
pub mod operator;
pub mod options;
pub mod registers;
pub mod search;
pub mod textobj;
pub mod visual;

use std::ops::RangeInclusive;

pub use motion::{FindKind, Motion, MotionKind, Target};
pub use operator::{OpRange, Operator};
pub use options::{ClipboardPolicy, VimOptions};
pub use registers::{Register, RegisterKind, Registers};
pub use search::{SearchDir, SearchState};
pub use textobj::TextObject;

use crate::editor::{Buffer, Edit, EditorMsg};
use crate::input::{Key, KeyCode};
use crate::message::{Message, PasteSpec};

pub(crate) const TAB_SPACES: &str = "    ";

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
    Replace,
    TextObj(bool),
    Register,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct PendingOp {
    op: Operator,
    op_count: Option<usize>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct SearchInput {
    dir: SearchDir,
    pattern: String,
    saved_cursor: usize,
    count: Option<usize>,
}

/// Recorded key sequence and optional count for the `.` dot-repeat command.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RecordedChange {
    keys: Vec<Key>,
    count: Option<usize>,
}

/// Mutable state for the pure Vim editing state machine.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VimState {
    mode: VimMode,
    count: Option<usize>,
    prefix: PendingPrefix,
    pending_op: Option<PendingOp>,
    register: Option<char>,
    last_find: Option<(FindKind, char)>,
    registers: Registers,
    last_search: Option<SearchState>,
    search_highlighted: bool,
    search_input: Option<SearchInput>,
    last_change: Option<RecordedChange>,
    recording: Option<RecordedChange>,
    replaying: bool,
    visual_anchor: Option<usize>,
    visual_dollar: bool,
    last_visual_lines: Option<RangeInclusive<usize>>,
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
            pending_op: None,
            register: None,
            last_find: None,
            registers: Registers::new(),
            last_search: None,
            search_highlighted: false,
            search_input: None,
            last_change: None,
            recording: None,
            replaying: false,
            visual_anchor: None,
            visual_dollar: false,
            last_visual_lines: None,
        }
    }

    /// Returns the normalized inclusive line span (`min..=max`) of the most recent Visual selection.
    #[must_use]
    pub fn last_visual_lines(&self) -> Option<RangeInclusive<usize>> {
        self.last_visual_lines.clone()
    }

    /// Marks whether the engine is currently replaying keys from [`Message::ReplayVimKeys`].
    ///
    /// While `replaying` is `true`, handled keys do not overwrite the recorded change for `.`.
    pub const fn set_replaying(&mut self, replaying: bool) {
        self.replaying = replaying;
    }

    pub(crate) const fn is_idle_normal(&self) -> bool {
        self.is_idle_normal_ignoring_count() && self.count.is_none()
    }

    const fn is_idle_normal_ignoring_count(&self) -> bool {
        matches!(self.mode, VimMode::Normal)
            && matches!(self.prefix, PendingPrefix::None)
            && self.pending_op.is_none()
            && self.register.is_none()
            && self.search_input.is_none()
    }

    fn commit_recording(&mut self) {
        if !self.replaying
            && let Some(rec) = self.recording.take()
        {
            self.last_change = Some(rec);
        }
    }

    /// Returns the most recent character-find motion, if any.
    #[must_use]
    pub const fn last_find(&self) -> Option<(FindKind, char)> {
        self.last_find
    }

    /// Returns the active highlighted search state, or `None` if no search is highlighted.
    #[must_use]
    pub const fn search(&self) -> Option<&SearchState> {
        if self.search_highlighted {
            self.last_search.as_ref()
        } else {
            None
        }
    }

    /// Returns the most recently committed search state, even if highlighting was cleared.
    #[must_use]
    pub const fn last_search(&self) -> Option<&SearchState> {
        self.last_search.as_ref()
    }

    /// Clears active search highlighting while preserving [`Self::last_search`] for `n`/`N`.
    pub const fn clear_search_highlight(&mut self) {
        self.search_highlighted = false;
    }

    /// Returns the active search prompt direction and typed pattern while searching.
    #[must_use]
    pub fn search_prompt(&self) -> Option<(SearchDir, &str)> {
        self.search_input
            .as_ref()
            .map(|input| (input.dir, input.pattern.as_str()))
    }

    /// Returns `true` when an interactive search prompt is currently open.
    #[must_use]
    pub const fn is_searching(&self) -> bool {
        self.search_input.is_some()
    }

    pub(crate) fn begin_search(&mut self, dir: SearchDir, saved_cursor: usize) {
        self.search_input = Some(SearchInput {
            dir,
            pattern: String::new(),
            saved_cursor,
            count: self.count.take(),
        });
    }

    /// Returns a shared reference to the Vim register bank.
    #[must_use]
    pub const fn registers(&self) -> &Registers {
        &self.registers
    }

    /// Returns a mutable reference to the Vim register bank.
    pub const fn registers_mut(&mut self) -> &mut Registers {
        &mut self.registers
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

    /// Exits Insert, Replace, or active search prompt back to Normal, returning
    /// [`EditorMsg::EndUndoGroup`] when an insert-session undo group was open or a cursor
    /// restoration when cancelling an in-progress search prompt.
    pub fn leave_insert(&mut self) -> Option<Message> {
        self.count = None;
        self.prefix = PendingPrefix::None;
        self.pending_op = None;
        self.register = None;
        self.recording = None;
        if let Some(input) = self.search_input.take() {
            self.mode = VimMode::Normal;
            return Some(move_to(input.saved_cursor));
        }
        if matches!(self.mode, VimMode::Insert | VimMode::Replace) {
            self.mode = VimMode::Normal;
            Some(Message::Editor(EditorMsg::EndUndoGroup))
        } else if matches!(self.mode, VimMode::Visual(_)) {
            self.visual_anchor = None;
            self.visual_dollar = false;
            self.mode = VimMode::Normal;
            Some(visual::clear_selection())
        } else {
            if self.mode == VimMode::OperatorPending {
                self.mode = VimMode::Normal;
            }
            None
        }
    }

    fn clear_pending(&mut self) {
        self.count = None;
        self.prefix = PendingPrefix::None;
        self.pending_op = None;
        self.register = None;
        self.search_input = None;
    }
}

/// Generates editor messages to paste `reg` into `buf` (used by clipboard paste replies).
#[must_use]
pub fn apply_put_register(
    buf: &Buffer,
    reg: &Register,
    before: bool,
    count: usize,
) -> Vec<Message> {
    operator::apply_put(buf, reg, count, before)
}

/// Processes a single normalized `key` against the read-only `buf`, updating `vim` and
/// returning the resulting [`VimOutcome`].
#[must_use]
pub fn handle(vim: &mut VimState, buf: &Buffer, key: Key, opts: &VimOptions) -> VimOutcome {
    let key = Key::new(key.code, key.mods);
    if is_global_chord(key) {
        if !vim.replaying && !matches!(vim.mode, VimMode::Insert | VimMode::Replace) {
            vim.recording = None;
        }
        return VimOutcome::Unhandled;
    }
    record_key(vim, key);
    let msgs = if vim.search_input.is_some() {
        handle_search_input(vim, buf, key, *opts)
    } else {
        match vim.mode {
            VimMode::Normal | VimMode::OperatorPending | VimMode::Visual(_) => {
                handle_normal(vim, buf, key, *opts)
            }
            VimMode::Insert => handle_insert(vim, buf, key, false),
            VimMode::Replace => handle_insert(vim, buf, key, true),
        }
    };
    if !vim.replaying && vim.is_idle_normal() {
        vim.recording = None;
    }
    VimOutcome::Handled(msgs)
}

const fn is_count_digit(code: KeyCode, has_count: bool) -> bool {
    matches!(code, KeyCode::Char('1'..='9')) || (has_count && matches!(code, KeyCode::Char('0')))
}

fn record_key(vim: &mut VimState, key: Key) {
    if vim.replaying || matches!(vim.mode, VimMode::Visual(_)) {
        return;
    }
    let in_count_slot = vim.search_input.is_none()
        && vim.prefix == PendingPrefix::None
        && matches!(vim.mode, VimMode::Normal | VimMode::OperatorPending)
        && !key.mods.ctrl
        && is_count_digit(key.code, vim.count.is_some());
    if in_count_slot {
        return;
    }
    if vim.is_idle_normal_ignoring_count() {
        vim.recording = Some(RecordedChange {
            keys: vec![key],
            count: vim.count,
        });
    } else if let Some(ref mut rec) = vim.recording {
        rec.keys.push(key);
    }
}

pub(crate) const fn is_global_chord(key: Key) -> bool {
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

fn handle_ctrl(vim: &mut VimState, buf: &Buffer, code: KeyCode) -> Vec<Message> {
    if let VimMode::Visual(kind) = vim.mode {
        vim.count = None;
        vim.prefix = PendingPrefix::None;
        return if code == KeyCode::Char('v') {
            toggle_visual_kind(vim, buf, kind, VisualKind::Block)
        } else {
            Vec::new()
        };
    }
    let count = vim.count.take().unwrap_or(1).max(1);
    let busy = vim.pending_op.is_some() || vim.prefix != PendingPrefix::None;
    let _ = cancel_op(vim);
    if !busy && code == KeyCode::Char('r') {
        vec![Message::Editor(EditorMsg::Redo(count))]
    } else if !busy && code == KeyCode::Char('v') {
        enter_visual(vim, buf, VisualKind::Block)
    } else {
        Vec::new()
    }
}

fn handle_normal(vim: &mut VimState, buf: &Buffer, key: Key, opts: VimOptions) -> Vec<Message> {
    if key.mods.ctrl {
        return handle_ctrl(vim, buf, key.code);
    }
    if vim.prefix != PendingPrefix::None {
        return handle_pending_prefix(vim, buf, key.code);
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
            return finish_motion(vim, buf, Motion::LineStart);
        }
        KeyCode::Char('g') => {
            vim.prefix = PendingPrefix::G;
            return Vec::new();
        }
        KeyCode::Char('f') => return set_find_prefix(vim, FindKind::Fwd),
        KeyCode::Char('F') => return set_find_prefix(vim, FindKind::Back),
        KeyCode::Char('t') => return set_find_prefix(vim, FindKind::TillFwd),
        KeyCode::Char('T') => return set_find_prefix(vim, FindKind::TillBack),
        KeyCode::Char('i' | 'a')
            if vim.pending_op.is_some() || matches!(vim.mode, VimMode::Visual(_)) =>
        {
            vim.prefix = PendingPrefix::TextObj(key.code == KeyCode::Char('a'));
            return Vec::new();
        }
        KeyCode::Char('"') => {
            vim.prefix = PendingPrefix::Register;
            return Vec::new();
        }
        KeyCode::Esc => {
            return if matches!(vim.mode, VimMode::Visual(_)) {
                exit_visual(vim, buf)
            } else {
                cancel_op(vim)
            };
        }
        _ => {}
    }
    if let Some(op) =
        operator_for_key(key.code).or_else(|| doubled_case_op(vim.pending_op, key.code))
    {
        return handle_op_key(vim, buf, op);
    }
    match key.code {
        KeyCode::Char(';' | ',') => {
            let Some((k, ch)) = vim.last_find else {
                return abort_pending(vim);
            };
            let kind = if key.code == KeyCode::Char(',') {
                k.reverse()
            } else {
                k
            };
            finish_find(vim, buf, kind, ch, true)
        }
        KeyCode::Char('/') => {
            vim.begin_search(SearchDir::Forward, buf.cursor());
            Vec::new()
        }
        KeyCode::Char('?') => {
            vim.begin_search(SearchDir::Backward, buf.cursor());
            Vec::new()
        }
        KeyCode::Char('n') => repeat_search(vim, buf, false),
        KeyCode::Char('N') => repeat_search(vim, buf, true),
        KeyCode::Char('*') => search_word(vim, buf, SearchDir::Forward, opts),
        KeyCode::Char('#') => search_word(vim, buf, SearchDir::Backward, opts),
        code => {
            if let Some(m) = normal_motion(code) {
                finish_motion(vim, buf, m)
            } else if let VimMode::Visual(kind) = vim.mode {
                handle_visual_action(vim, buf, kind, code)
            } else if vim.pending_op.is_some() {
                cancel_op(vim)
            } else {
                handle_normal_mode_entry(vim, buf, code, opts)
            }
        }
    }
}

fn handle_pending_prefix(vim: &mut VimState, buf: &Buffer, code: KeyCode) -> Vec<Message> {
    let prefix = std::mem::replace(&mut vim.prefix, PendingPrefix::None);
    match prefix {
        PendingPrefix::G => match code {
            KeyCode::Char('g') => finish_motion(vim, buf, Motion::FileStart),
            KeyCode::Char('U') => handle_op_key(vim, buf, Operator::Upper),
            KeyCode::Char('u') => handle_op_key(vim, buf, Operator::Lower),
            _ => abort_pending(vim),
        },
        PendingPrefix::Find(kind) => match code {
            KeyCode::Char(ch) if !ch.is_control() => {
                vim.last_find = Some((kind, ch));
                finish_find(vim, buf, kind, ch, false)
            }
            _ => abort_pending(vim),
        },
        PendingPrefix::Replace => {
            let count = vim.count.take().unwrap_or(0);
            match code {
                KeyCode::Char(ch) if !ch.is_control() => {
                    if let VimMode::Visual(kind) = vim.mode {
                        finish_visual_with(vim, buf, kind, |sel| {
                            visual::apply_replace(buf, sel, ch)
                        })
                    } else if let Some(msgs) = operator::apply_replace(buf, count, ch) {
                        vim.commit_recording();
                        msgs
                    } else {
                        Vec::new()
                    }
                }
                _ => Vec::new(),
            }
        }
        PendingPrefix::TextObj(around) => {
            if let Some(obj) = textobj_for_key(code, around) {
                finish_textobj(vim, buf, obj)
            } else {
                abort_pending(vim)
            }
        }
        PendingPrefix::Register => match code {
            KeyCode::Char(ch @ ('a'..='z' | 'A'..='Z' | '+' | '"')) => {
                vim.register = Some(ch);
                Vec::new()
            }
            _ => abort_pending(vim),
        },
        PendingPrefix::None => Vec::new(),
    }
}

fn handle_op_key(vim: &mut VimState, buf: &Buffer, op: Operator) -> Vec<Message> {
    if let VimMode::Visual(kind) = vim.mode {
        return finish_visual_op(vim, buf, kind, op);
    }
    match vim.pending_op {
        Some(p) if p.op == op => {
            let count = combine_opt_counts(p.op_count, vim.count.take());
            let n = count.unwrap_or(1).max(1);
            let line = buf.char_to_line(buf.cursor());
            finish_op(
                vim,
                op,
                Some(operator::line_range(buf, line, line.saturating_add(n - 1))),
                count,
                buf,
            )
        }
        Some(_) => cancel_op(vim),
        None => {
            vim.pending_op = Some(PendingOp {
                op,
                op_count: vim.count.take(),
            });
            vim.mode = VimMode::OperatorPending;
            Vec::new()
        }
    }
}

fn set_find_prefix(vim: &mut VimState, kind: FindKind) -> Vec<Message> {
    vim.prefix = PendingPrefix::Find(kind);
    Vec::new()
}

const fn operator_for_key(code: KeyCode) -> Option<Operator> {
    match code {
        KeyCode::Char('d') => Some(Operator::Delete),
        KeyCode::Char('c') => Some(Operator::Change),
        KeyCode::Char('y') => Some(Operator::Yank),
        KeyCode::Char('>') => Some(Operator::Indent),
        KeyCode::Char('<') => Some(Operator::Dedent),
        _ => None,
    }
}

const fn doubled_case_op(pending: Option<PendingOp>, code: KeyCode) -> Option<Operator> {
    match (pending, code) {
        (
            Some(PendingOp {
                op: Operator::Upper,
                ..
            }),
            KeyCode::Char('U'),
        ) => Some(Operator::Upper),
        (
            Some(PendingOp {
                op: Operator::Lower,
                ..
            }),
            KeyCode::Char('u'),
        ) => Some(Operator::Lower),
        _ => None,
    }
}

fn combine_opt_counts(op: Option<usize>, mc: Option<usize>) -> Option<usize> {
    op.zip(mc).map(|(a, b)| a.saturating_mul(b)).or(op).or(mc)
}

fn cancel_op(vim: &mut VimState) -> Vec<Message> {
    vim.clear_pending();
    vim.mode = VimMode::Normal;
    Vec::new()
}

fn abort_pending(vim: &mut VimState) -> Vec<Message> {
    if matches!(vim.mode, VimMode::Visual(_)) {
        vim.count = None;
        vim.prefix = PendingPrefix::None;
        vim.register = None;
        Vec::new()
    } else {
        cancel_op(vim)
    }
}

fn finish_motion(vim: &mut VimState, buf: &Buffer, m: Motion) -> Vec<Message> {
    let mc = vim.count.take();
    if let VimMode::Visual(kind) = vim.mode {
        vim.register = None;
        let goal = if kind == VisualKind::Block && vim.visual_dollar {
            Some(usize::MAX)
        } else {
            buf.goal_col()
        };
        let Some(mut t) = motion::apply(m, buf, buf.cursor(), mc.unwrap_or(0), goal) else {
            return Vec::new();
        };
        if kind == VisualKind::Block {
            if m == Motion::LineEnd {
                vim.visual_dollar = true;
                t.desired_col = Some(usize::MAX);
            } else if !matches!(m, Motion::Up | Motion::Down) {
                vim.visual_dollar = false;
            }
        }
        return visual_move(vim, buf, kind, t);
    }
    let Some(p) = vim.pending_op else {
        vim.register = None;
        return apply_motion(buf, m, mc.unwrap_or(0));
    };
    let count = combine_opt_counts(p.op_count, mc);
    let r = operator::motion_target(p.op, m, buf, count.unwrap_or(0))
        .map(|t| operator::range_for(&t, buf.cursor(), buf));
    finish_op(vim, p.op, r, count, buf)
}

fn finish_find(
    vim: &mut VimState,
    buf: &Buffer,
    k: FindKind,
    ch: char,
    skip: bool,
) -> Vec<Message> {
    let mc = vim.count.take();
    if let VimMode::Visual(kind) = vim.mode {
        let Some(t) = motion::apply_find(k, ch, buf, buf.cursor(), mc.unwrap_or(0), skip) else {
            return Vec::new();
        };
        vim.visual_dollar = false;
        return visual_move(vim, buf, kind, t);
    }
    let Some(p) = vim.pending_op else {
        vim.register = None;
        return apply_find_motion(buf, k, ch, mc.unwrap_or(0), skip);
    };
    let count = combine_opt_counts(p.op_count, mc);
    let r = motion::apply_find(k, ch, buf, buf.cursor(), count.unwrap_or(0), skip)
        .map(|t| operator::range_for(&t, buf.cursor(), buf));
    finish_op(vim, p.op, r, count, buf)
}

fn finish_op(
    vim: &mut VimState,
    op: Operator,
    r: Option<OpRange>,
    count: Option<usize>,
    buf: &Buffer,
) -> Vec<Message> {
    let Some(r) = r else { return cancel_op(vim) };
    let reg = vim.register.take().unwrap_or('"');
    vim.clear_pending();
    let (msgs, enter_insert) = operator::apply_op(op, &r, buf, reg);
    if let Some(ref mut rec) = vim.recording {
        rec.count = count;
    }
    if enter_insert {
        vim.mode = VimMode::Insert;
    } else {
        vim.mode = VimMode::Normal;
        if op_is_recorded_change(op, &r) {
            vim.commit_recording();
        }
    }
    msgs
}

const fn op_is_recorded_change(op: Operator, r: &OpRange) -> bool {
    match op {
        Operator::Delete | Operator::Upper | Operator::Lower => r.range.start < r.range.end,
        Operator::Indent | Operator::Dedent => {
            r.range.start < r.range.end || matches!(r.kind, RegisterKind::Linewise)
        }
        Operator::Change | Operator::Yank => false,
    }
}

const fn textobj_for_key(code: KeyCode, around: bool) -> Option<TextObject> {
    match code {
        KeyCode::Char('w') => Some(TextObject::Word { around }),
        KeyCode::Char(ch @ ('"' | '\'')) => Some(TextObject::Quote { ch, around }),
        KeyCode::Char('(' | ')' | 'b') => Some(TextObject::Paren { around }),
        KeyCode::Char('p') => Some(TextObject::Paragraph { around }),
        _ => None,
    }
}

fn finish_textobj(vim: &mut VimState, buf: &Buffer, obj: TextObject) -> Vec<Message> {
    let mc = vim.count.take();
    if let VimMode::Visual(kind) = vim.mode {
        let Some(r) = textobj::select(obj, buf, buf.cursor(), mc.unwrap_or(0)) else {
            return Vec::new();
        };
        if r.range.is_empty() {
            return Vec::new();
        }
        let (anchor, head) = (r.range.start, buf.prev_grapheme(r.range.end));
        vim.visual_anchor = Some(anchor);
        vim.visual_dollar = false;
        return vec![move_to(head), visual::set_selection(anchor, head, kind)];
    }
    let Some(p) = vim.pending_op else {
        return cancel_op(vim);
    };
    let count = combine_opt_counts(p.op_count, mc);
    let Some(r) = textobj::select(obj, buf, buf.cursor(), count.unwrap_or(0)) else {
        return cancel_op(vim);
    };
    let (cur, start) = (buf.cursor(), r.range.start);
    let move_start = start != cur
        && ((p.op == Operator::Change && r.range.is_empty())
            || (p.op == Operator::Yank
                && (!r.range.is_empty() || r.kind == RegisterKind::Linewise)));
    let mut msgs = finish_op(vim, p.op, Some(r), count, buf);
    let moved = msgs
        .iter()
        .any(|m| matches!(m, Message::Editor(EditorMsg::MoveTo { .. })));
    if move_start && !moved {
        msgs.push(move_to(start));
    }
    msgs
}

fn handle_search_input(
    vim: &mut VimState,
    buf: &Buffer,
    key: Key,
    opts: VimOptions,
) -> Vec<Message> {
    if key.mods.ctrl {
        return Vec::new();
    }
    let Some(mut inp) = vim.search_input.take() else {
        return Vec::new();
    };
    match key.code {
        KeyCode::Esc => cancel_search_input(vim, buf, inp.saved_cursor),
        KeyCode::Enter => commit_search(vim, buf, inp, opts),
        KeyCode::Backspace => {
            if inp.pattern.pop().is_none() {
                cancel_search_input(vim, buf, inp.saved_cursor)
            } else {
                preview_search(vim, buf, inp, opts)
            }
        }
        KeyCode::Char(ch) if !ch.is_control() => {
            inp.pattern.push(ch);
            preview_search(vim, buf, inp, opts)
        }
        _ => {
            vim.search_input = Some(inp);
            Vec::new()
        }
    }
}

fn preview_search(
    vim: &mut VimState,
    buf: &Buffer,
    inp: SearchInput,
    opts: VimOptions,
) -> Vec<Message> {
    let mut msgs = if vim.pending_op.is_some() {
        Vec::new()
    } else if inp.pattern.is_empty() {
        restore_cursor(buf, inp.saved_cursor)
    } else {
        let q = literal_query(inp.pattern.clone(), inp.dir, opts);
        motion::apply_search(buf, inp.saved_cursor, &q, inp.count.unwrap_or(0)).map_or_else(
            || restore_cursor(buf, inp.saved_cursor),
            |(t, _)| vec![move_to(t.cursor)],
        )
    };
    if let VimMode::Visual(kind) = vim.mode {
        let head = msgs
            .iter()
            .find_map(|m| match m {
                Message::Editor(EditorMsg::MoveTo { cursor, .. }) => Some(*cursor),
                _ => None,
            })
            .unwrap_or_else(|| buf.cursor());
        let anchor = vim.visual_anchor.unwrap_or(inp.saved_cursor);
        msgs.push(visual::set_selection(anchor, head, kind));
    }
    vim.search_input = Some(inp);
    msgs
}

fn cancel_search_input(vim: &mut VimState, buf: &Buffer, saved: usize) -> Vec<Message> {
    let mut msgs = restore_cursor(buf, saved);
    if let VimMode::Visual(kind) = vim.mode {
        vim.count = None;
        vim.prefix = PendingPrefix::None;
        let anchor = vim.visual_anchor.unwrap_or(saved);
        msgs.push(visual::set_selection(anchor, saved, kind));
    } else {
        let _ = cancel_op(vim);
    }
    msgs
}

fn commit_search(
    vim: &mut VimState,
    buf: &Buffer,
    inp: SearchInput,
    opts: VimOptions,
) -> Vec<Message> {
    let query = if inp.pattern.is_empty() {
        let Some(mut prev) = vim.last_search.clone() else {
            let _ = cancel_op(vim);
            return restore_cursor(buf, inp.saved_cursor);
        };
        prev.dir = inp.dir;
        prev
    } else {
        literal_query(inp.pattern, inp.dir, opts)
    };
    let s = inp.saved_cursor;
    run_search(vim, buf, &query, true, s, s, inp.count)
}

fn repeat_search(vim: &mut VimState, buf: &Buffer, reverse: bool) -> Vec<Message> {
    let mc = vim.count.take();
    let Some(mut q) = vim.last_search.clone() else {
        return cancel_op(vim);
    };
    if reverse {
        q.dir = q.dir.reverse();
    }
    let cur = buf.cursor();
    run_search(vim, buf, &q, false, cur, cur, mc)
}

fn search_word(vim: &mut VimState, buf: &Buffer, dir: SearchDir, opts: VimOptions) -> Vec<Message> {
    let (mc, cur) = (vim.count.take(), buf.cursor());
    let Some((pattern, start)) = search::word_at_or_after(buf, cur) else {
        return cancel_op(vim);
    };
    let q = SearchState {
        pattern,
        dir,
        whole_word: true,
        ignore_case: opts.smartcase_search,
    };
    run_search(vim, buf, &q, true, start, cur, mc)
}

fn run_search(
    vim: &mut VimState,
    buf: &Buffer,
    query: &SearchState,
    save: bool,
    from: usize,
    op_from: usize,
    mc: Option<usize>,
) -> Vec<Message> {
    if save {
        vim.last_search = Some(query.clone());
    }
    vim.search_highlighted = true;
    let count = vim
        .pending_op
        .map_or(mc, |p| combine_opt_counts(p.op_count, mc));
    let Some((target, wrapped)) = motion::apply_search(buf, from, query, count.unwrap_or(0)) else {
        let mut msgs = cancel_search_input(vim, buf, op_from);
        msgs.push(Message::SetStatus(format!(
            "Pattern not found: {}",
            query.pattern
        )));
        return msgs;
    };
    let mut msgs = if let Some(p) = vim.pending_op {
        finish_op(
            vim,
            p.op,
            Some(operator::range_for(&target, op_from, buf)),
            count,
            buf,
        )
    } else if let VimMode::Visual(kind) = vim.mode {
        vim.visual_dollar = false;
        let anchor = vim.visual_anchor.unwrap_or(op_from);
        vec![
            move_to(target.cursor),
            visual::set_selection(anchor, target.cursor, kind),
        ]
    } else {
        vec![move_to(target.cursor)]
    };
    if wrapped {
        msgs.push(Message::SetStatus(
            search::wrap_status(query.dir).to_owned(),
        ));
    }
    msgs
}

fn literal_query(pattern: String, dir: SearchDir, opts: VimOptions) -> SearchState {
    let ignore_case = opts.smartcase_search && !pattern.chars().any(char::is_uppercase);
    SearchState {
        pattern,
        dir,
        whole_word: false,
        ignore_case,
    }
}

fn restore_cursor(buf: &Buffer, saved: usize) -> Vec<Message> {
    (buf.cursor() != saved)
        .then(|| move_to(saved))
        .into_iter()
        .collect()
}

fn handle_normal_mode_entry(
    vim: &mut VimState,
    buf: &Buffer,
    code: KeyCode,
    opts: VimOptions,
) -> Vec<Message> {
    if code == KeyCode::Char('r') {
        vim.register = None;
        vim.prefix = PendingPrefix::Replace;
        return Vec::new();
    }
    let reg = vim.register.take().unwrap_or('"');
    let raw_count = vim.count.take();
    let count = raw_count.unwrap_or(0);
    let cur = buf.cursor();
    let line = buf.char_to_line(cur);
    let line_start = buf.line_to_char(line);
    let line_end = line_start + buf.line_len(line);
    let begin = Message::Editor(EditorMsg::BeginUndoGroup);
    match code {
        KeyCode::Char('x' | 'X') => commit_if_non_empty(
            vim,
            operator::apply_x(buf, count, code == KeyCode::Char('x'), reg),
        ),
        KeyCode::Char('~') => {
            let msgs = operator::apply_tilde(buf, count);
            if cur < line_end {
                vim.commit_recording();
            }
            msgs
        }
        KeyCode::Char('J') => commit_if_non_empty(vim, operator::apply_join(buf, count)),
        KeyCode::Char('p' | 'P') => {
            let before = code == KeyCode::Char('P');
            if reg == '+' || (reg == '"' && opts.use_system_clipboard == ClipboardPolicy::Always) {
                vim.commit_recording();
                return vec![Message::PasteClipboard(PasteSpec {
                    before,
                    count: count.max(1),
                    kind: RegisterKind::Charwise,
                })];
            }
            let msgs = vim
                .registers
                .get(reg)
                .map_or_else(Vec::new, |r| operator::apply_put(buf, r, count, before));
            commit_if_non_empty(vim, msgs)
        }
        KeyCode::Char('.') => replay_last_change(vim, raw_count),
        KeyCode::Char('u') => vec![Message::Editor(EditorMsg::Undo(count.max(1)))],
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
        KeyCode::Char('v') => enter_visual(vim, buf, VisualKind::Char),
        KeyCode::Char('V') => enter_visual(vim, buf, VisualKind::Line),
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

fn commit_if_non_empty(vim: &mut VimState, msgs: Vec<Message>) -> Vec<Message> {
    if !msgs.is_empty() {
        vim.commit_recording();
    }
    msgs
}

fn replay_last_change(vim: &VimState, count: Option<usize>) -> Vec<Message> {
    if vim.replaying {
        return Vec::new();
    }
    let Some(rec) = &vim.last_change else {
        return Vec::new();
    };
    let mut keys = Vec::with_capacity(rec.keys.len() + 4);
    if let Some(n) = count.filter(|&n| n > 0).or(rec.count) {
        for ch in n.to_string().chars() {
            keys.push(Key::plain(KeyCode::Char(ch)));
        }
    }
    keys.extend_from_slice(&rec.keys);
    vec![Message::ReplayVimKeys(keys)]
}

fn enter(vim: &mut VimState, mode: VimMode, msgs: Vec<Message>) -> Vec<Message> {
    vim.mode = mode;
    msgs
}

fn enter_visual(vim: &mut VimState, buf: &Buffer, kind: VisualKind) -> Vec<Message> {
    let cur = buf.cursor();
    vim.clear_pending();
    (
        vim.recording,
        vim.visual_anchor,
        vim.visual_dollar,
        vim.mode,
    ) = (None, Some(cur), false, VimMode::Visual(kind));
    vec![visual::set_selection(cur, cur, kind)]
}

fn exit_visual(vim: &mut VimState, buf: &Buffer) -> Vec<Message> {
    let cur = buf.cursor();
    let _ = take_visual(vim, buf, VisualKind::Char);
    let clamped = motion::clamp_normal_cursor(buf, buf.char_to_line(cur), cur);
    let clear = visual::clear_selection();
    if clamped == cur {
        vec![clear]
    } else {
        vec![clear, move_to(clamped)]
    }
}

fn toggle_visual_kind(
    vim: &mut VimState,
    buf: &Buffer,
    cur_k: VisualKind,
    k: VisualKind,
) -> Vec<Message> {
    if cur_k == k {
        return exit_visual(vim, buf);
    }
    let cur = buf.cursor();
    let anchor = vim.visual_anchor.unwrap_or(cur);
    (vim.count, vim.prefix, vim.visual_dollar, vim.mode) =
        (None, PendingPrefix::None, false, VimMode::Visual(k));
    vec![visual::set_selection(anchor, cur, k)]
}

fn visual_move(vim: &VimState, buf: &Buffer, kind: VisualKind, t: Target) -> Vec<Message> {
    let anchor = vim.visual_anchor.unwrap_or_else(|| buf.cursor());
    let mv = Message::Editor(EditorMsg::MoveTo {
        cursor: t.cursor,
        desired_col: t.desired_col,
    });
    vec![mv, visual::set_selection(anchor, t.cursor, kind)]
}

fn handle_visual_action(
    vim: &mut VimState,
    buf: &Buffer,
    kind: VisualKind,
    code: KeyCode,
) -> Vec<Message> {
    match code {
        KeyCode::Char('r') => {
            vim.prefix = PendingPrefix::Replace;
            Vec::new()
        }
        KeyCode::Char('v') => toggle_visual_kind(vim, buf, kind, VisualKind::Char),
        KeyCode::Char('V') => toggle_visual_kind(vim, buf, kind, VisualKind::Line),
        KeyCode::Char(':') => {
            let mut msgs = exit_visual(vim, buf);
            msgs.push(Message::OpenPalette {
                prefill: ":'<,'>".to_owned(),
            });
            msgs
        }
        KeyCode::Char('x') => finish_visual_op(vim, buf, kind, Operator::Delete),
        KeyCode::Char('~') => finish_visual_with(vim, buf, kind, |sel| {
            visual::apply_transform(buf, sel, |s| {
                s.chars().map(operator::toggle_char_case).collect()
            })
        }),
        KeyCode::Char('J') => {
            finish_visual_with(vim, buf, kind, |sel| visual::apply_join(buf, sel))
        }
        _ => {
            vim.count = None;
            Vec::new()
        }
    }
}

fn take_visual(vim: &mut VimState, buf: &Buffer, kind: VisualKind) -> visual::VisualSel {
    let head = buf.cursor();
    let anchor = vim.visual_anchor.take().unwrap_or(head);
    let dollar = std::mem::take(&mut vim.visual_dollar);
    vim.last_visual_lines = Some(visual::line_span(buf, anchor, head));
    vim.clear_pending();
    vim.mode = VimMode::Normal;
    visual::VisualSel {
        kind,
        anchor,
        head,
        dollar,
    }
}

fn finish_visual_with(
    vim: &mut VimState,
    buf: &Buffer,
    kind: VisualKind,
    f: impl FnOnce(visual::VisualSel) -> Vec<Message>,
) -> Vec<Message> {
    let sel = take_visual(vim, buf, kind);
    let mut msgs = vec![visual::clear_selection()];
    msgs.extend(f(sel));
    msgs
}

fn finish_visual_op(
    vim: &mut VimState,
    buf: &Buffer,
    kind: VisualKind,
    op: Operator,
) -> Vec<Message> {
    let reg = vim.register.take().unwrap_or('"');
    let sel = take_visual(vim, buf, kind);
    let (op_msgs, enter_insert) = visual::apply_operator(op, buf, sel, reg);
    if enter_insert {
        vim.mode = VimMode::Insert;
    }
    let mut msgs = vec![visual::clear_selection()];
    msgs.extend(op_msgs);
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
            vim.commit_recording();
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

pub(crate) const fn move_to(cursor: usize) -> Message {
    Message::Editor(EditorMsg::MoveTo {
        cursor,
        desired_col: None,
    })
}

pub(crate) const fn edit(range: std::ops::Range<usize>, text: String) -> Message {
    Message::Editor(EditorMsg::Edit(Edit { range, text }))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use datapack::guard::App;

    use super::{
        ClipboardPolicy, SearchDir, VimMode, VimOptions, VimOutcome, VimState, VisualKind, handle,
        keys,
    };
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

    fn feed(state: &mut State, seq: &str) {
        let now = Instant::now();
        for k in keys::parse(seq).expect("valid keys") {
            let _ = update(state, Message::Key(k), now);
        }
    }

    #[test]
    fn search_status_highlight_and_non_modal_ctrl_f() {
        fn msg(st: &State) -> Option<&str> {
            st.status.message.as_ref().map(|m| m.text.as_str())
        }
        let cur = |st: &State| st.editor.current().buffer.cursor();
        let mut s = State::new(vec![], App::Studio);
        s.focus = Focus::Editor;
        s.editor.current_mut().buffer = Buffer::from_text("foo bar");
        s.editor.current_mut().buffer.set_cursor(4, None);

        feed(&mut s, "/f");
        assert_eq!(s.vim.search_prompt(), Some((SearchDir::Forward, "f")));
        feed(&mut s, "oo<CR>");
        assert_eq!((s.vim.search_prompt(), cur(&s)), (None, 0));
        assert_eq!(msg(&s), Some("search hit BOTTOM, continuing at TOP"));
        assert!(s.vim.search().is_some());
        s.vim.clear_search_highlight();
        assert!(s.vim.search().is_none() && s.vim.last_search().is_some());

        feed(&mut s, "?bar<CR>");
        assert!(cur(&s) == 4 && s.vim.search().is_some());
        assert_eq!(msg(&s), Some("search hit TOP, continuing at BOTTOM"));

        feed(&mut s, "/zzz<CR>");
        assert_eq!((cur(&s), msg(&s)), (4, Some("Pattern not found: zzz")));
        feed(&mut s, "/a<BS><BS>h");
        assert_eq!(cur(&s), 3);

        s.set_vim_mode(false);
        s.editor.current_mut().buffer = Buffer::from_text("alpha beta alpha");
        feed(&mut s, "<C-f>betx<BS>a");
        assert_eq!(s.vim.search_prompt(), Some((SearchDir::Forward, "beta")));
        feed(&mut s, "<Esc>");
        assert_eq!((s.vim.search_prompt(), cur(&s)), (None, 0));
        feed(&mut s, "<C-f>alpha<CR>");
        assert_eq!(
            (cur(&s), s.vim.search().map(|q| q.pattern.as_str())),
            (11, Some("alpha"))
        );
        feed(&mut s, "<C-f><CR>");
        assert_eq!(
            (cur(&s), msg(&s)),
            (0, Some("search hit BOTTOM, continuing at TOP"))
        );
        feed(&mut s, "Z");
        assert!(s.editor.current().buffer.text().starts_with("Zalpha"));
    }

    #[test]
    fn colon_in_visual_prefills_range() {
        let mut s = State::new(vec![], App::Studio);
        s.focus = Focus::Editor;
        s.editor.current_mut().buffer = Buffer::from_text("l0\nl1\nl2\nl3");
        feed(&mut s, "v2j");
        assert!(
            s.vim.mode() == VimMode::Visual(VisualKind::Char)
                && s.editor.current().buffer.selection().is_some()
        );
        let VimOutcome::Handled(msgs) = handle(
            &mut s.vim,
            &s.editor.current().buffer,
            Key::plain(KeyCode::Char(':')),
            &s.vim_options,
        ) else {
            panic!("expected Handled");
        };
        assert_eq!(
            (s.vim.mode(), s.vim.last_visual_lines()),
            (VimMode::Normal, Some(0..=2))
        );
        assert!(matches!(
            msgs.as_slice(),
            [Message::Editor(EditorMsg::SetSelection(None)), Message::OpenPalette { prefill }]
                if prefill == ":'<,'>"
        ));
        for m in msgs {
            let _ = update(&mut s, m, Instant::now());
        }
        assert!(s.editor.current().buffer.selection().is_none());
        assert_eq!(s.overlay_kind(), crate::state::OverlayKind::Palette);
        feed(&mut s, "<Esc>");
        feed(&mut s, "Vk<Esc>");
        assert_eq!(
            (s.vim.mode(), s.vim.last_visual_lines()),
            (VimMode::Normal, Some(1..=2))
        );
    }
}
