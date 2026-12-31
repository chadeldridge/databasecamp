//! Headless application state shared by all DataBaseCamp front ends.

use std::time::{Duration, Instant};

use datagear::AccessMode;
use datapack::config::ConnectionProfile;
use datapack::guard::App;
use datapack::session::ApprovalUsed;

pub use crate::connections::ConnectionsState;
use crate::editor::{EditorTabs, TabId, TabOrigin};
pub use crate::grid::GridState;
pub use crate::history::HistoryOverlayState;
use crate::input::{Key, format_keys_label};
use crate::keymap::{Args, CommandId, Context, Keymap};
use crate::mode::{StatusView, confirm_prompt, mode_badge};
use crate::palette::PaletteState;
use crate::palette::ex::SubstituteConfirmState;
pub use crate::schema::SchemaState;
pub use crate::scripts::{
    ApproveField, ApproveState, SAFEGUARD_NOTICE, ScriptBrowserState, ScriptsState,
    TrustReviewState, VarField, VarFormState,
};
use crate::settings::Settings;
use crate::vim::{VimOptions, VimState};

/// Active workspace pane receiving keyboard focus.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    /// Connection profiles list.
    #[default]
    Connections,
    /// Introspected schema tree.
    Schema,
    /// SQL editor tabs.
    Editor,
    /// Query result grid.
    Grid,
}

impl Focus {
    /// Returns the argument name used by the `focus` command for this pane.
    #[must_use]
    pub const fn command_arg(self) -> &'static str {
        match self {
            Self::Connections => "connections",
            Self::Schema => "schema",
            Self::Editor => "editor",
            Self::Grid => "grid",
        }
    }

    /// Returns the display title of this workspace pane.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Connections => "Connections",
            Self::Schema => "Schema",
            Self::Editor => "Editor",
            Self::Grid => "Results",
        }
    }
}

/// Tag identifying the currently open modal overlay without its payload.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum OverlayKind {
    /// No overlay is open.
    #[default]
    None,
    /// Access-mode escalation confirmation prompt.
    Confirm,
    /// Single-statement vs. sequence execution prompt.
    RunChoice,
    /// Command palette and `:` command-line overlay.
    Palette,
    /// Interactive `:s/.../.../c` confirmation prompt.
    SubstituteConfirm,
    /// Informational modal overlay (for example `:help`).
    Info,
    /// Saved-scripts browser and fuzzy search overlay.
    ScriptBrowser,
    /// Script library trust-review diff overlay.
    Trust,
    /// Saved-script variable input form overlay.
    VarForm,
    /// Query history browser overlay.
    History,
    /// Saved-script approval review overlay.
    Approve,
}

/// Active modal overlay, if any.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub enum Overlay {
    /// No overlay is open.
    #[default]
    None,
    /// Access-mode escalation confirmation prompt.
    Confirm(ConfirmState),
    /// Single-statement vs. sequence execution prompt.
    RunChoice(RunChoiceState),
    /// Command palette and `:` command-line overlay.
    Palette(PaletteState),
    /// Interactive `:s/.../.../c` confirmation prompt.
    SubstituteConfirm(SubstituteConfirmState),
    /// Informational modal overlay (for example `:help`).
    Info {
        /// Overlay box title.
        title: String,
        /// Body text displayed inside the overlay.
        body: String,
    },
    /// Saved-scripts browser and fuzzy search overlay.
    ScriptBrowser(ScriptBrowserState),
    /// Script library trust-review diff overlay.
    Trust(TrustReviewState),
    /// Saved-script variable input form overlay.
    VarForm(VarFormState),
    /// Query history browser overlay.
    History(HistoryOverlayState),
    /// Saved-script approval review overlay.
    Approve(ApproveState),
}

/// State for the access-mode escalation confirmation overlay.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ConfirmState {
    /// Target access mode being requested.
    pub to: AccessMode,
    /// Name of the active connection profile.
    pub connection: String,
    /// Optional environment label (for example `prod`).
    pub environment: Option<String>,
}

