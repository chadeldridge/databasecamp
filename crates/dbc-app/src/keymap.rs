//! Context-aware keymap built from the command registry and optional user bindings.

pub mod context;
pub mod file;
pub mod keys;

use std::time::Duration;

use datapack::guard::App;

use crate::command;
pub use crate::command::{Args, CommandId, REGISTRY};
use crate::editor::{EditorMsg, Motion};
use crate::input::{Key, KeyCode};
use crate::state::{Focus, OverlayKind};
use crate::vim;
pub use context::{ContextExpr, parse_context};
pub use file::{default_keymap_path, parse_keymap};
pub use keys::{KeymapError, parse_keys};

/// Duration after which an ambiguous key prefix flushes its fallback command.
pub const KEY_SEQUENCE_TIMEOUT: Duration = Duration::from_millis(500);
const EDITOR_PAGE_LINES: usize = 20;
const GLOBAL_CTX: &str = "!palette && !confirm && !run_choice";

/// Active input context evaluated when resolving key bindings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Context {
    pub focus: Focus,
    pub overlay: OverlayKind,
    pub vim: Option<vim::VimMode>,
    pub connected: bool,
}

/// Action attached to a [`Binding`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum BindingAction {
    Command(CommandId, Args),
    Unbind,
}

/// A single context-scoped key sequence binding or unbind rule.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Binding {
    pub context: ContextExpr,
    pub keys: Vec<Key>,
    pub action: BindingAction,
}

/// Result of resolving a key sequence against a [`Keymap`] in a [`Context`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Resolution {
    Command(CommandId, Args),
    Ambiguous(CommandId, Args),
    Pending,
    Unbound,
}

/// Collection of user and registry-derived default key bindings.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Keymap {
    user: Vec<Binding>,
    defaults: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Keymap {
    /// Constructs a [`Keymap`] from the command registry's default bindings.
    #[must_use]
    pub fn from_registry() -> Self {
        let mut defaults = Vec::new();
        for s in REGISTRY {
            for &(ctx_src, keys_src) in s.default_bindings {
                if let (Ok(context), Ok(keys)) = (parse_context(ctx_src), parse_keys(keys_src)) {
                    defaults.push(Binding {
                        context,
                        keys,
                        action: BindingAction::Command(s.id, Args::default()),
                    });
                }
            }
        }
        push_parameterized_defaults(&mut defaults);
        Self {
            user: Vec::new(),
            defaults,
        }
    }

    /// Constructs the default [`Keymap`] (alias for [`Self::from_registry`]).
    #[must_use]
    pub fn defaults() -> Self {
        Self::from_registry()
    }

    /// Layers user bindings on top of this keymap (last matching user binding wins).
    #[must_use]
    pub fn with_user(mut self, user: Vec<Binding>) -> Self {
        self.user.extend(user);
        self
    }

    /// Constructs a [`Keymap`] containing only explicit bindings (useful for tests).
    #[must_use]
    pub fn from_bindings(bindings: Vec<Binding>) -> Self {
        Self {
            user: bindings,
            defaults: Vec::new(),
        }
    }

    /// Resolves `keys` in `ctx`, consulting user bindings (last wins) before defaults.
    #[must_use]
    pub fn resolve(&self, ctx: &Context, keys: &[Key]) -> Resolution {
        self.resolve_for_app(App::Studio, ctx, keys)
    }

    /// Resolves `keys` in `ctx` for `app`, treating commands unavailable to `app` as unbound.
    #[must_use]
    pub fn resolve_for_app(&self, app: App, ctx: &Context, keys: &[Key]) -> Resolution {
        if keys.is_empty() {
            return Resolution::Unbound;
        }
        let exact = self.exact_command(app, *ctx, keys);
        let has_prefix = self.user.iter().chain(&self.defaults).any(|b| {
            b.keys.len() > keys.len()
                && keys_starts_with(&b.keys, keys)
                && b.context.matches(ctx)
                && self.exact_command(app, *ctx, &b.keys).is_some()
        });
        match exact {
            Some((id, args)) if has_prefix => Resolution::Ambiguous(id, args),
            Some((id, args)) => Resolution::Command(id, args),
            None if has_prefix => Resolution::Pending,
            None => Resolution::Unbound,
        }
    }

    /// Returns the active key sequence bound to `(id, args)` in `ctx` for `app`,
    /// preferring the last matching user binding and respecting unbinds/overrides.
    #[must_use]
    pub fn binding_for(
        &self,
        app: App,
        ctx: &Context,
        id: CommandId,
        args: &[&str],
    ) -> Option<&[Key]> {
        self.user
            .iter()
            .rev()
            .chain(self.defaults.iter().rev())
            .find_map(|b| match &b.action {
                BindingAction::Command(b_id, b_args)
                    if *b_id == id && args_match(b_args, args) && b.context.matches(ctx) =>
                {
                    let (resolved_id, resolved_args) = self.exact_command(app, *ctx, &b.keys)?;
                    (resolved_id == id && args_match(&resolved_args, args))
                        .then_some(b.keys.as_slice())
                }
                BindingAction::Command(_, _) | BindingAction::Unbind => None,
            })
    }

    fn exact_command(&self, app: App, ctx: Context, keys: &[Key]) -> Option<(CommandId, Args)> {
        let user_hit = self
            .user
            .iter()
            .rev()
            .find(|b| keys_eq(&b.keys, keys) && b.context.matches(&ctx));
        let action = if let Some(b) = user_hit {
            &b.action
        } else {
            &self
                .defaults
                .iter()
                .rev()
                .find(|b| keys_eq(&b.keys, keys) && b.context.matches(&ctx))?
                .action
        };
        match action {
            BindingAction::Command(id, args) if command::for_app(app).any(|s| s.id == *id) => {
                Some((*id, args.clone()))
            }
            BindingAction::Command(_, _) | BindingAction::Unbind => None,
        }
    }
}

