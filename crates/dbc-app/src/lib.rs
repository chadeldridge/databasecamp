//! Headless application core shared by all DataBaseCamp front ends.
//!
//! ## Command registry
//!
//! [`command::REGISTRY`] is the single definition of user intents. Each [`command::CommandSpec`]
//! maps a canonical kebab-case name, optional aliases, argument spec, default key bindings, and
//! DataScout availability to a [`command::CommandId`]. The keymap, fuzzy command palette
//! (`palette`), and `:` command line all resolve through the registry and translate invocations
//! via [`command::to_message`] into a [`Message`] passed to [`fn@update`]. Nothing bypasses
//! [`fn@update`], so access-mode guards and escalation confirmations apply consistently.
//!
//! ## Key routing
//!
//! [`fn@update`] processes [`Message::Key`] in fixed priority order:
//!
//! 1. Active modal overlay (`palette`, `confirm`, `run_choice`, `substitute_confirm`, `info`).
//! 2. Active pane search input (global chords cancel search and pass through).
//! 3. Vim engine ([`vim::handle`]) when the editor is focused and Vim mode is enabled; returning
//!    [`vim::VimOutcome::Unhandled`] falls through to the keymap.
//! 4. [`keymap::Keymap::resolve`] against the current [`keymap::Context`], buffering prefixes for
//!    multi-key sequences and dispatching resolved commands back through [`fn@update`].

pub mod command;
pub mod connections;
pub mod editor;
pub mod effect;
pub mod export;
pub mod grid;
pub mod history;
pub mod input;
pub mod keymap;
pub mod message;
pub mod mode;
pub mod palette;
pub mod runtime;
pub mod schema;
pub mod scripts;
pub mod settings;
pub mod state;
pub mod theme;
pub mod update;
pub mod vim;

pub use effect::Effect;
pub use history::HistoryOverlayState;
pub use message::{Message, ModeChangeReason};
pub use mode::{MODE_DISCLAIMER, ModeBadge, StatusView, Tone, mode_badge};
pub use runtime::Runtime;
pub use scripts::{
    ApprovalDraft, ApproveField, ApproveState, SAFEGUARD_NOTICE, ScriptBrowserState, ScriptsState,
};
pub use state::{
    ApprovalBadge, ConfirmState, Conn, ConnInfo, Focus, Level, Overlay, OverlayKind, PaneSearch,
    RunChoice, RunChoiceState, RunState, ScriptCheck, State, StatusLine, StatusMessage,
};
pub use update::update;
