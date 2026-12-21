//! Context-aware keymap resolution, provisional command mapping, and non-modal editor keys.

pub mod context;
pub mod keys;

use std::time::Duration;

use datagear::AccessMode;

pub use context::{ContextExpr, parse_context};
pub use keys::{KeymapError, parse_keys};

use crate::editor::{EditorMsg, EditorTabsMsg, Motion};
use crate::grid::GridMotion;
use crate::input::{Key, KeyCode};
use crate::message::{GridMsg, ListMsg, Message, TreeMsg};
use crate::state::{Focus, OverlayKind, RunChoice};
use crate::vim;

/// Duration after which an ambiguous key prefix flushes its fallback command.
pub const KEY_SEQUENCE_TIMEOUT: Duration = Duration::from_millis(500);

const EDITOR_PAGE_LINES: usize = 20;
const GRID_PAGE_ROWS: usize = 20;

/// Active input context evaluated when resolving key bindings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Context {
    /// Currently focused workspace pane.
    pub focus: Focus,
    /// Currently open modal overlay tag.
    pub overlay: OverlayKind,
    /// Active Vim mode (`None` while non-modal editing is active).
    pub vim: Option<vim::VimMode>,
    /// Whether a database session is currently connected.
    pub connected: bool,
}

/// Provisional command identifier replaced by the command registry in Phase 2d.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct CommandId(pub &'static str);

/// Provisional command argument list replaced by structured arguments in Phase 2d.
pub type Args = Vec<String>;

/// Context matcher determining when a [`Binding`] applies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ContextPredicate {
    /// Matches when no overlay is open, regardless of focused pane.
    Global,
    /// Matches when no overlay is open and the given pane is focused.
    Focus(Focus),
    /// Matches when no overlay is open, Vim mode is active, and the given pane is focused.
    FocusVim(Focus),
    /// Matches only while the given modal overlay is open.
    Overlay(OverlayKind),
}

/// A single key sequence bound to a command in a specific context.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Binding {
    /// Key sequence triggering the command.
    pub keys: Vec<Key>,
    /// Context predicate controlling when the binding is active.
    pub context: ContextPredicate,
    /// Target command identifier.
    pub command: CommandId,
    /// Arguments passed to the command.
    pub args: Args,
}

/// Result of resolving a key sequence against a [`Keymap`] in a [`Context`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Resolution {
    /// Unambiguous exact binding match.
    Command(CommandId, Args),
    /// Exact match that is also a strict prefix of a longer binding at equal or higher priority.
    Ambiguous(CommandId, Args),
    /// Strict prefix of at least one longer binding with no exact match yet.
    Pending,
    /// No binding matches or extends the sequence in the current context.
    Unbound,
}

/// Collection of context-scoped key bindings.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Keymap {
    bindings: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Keymap {
    /// Constructs a [`Keymap`] containing the default Phase 2b bindings.
    #[must_use]
    pub fn defaults() -> Self {
        let mut bindings = Vec::new();
        push_defaults(&mut bindings);
        Self { bindings }
    }

    /// Constructs a [`Keymap`] from explicit bindings (useful for custom keymaps and tests).
    #[must_use]
    pub fn from_bindings(bindings: Vec<Binding>) -> Self {
        Self { bindings }
    }

    /// Resolves `keys` in `ctx` with precedence `Overlay > Focus > Global`.
    ///
    /// While an overlay is open (`ctx.overlay != OverlayKind::None`), only matching overlay
    /// bindings are considered.
    #[must_use]
    pub fn resolve(&self, ctx: &Context, keys: &[Key]) -> Resolution {
        if keys.is_empty() {
            return Resolution::Unbound;
        }
        let mut best_exact: Option<(u8, &Binding)> = None;
        let mut max_prefix_prio: Option<u8> = None;

        for b in &self.bindings {
            let Some(prio) = predicate_priority(b.context, *ctx) else {
                continue;
            };
            if keys_starts_with(&b.keys, keys) {
                if b.keys.len() == keys.len() {
                    if best_exact.is_none_or(|(best_prio, _)| prio >= best_prio) {
                        best_exact = Some((prio, b));
                    }
                } else {
                    max_prefix_prio = Some(max_prefix_prio.map_or(prio, |p| p.max(prio)));
                }
            }
        }

        match best_exact {
            Some((exact_prio, b)) if max_prefix_prio.is_some_and(|p| p >= exact_prio) => {
                Resolution::Ambiguous(b.command, b.args.clone())
            }
            Some((_, b)) => Resolution::Command(b.command, b.args.clone()),
            None if max_prefix_prio.is_some() => Resolution::Pending,
            None => Resolution::Unbound,
        }
    }
}