impl ConfirmState {
    /// Formats the confirmation prompt text for escalating from `from` to `self.to`.
    #[must_use]
    pub fn prompt_text(&self, from: AccessMode) -> String {
        confirm_prompt(self, from)
    }
}

/// State for choosing between running a single statement or a full sequence.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RunChoiceState {
    /// SQL text of the statement under the cursor.
    pub single: String,
    /// SQL text of the full statement sequence.
    pub sequence: String,
    /// Zero-based index of the statement under the cursor.
    pub single_index: usize,
    /// Total number of statements in the sequence.
    pub total_statements: usize,
    /// Currently highlighted choice index in the overlay.
    pub selected: usize,
}

/// User selection in the run-choice overlay.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunChoice {
    /// Execute only the statement at the cursor.
    Single,
    /// Execute the full sequence of statements.
    Sequence,
}

/// Connection lifecycle state.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub enum Conn {
    /// No active or pending database session.
    #[default]
    Disconnected,
    /// A connection attempt is in flight for `profile`.
    Connecting {
        /// Name of the profile being connected.
        profile: String,
    },
    /// An active database session is open.
    Connected(ConnInfo),
}

/// Summary metadata for an active database connection.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ConnInfo {
    /// Profile name.
    pub profile: String,
    /// Driver identifier (for example `postgres` or `mysql`).
    pub driver: String,
    /// Optional environment label (for example `prod`).
    pub environment: Option<String>,
    /// Current session access mode.
    pub mode: AccessMode,
    /// Maximum access mode permitted for this connection.
    pub max_mode: AccessMode,
}

/// Query execution lifecycle state.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub enum RunState {
    /// No query is currently running.
    #[default]
    Idle,
    /// A query is in flight, started at `started`.
    Running {
        /// Monotonic timestamp when execution began.
        started: Instant,
    },
}

/// Severity level for a status-line message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    /// Informational message.
    Info,
    /// Warning message.
    Warn,
    /// Error message.
    Error,
}

/// A single message displayed in the status line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StatusMessage {
    /// Message severity.
    pub level: Level,
    /// Human-readable message text (never contains secrets).
    pub text: String,
}

/// Approval indicator shown in the status bar while a script run's results are displayed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ApprovalBadge {
    /// Approved run whose statements were verified against the declared effects.
    Approved,
    /// Approved run containing at least one statement whose effect could not be verified.
    ApprovedUnverified,
}

impl ApprovalBadge {
    /// Converts a session [`ApprovalUsed`] record into its status-bar badge.
    #[must_use]
    pub const fn from_approval(approval: &ApprovalUsed) -> Self {
        if approval.verified {
            Self::Approved
        } else {
            Self::ApprovedUnverified
        }
    }

    /// Exact uppercase label displayed in the status bar.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Approved => "APPROVED",
            Self::ApprovedUnverified => "APPROVED · UNVERIFIED",
        }
    }
}

/// Result of re-checking an edited script tab against its opening approvals.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum ScriptCheck {
    /// Script had no matching approvals when opened, or no active session dialect.
    #[default]
    NoApprovals,
    /// Re-prepared buffer fingerprint still matches an opening approval.
    Applies,
    /// Script had opening approvals, but the edited buffer no longer matches any of them.
    NoLongerApplies,
    /// Buffer failed to parse or prepare against the active dialect.
    Invalid(String),
}

/// Status-line state.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct StatusLine {
    /// Currently displayed status message, if any.
    pub message: Option<StatusMessage>,
    /// Approval badge for the currently displayed run results, if any.
    pub approval: Option<ApprovalBadge>,
}

impl StatusLine {
    /// Sets an informational status message.
    pub fn set_info(&mut self, text: impl Into<String>) {
        self.message = Some(StatusMessage {
            level: Level::Info,
            text: text.into(),
        });
    }

    /// Sets a warning status message.
    pub fn set_warn(&mut self, text: impl Into<String>) {
        self.message = Some(StatusMessage {
            level: Level::Warn,
            text: text.into(),
        });
    }