fn push_parameterized_defaults(out: &mut Vec<Binding>) {
    use CommandId as I;
    let con = "connections";
    let vcon = "connections && vim_mode != off";
    let sch = "tree";
    let vsch = "tree && vim_mode != off";
    let grd = "grid";
    let vgrd = "grid && vim_mode != off";
    #[rustfmt::skip]
    let rows: &[(&str, &str, CommandId, &str)] = &[
        (GLOBAL_CTX, "f1", I::Focus, "connections"), (GLOBAL_CTX, "f2", I::Focus, "schema"),
        (GLOBAL_CTX, "f3", I::Focus, "editor"), (GLOBAL_CTX, "f4", I::Focus, "grid"),
        (GLOBAL_CTX, "alt-v", I::Mode, "view"), (GLOBAL_CTX, "alt-e", I::Mode, "edit"),
        (GLOBAL_CTX, "alt-m", I::Mode, "manage"), (GLOBAL_CTX, "alt-a", I::Mode, "admin"),
        (con, "up", I::ListMove, "-1"), (con, "down", I::ListMove, "1"),
        (vcon, "j", I::ListMove, "1"), (vcon, "k", I::ListMove, "-1"),
        (sch, "up", I::TreeMove, "-1"), (sch, "down", I::TreeMove, "1"),
        (vsch, "j", I::TreeMove, "1"), (vsch, "k", I::TreeMove, "-1"),
        (grd, "up", I::GridMove, "up"), (grd, "down", I::GridMove, "down"),
        (grd, "left", I::GridMove, "left"), (grd, "right", I::GridMove, "right"),
        (grd, "pageup", I::GridMove, "page-up"), (grd, "pagedown", I::GridMove, "page-down"),
        (grd, "home", I::GridMove, "first-col"), (grd, "end", I::GridMove, "last-col"),
        (vgrd, "j", I::GridMove, "down"), (vgrd, "k", I::GridMove, "up"),
        (vgrd, "h", I::GridMove, "left"), (vgrd, "b", I::GridMove, "left"),
        (vgrd, "l", I::GridMove, "right"), (vgrd, "w", I::GridMove, "right"),
        (vgrd, "0", I::GridMove, "first-col"), (vgrd, "$", I::GridMove, "last-col"),
        (vgrd, "G", I::GridMove, "last-row"), (vgrd, "g g", I::GridMove, "first-row"),
        (vgrd, "ctrl-d", I::GridMove, "half-page-down"), (vgrd, "ctrl-u", I::GridMove, "half-page-up"),
    ];
    let mut push = |ctx_src: &str, keys_src: &str, id: CommandId, arg: &str| {
        if let (Ok(context), Ok(keys)) = (parse_context(ctx_src), parse_keys(keys_src)) {
            let values = vec![arg.to_owned()];
            out.push(Binding {
                context,
                keys,
                action: BindingAction::Command(
                    id,
                    Args {
                        bang: false,
                        values,
                    },
                ),
            });
        }
    };
    for &(c, k, id, arg) in rows {
        push(c, k, id, arg);
    }
    for idx in 0u8..8 {
        let (spec, arg) = (format!("alt-{}", idx + 1), idx.to_string());
        push(grd, &spec, I::GridSelectTab, &arg);
        push("editor", &spec, I::SelectTab, &arg);
    }
}

fn args_match(a: &Args, want: &[&str]) -> bool {
    !a.bang
        && a.values.len() == want.len()
        && a.values
            .iter()
            .zip(want)
            .all(|(got, w)| got.eq_ignore_ascii_case(w))
}

fn keys_eq(a: &[Key], b: &[Key]) -> bool {
    a.len() == b.len() && keys_starts_with(a, b)
}

fn keys_starts_with(haystack: &[Key], prefix: &[Key]) -> bool {
    haystack.len() >= prefix.len()
        && haystack
            .iter()
            .zip(prefix.iter())
            .all(|(h, p)| Key::new(h.code, h.mods) == Key::new(p.code, p.mods))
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