/// Maps a provisional [`CommandId`] and arguments to a TEA [`Message`].
#[must_use]
#[allow(clippy::ptr_arg)]
pub fn default_message(id: &CommandId, args: &Args) -> Option<Message> {
    use EditorTabsMsg as T;
    use Message as M;
    match (id.0, args.first().map(String::as_str)) {
        ("run", _) => Some(M::Run),
        ("run-at-cursor", _) => Some(M::RunAtCursor),
        ("run-selection", _) => Some(M::RunSelection),
        ("cancel", _) => Some(M::Cancel),
        ("focus", Some("connections")) => Some(M::Focus(Focus::Connections)),
        ("focus", Some("schema")) => Some(M::Focus(Focus::Schema)),
        ("focus", Some("editor")) => Some(M::Focus(Focus::Editor)),
        ("focus", Some("grid")) => Some(M::Focus(Focus::Grid)),
        ("mode", Some("view")) => Some(M::RequestMode(AccessMode::View)),
        ("mode", Some("edit")) => Some(M::RequestMode(AccessMode::Edit)),
        ("mode", Some("manage")) => Some(M::RequestMode(AccessMode::Manage)),
        ("mode", Some("admin")) => Some(M::RequestMode(AccessMode::Admin)),
        ("disconnect", _) => Some(M::Disconnect),
        ("quit", _) => Some(M::Quit),
        ("new-tab", _) => Some(M::Tabs(T::New)),
        ("close-tab", _) => Some(M::Tabs(T::Close)),
        ("reopen-tab", _) => Some(M::Tabs(T::ReopenClosed)),
        ("next-tab", _) => Some(M::Tabs(T::Next)),
        ("prev-tab", _) => Some(M::Tabs(T::Prev)),
        ("select-tab", Some(s)) => Some(M::Tabs(T::Select(s.parse().ok()?))),
        ("select-last-tab", _) => Some(M::Tabs(T::SelectLast)),
        ("list-move", Some(s)) => Some(M::Connections(ListMsg::Move(s.parse().ok()?))),
        ("list-first", _) => Some(M::Connections(ListMsg::First)),
        ("list-last", _) => Some(M::Connections(ListMsg::Last)),
        ("list-half-page-down", _) => Some(M::Connections(ListMsg::HalfPageDown)),
        ("list-half-page-up", _) => Some(M::Connections(ListMsg::HalfPageUp)),
        ("list-activate", _) => Some(M::Connections(ListMsg::Activate)),
        ("tree-move", Some(s)) => Some(M::Schema(TreeMsg::Move(s.parse().ok()?))),
        ("tree-first", _) => Some(M::Schema(TreeMsg::First)),
        ("tree-last", _) => Some(M::Schema(TreeMsg::Last)),
        ("tree-half-page-down", _) => Some(M::Schema(TreeMsg::HalfPageDown)),
        ("tree-half-page-up", _) => Some(M::Schema(TreeMsg::HalfPageUp)),
        ("tree-expand", _) => Some(M::Schema(TreeMsg::Expand)),
        ("tree-collapse", _) => Some(M::Schema(TreeMsg::Collapse)),
        ("tree-toggle", _) => Some(M::Schema(TreeMsg::Toggle)),
        ("reload-schema", _) => Some(M::LoadSchema),
        ("grid-move", Some(dir)) => Some(M::Grid(GridMsg::Move(match dir {
            "up" => GridMotion::Up,
            "down" => GridMotion::Down,
            "left" => GridMotion::Left,
            "right" => GridMotion::Right,
            "page-up" => GridMotion::PageUp(GRID_PAGE_ROWS),
            "page-down" => GridMotion::PageDown(GRID_PAGE_ROWS),
            "half-page-up" => GridMotion::HalfPageUp,
            "half-page-down" => GridMotion::HalfPageDown,
            "first-row" => GridMotion::FirstRow,
            "last-row" => GridMotion::LastRow,
            "first-col" => GridMotion::FirstCol,
            "last-col" => GridMotion::LastCol,
            _ => return None,
        }))),
        ("grid-toggle-visual", _) => Some(M::Grid(GridMsg::ToggleVisual)),
        ("grid-yank", _) => Some(M::Grid(GridMsg::YankCell)),
        ("grid-yank-row", _) => Some(M::Grid(GridMsg::YankRow)),
        ("grid-next-tab", _) => Some(M::Grid(GridMsg::NextTab)),
        ("grid-prev-tab", _) => Some(M::Grid(GridMsg::PrevTab)),
        ("grid-select-tab", Some(s)) => Some(M::Grid(GridMsg::SelectTab(s.parse().ok()?))),
        ("grid-select-last-tab", _) => Some(M::Grid(GridMsg::SelectLastTab)),
        ("confirm-yes", _) => Some(M::ConfirmYes),
        ("confirm-no", _) => Some(M::ConfirmNo),
        ("run-choice-single", _) => Some(M::ConfirmRunChoice(RunChoice::Single)),
        ("run-choice-sequence", _) => Some(M::ConfirmRunChoice(RunChoice::Sequence)),
        _ => None,
    }
}