    /// Sets an error status message.
    pub fn set_error(&mut self, text: impl Into<String>) {
        self.message = Some(StatusMessage {
            level: Level::Error,
            text: text.into(),
        });
    }

    /// Clears the current status message.
    pub fn clear(&mut self) {
        self.message = None;
    }
}

/// Active literal search prompt and match cursor in a non-editor pane.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PaneSearch {
    /// Pane in which the search was opened.
    pub focus: Focus,
    /// Case-insensitive literal search pattern.
    pub pattern: String,
    /// `true` while typing into the `/` or `Ctrl+f` prompt; `false` after pressing Enter.
    pub input_active: bool,
    /// Matching row indices in the target pane.
    pub matches: Vec<usize>,
    /// Index into `matches` of the currently selected match.
    pub current: usize,
}

/// Root application state for the TEA loop.
#[derive(Clone, PartialEq, Debug)]
pub struct State {
    /// Which application binary is running (`Studio` or `Scout`).
    pub app: App,
    /// Currently focused workspace pane.
    pub focus: Focus,
    /// Currently active modal overlay.
    pub overlay: Overlay,
    /// Current connection lifecycle state.
    pub conn: Conn,
    /// Current query execution state.
    pub run: RunState,
    /// Connection profiles list state.
    pub connections: ConnectionsState,
    /// Schema tree state.
    pub schema: SchemaState,
    /// SQL editor tabs state.
    pub editor: EditorTabs,
    /// Query result grid state.
    pub grid: GridState,
    /// Bottom status line state.
    pub status: StatusLine,
    /// Set to `true` once a quit has been requested.
    pub quit: bool,
    /// Optional profile name to connect automatically on [`Message::Started`](crate::Message::Started).
    pub initial_connection: Option<String>,
    /// Duration of inactivity after which raised modes revert to the default mode.
    pub idle_revert: Duration,
    /// Active keymap used to resolve key presses.
    pub keymap: Keymap,
    /// Buffered key sequence awaiting completion or timeout.
    pub pending_keys: Vec<Key>,
    /// Monotonic timestamp when the pending key sequence started or last extended.
    pub pending_since: Option<Instant>,
    /// Fallback command for an ambiguous pending key sequence.
    pub pending_fallback: Option<(CommandId, Args)>,
    vim_mode: bool,
    /// Pure Vim modal editing state machine.
    pub vim: VimState,
    /// User-configurable Vim behaviour options.
    pub vim_options: VimOptions,
    /// Persistent application settings loaded from `settings.toml`.
    pub settings: Settings,
    /// Configuration parse or load errors captured at startup.
    pub config_errors: Vec<String>,
    /// Active `/` or `Ctrl+f` search prompt and match list for Connections, Schema, or Grid.
    pub pane_search: Option<PaneSearch>,
    /// Loaded saved-script libraries and effective approvals.
    pub scripts: ScriptsState,
}

impl State {
    /// Creates a fresh application state with the given connection profiles and app kind.
    #[must_use]
    pub fn new(profiles: Vec<ConnectionProfile>, app: App) -> Self {
        let settings = Settings::default();
        Self {
            app,
            focus: Focus::default(),
            overlay: Overlay::default(),
            conn: Conn::default(),
            run: RunState::default(),
            connections: ConnectionsState::new(profiles),
            schema: SchemaState::default(),
            editor: EditorTabs::new(),
            grid: GridState::default(),
            status: StatusLine::default(),
            quit: false,
            initial_connection: None,
            idle_revert: Duration::from_mins(u64::from(settings.idle_revert_minutes)),
            keymap: Keymap::defaults(),
            pending_keys: Vec::new(),
            pending_since: None,
            pending_fallback: None,
            vim_mode: settings.vim_mode,
            vim: VimState::new(),
            vim_options: settings.vim,
            settings,
            config_errors: Vec::new(),
            pane_search: None,
            scripts: ScriptsState::default(),
        }
    }