/// Translates a non-modal editing key into an [`EditorMsg`].
#[must_use]
pub fn editor_key(key: Key) -> Option<EditorMsg> {
    use KeyCode as C;
    use Motion as M;
    let key = Key::new(key.code, key.mods);
    if key.mods.alt || key.mods.super_ {
        return None;
    }
    let motion = match (key.mods.ctrl, key.code) {
        (false, C::Left) => Some(M::Left),
        (false, C::Right) => Some(M::Right),
        (false, C::Up) => Some(M::Up),
        (false, C::Down) => Some(M::Down),
        (true, C::Left) => Some(M::WordLeft),
        (true, C::Right) => Some(M::WordRight),
        (false, C::Home) => Some(M::LineStart),
        (false, C::End) => Some(M::LineEnd),
        (true, C::Home) => Some(M::DocStart),
        (true, C::End) => Some(M::DocEnd),
        (false, C::PageUp) => Some(M::PageUp(EDITOR_PAGE_LINES)),
        (false, C::PageDown) => Some(M::PageDown(EDITOR_PAGE_LINES)),
        _ => None,
    };
    if let Some(motion) = motion {
        return Some(EditorMsg::Move {
            motion,
            extend: key.mods.shift,
        });
    }
    match (key.mods.ctrl, key.mods.shift, key.code) {
        (false, _, C::Char(c)) if !c.is_control() => Some(EditorMsg::Insert(c.to_string())),
        (false, false, C::Enter) => Some(EditorMsg::Newline),
        (false, false, C::Tab) => Some(EditorMsg::Tab),
        (false, false, C::Backspace) => Some(EditorMsg::Backspace),
        (false, false, C::Delete) => Some(EditorMsg::Delete),
        (true, false, C::Char('a')) => Some(EditorMsg::SelectAll),
        (true, false, C::Char('c')) => Some(EditorMsg::Copy),
        (true, false, C::Char('x')) => Some(EditorMsg::Cut),
        (true, false, C::Char('v')) => Some(EditorMsg::Paste),
        (true, false, C::Char('z')) => Some(EditorMsg::Undo(1)),
        (true, false, C::Char('y')) | (true, true, C::Char('z')) => Some(EditorMsg::Redo(1)),
        _ => None,
    }
}