    /// Installs `settings` and synchronizes derived state (`vim_mode`, `vim_options`, `idle_revert`).
    pub fn apply_settings(&mut self, settings: Settings) {
        self.set_vim_mode(settings.vim_mode);
        self.vim_options = settings.vim;
        self.idle_revert = Duration::from_mins(u64::from(settings.idle_revert_minutes));
        self.settings = settings;
    }

    /// Enables or disables modal Vim editing.
    ///
    /// When disabling Vim mode while in Insert or Replace mode, closes the open undo group
    /// and resets Vim to Normal mode.
    pub fn set_vim_mode(&mut self, on: bool) {
        if (!on || self.vim.is_searching())
            && let Some(crate::message::Message::Editor(editor_msg)) = self.vim.leave_insert()
        {
            self.editor.current_mut().apply(editor_msg);
        }
        self.vim_mode = on;
    }

    /// Returns `true` when modal Vim editing is enabled.
    #[must_use]
    pub const fn vim_mode(&self) -> bool {
        self.vim_mode
    }

    /// Returns the active Vim mode label when Vim mode is enabled, or `None` when disabled.
    #[must_use]
    pub const fn vim_label(&self) -> Option<&'static str> {
        if self.vim_mode {
            Some(self.vim.mode_label())
        } else {
            None
        }
    }

    /// Returns the tag of the currently open overlay.
    #[must_use]
    pub const fn overlay_kind(&self) -> OverlayKind {
        match self.overlay {
            Overlay::None => OverlayKind::None,
            Overlay::Confirm(_) => OverlayKind::Confirm,
            Overlay::RunChoice(_) => OverlayKind::RunChoice,
            Overlay::Palette(_) => OverlayKind::Palette,
            Overlay::SubstituteConfirm(_) => OverlayKind::SubstituteConfirm,
            Overlay::Info { .. } => OverlayKind::Info,
            Overlay::ScriptBrowser(_) => OverlayKind::ScriptBrowser,
            Overlay::Trust(_) => OverlayKind::Trust,
            Overlay::VarForm(_) => OverlayKind::VarForm,
            Overlay::History(_) => OverlayKind::History,
            Overlay::Approve(_) => OverlayKind::Approve,
        }
    }

    /// Returns the active display shortcut for focusing `target`, if any.
    #[must_use]
    pub fn pane_shortcut(&self, target: Focus) -> Option<String> {
        let ctx = Context {
            focus: self.focus,
            overlay: OverlayKind::None,
            vim: self.vim_mode.then(|| self.vim.mode()),
            connected: matches!(self.conn, Conn::Connected(_)),
        };
        self.keymap
            .binding_for(self.app, &ctx, CommandId::Focus, &[target.command_arg()])
            .map(format_keys_label)
    }

    /// Returns the pane border title with its active navigation shortcut when bound.
    #[must_use]
    pub fn pane_title(&self, target: Focus) -> String {
        self.pane_shortcut(target).map_or_else(
            || target.title().to_owned(),
            |key| format!("{} ({key})", target.title()),
        )
    }

    /// Opens a new editor tab, focuses it, and returns its [`TabId`].
    #[allow(clippy::needless_pass_by_value)]
    pub fn open_tab(&mut self, title: String, text: String, origin: TabOrigin) -> TabId {
        self.editor.open_tab(title, &text, origin)
    }

    /// Projects the status-line fields at monotonic timestamp `now`.
    #[must_use]
    pub fn status_view(&self, now: Instant) -> StatusView {
        let (mode, connection, environment) = match &self.conn {
            Conn::Disconnected => (None, None, None),
            Conn::Connecting { profile } => (None, Some(profile.clone()), None),
            Conn::Connected(info) => (
                Some(mode_badge(info.mode)),
                Some(info.profile.clone()),
                info.environment.clone(),
            ),
        };
        let running = match self.run {
            RunState::Idle => None,
            RunState::Running { started } => Some(now.saturating_duration_since(started)),
        };
        StatusView {
            mode,
            vim: self.vim_label(),
            approval: self.status.approval,
            connection,
            environment,
            running,
            message: self.status.message.clone(),
        }
    }
}