fn predicate_priority(predicate: ContextPredicate, ctx: Context) -> Option<u8> {
    if ctx.overlay != OverlayKind::None {
        return matches!(predicate, ContextPredicate::Overlay(k) if k == ctx.overlay).then_some(3);
    }
    match predicate {
        ContextPredicate::FocusVim(f) if ctx.vim.is_some() && f == ctx.focus => Some(2),
        ContextPredicate::Focus(f) if f == ctx.focus => Some(1),
        ContextPredicate::Global => Some(0),
        ContextPredicate::Overlay(_)
        | ContextPredicate::FocusVim(_)
        | ContextPredicate::Focus(_) => None,
    }
}

fn keys_starts_with(haystack: &[Key], prefix: &[Key]) -> bool {
    haystack.len() >= prefix.len()
        && haystack
            .iter()
            .zip(prefix.iter())
            .all(|(h, p)| Key::new(h.code, h.mods) == Key::new(p.code, p.mods))
}

fn push(b: &mut Vec<Binding>, ctx: ContextPredicate, specs: &str, cmd: &'static str, arg: &str) {
    let args = if arg.is_empty() {
        vec![]
    } else {
        vec![arg.to_owned()]
    };
    for spec in specs.split_whitespace() {
        if let Ok(key) = Key::parse(spec) {
            b.push(Binding {
                keys: vec![key],
                context: ctx,
                command: CommandId(cmd),
                args: args.clone(),
            });
        }
    }
}

fn push_seq(
    b: &mut Vec<Binding>,
    ctx: ContextPredicate,
    seq: &[&str],
    cmd: &'static str,
    arg: &str,
) {
    let keys: Option<Vec<Key>> = seq.iter().map(|s| Key::parse(s).ok()).collect();
    if let Some(keys) = keys {
        let args = if arg.is_empty() {
            vec![]
        } else {
            vec![arg.to_owned()]
        };
        b.push(Binding {
            keys,
            context: ctx,
            command: CommandId(cmd),
            args,
        });
    }
}

fn push_defaults(b: &mut Vec<Binding>) {
    use ContextPredicate::{Focus as Pf, Global as G, Overlay as Po};
    use Focus as F;
    use OverlayKind as O;
    let (con, sch, grd, ed) = (
        Pf(F::Connections),
        Pf(F::Schema),
        Pf(F::Grid),
        Pf(F::Editor),
    );
    let (cfm, rc) = (Po(O::Confirm), Po(O::RunChoice));

    let rows: &[(ContextPredicate, &str, &'static str, &str)] = &[
        (G, "f5", "run", ""),
        (G, "ctrl-enter", "run-at-cursor", ""),
        (G, "f6", "run-selection", ""),
        (G, "f8", "cancel", ""),
        (G, "f1", "focus", "connections"),
        (G, "f2", "focus", "schema"),
        (G, "f3", "focus", "editor"),
        (G, "f4", "focus", "grid"),
        (G, "alt-v", "mode", "view"),
        (G, "alt-e", "mode", "edit"),
        (G, "alt-m", "mode", "manage"),
        (G, "alt-a", "mode", "admin"),
        (G, "alt-d", "disconnect", ""),
        (G, "ctrl-q", "quit", ""),
        (G, "ctrl-t", "new-tab", ""),
        (G, "ctrl-w", "close-tab", ""),
        (G, "ctrl-shift-t", "reopen-tab", ""),
        (con, "up", "list-move", "-1"),
        (con, "down", "list-move", "1"),
        (con, "enter", "list-activate", ""),
        (con, "ctrl-f", "pane-search-open", ""),
        (sch, "up", "tree-move", "-1"),
        (sch, "down", "tree-move", "1"),
        (sch, "right enter", "tree-expand", ""),
        (sch, "left", "tree-collapse", ""),
        (sch, "ctrl-r r", "reload-schema", ""),
        (sch, "ctrl-f", "pane-search-open", ""),
        (grd, "up", "grid-move", "up"),
        (grd, "down", "grid-move", "down"),
        (grd, "left", "grid-move", "left"),
        (grd, "right", "grid-move", "right"),
        (grd, "pageup", "grid-move", "page-up"),
        (grd, "pagedown", "grid-move", "page-down"),
        (grd, "home", "grid-move", "first-col"),
        (grd, "end", "grid-move", "last-col"),
        (grd, "ctrl-f", "pane-search-open", ""),
        (grd, "ctrl-tab ctrl-pagedown", "grid-next-tab", ""),
        (grd, "ctrl-shift-tab ctrl-pageup", "grid-prev-tab", ""),
        (grd, "alt-9", "grid-select-last-tab", ""),
        (ed, "ctrl-tab ctrl-pagedown", "next-tab", ""),
        (ed, "ctrl-shift-tab ctrl-pageup", "prev-tab", ""),
        (ed, "alt-9", "select-last-tab", ""),
        (cfm, "y enter", "confirm-yes", ""),
        (cfm, "n escape", "confirm-no", ""),
        (rc, "1 s", "run-choice-single", ""),
        (rc, "2 a", "run-choice-sequence", ""),
        (rc, "up", "run-choice-prev", ""),
        (rc, "down tab", "run-choice-next", ""),
        (rc, "enter", "run-choice-confirm", ""),
        (rc, "escape", "run-choice-cancel", ""),
    ];
    for &(ctx, specs, cmd, arg) in rows {
        push(b, ctx, specs, cmd, arg);
    }
    push_vim_pane_defaults(b);
    for idx in 0u8..8 {
        let (spec, arg) = (format!("alt-{}", idx + 1), idx.to_string());
        push(b, grd, &spec, "grid-select-tab", &arg);
        push(b, ed, &spec, "select-tab", &arg);
    }
}

fn push_vim_pane_defaults(b: &mut Vec<Binding>) {
    use ContextPredicate::FocusVim as Pv;
    use Focus as F;
    let (vcon, vsch, vgrd) = (Pv(F::Connections), Pv(F::Schema), Pv(F::Grid));
    let rows: &[(ContextPredicate, &str, &'static str, &str)] = &[
        (vcon, "j", "list-move", "1"),
        (vcon, "k", "list-move", "-1"),
        (vcon, "G", "list-last", ""),
        (vcon, "ctrl-d", "list-half-page-down", ""),
        (vcon, "ctrl-u", "list-half-page-up", ""),
        (vcon, "/", "pane-search-open", ""),
        (vcon, "n", "pane-search-next", ""),
        (vcon, "N", "pane-search-prev", ""),
        (vsch, "j", "tree-move", "1"),
        (vsch, "k", "tree-move", "-1"),
        (vsch, "G", "tree-last", ""),
        (vsch, "ctrl-d", "tree-half-page-down", ""),
        (vsch, "ctrl-u", "tree-half-page-up", ""),
        (vsch, "/", "pane-search-open", ""),
        (vsch, "n", "pane-search-next", ""),
        (vsch, "N", "pane-search-prev", ""),
        (vgrd, "j", "grid-move", "down"),
        (vgrd, "k", "grid-move", "up"),
        (vgrd, "h b", "grid-move", "left"),
        (vgrd, "l w", "grid-move", "right"),
        (vgrd, "0", "grid-move", "first-col"),
        (vgrd, "$", "grid-move", "last-col"),
        (vgrd, "G", "grid-move", "last-row"),
        (vgrd, "ctrl-d", "grid-move", "half-page-down"),
        (vgrd, "ctrl-u", "grid-move", "half-page-up"),
        (vgrd, "v", "grid-toggle-visual", ""),
        (vgrd, "y", "grid-yank", ""),
        (vgrd, "/", "pane-search-open", ""),
        (vgrd, "n", "pane-search-next", ""),
        (vgrd, "N", "pane-search-prev", ""),
    ];
    for &(ctx, specs, cmd, arg) in rows {
        push(b, ctx, specs, cmd, arg);
    }
    push_seq(b, vcon, &["g", "g"], "list-first", "");
    push_seq(b, vsch, &["g", "g"], "tree-first", "");
    push_seq(b, vgrd, &["g", "g"], "grid-move", "first-row");
    push_seq(b, vgrd, &["y", "y"], "grid-yank-row", "");
}
