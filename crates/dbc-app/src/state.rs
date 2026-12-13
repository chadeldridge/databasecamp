//! Headless application state shared by all DataBaseCamp front ends.

use std::time::Instant;

use datagear::AccessMode;
use datapack::config::ConnectionProfile;
use datapack::guard::App;

use crate::editor::{EditorTabs, TabId, TabOrigin};
use crate::input::Key;
use crate::keymap::{Args, CommandId, Keymap};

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

/// Status-line state.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct StatusLine {
    /// Currently displayed status message, if any.
    pub message: Option<StatusMessage>,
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

/// Connection list pane state.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct ConnectionsState {
    /// Configured connection profiles in display order.
    pub profiles: Vec<ConnectionProfile>,
    /// Index of the currently selected profile.
    pub selected: usize,
}

/// Schema tree pane state.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct SchemaState;

/// Result grid pane state.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct GridState;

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
    /// Active keymap used to resolve key presses.
    pub keymap: Keymap,
    /// Buffered key sequence awaiting completion or timeout.
    pub pending_keys: Vec<Key>,
    /// Monotonic timestamp when the pending key sequence started or last extended.
    pub pending_since: Option<Instant>,
    /// Fallback command for an ambiguous pending key sequence.
    pub pending_fallback: Option<(CommandId, Args)>,
}

impl State {
    /// Creates a fresh application state with the given connection profiles and app kind.
    #[must_use]
    pub fn new(profiles: Vec<ConnectionProfile>, app: App) -> Self {
        Self {
            app,
            focus: Focus::default(),
            overlay: Overlay::default(),
            conn: Conn::default(),
            run: RunState::default(),
            connections: ConnectionsState {
                profiles,
                selected: 0,
            },
            schema: SchemaState,
            editor: EditorTabs::new(),
            grid: GridState,
            status: StatusLine::default(),
            quit: false,
            initial_connection: None,
            keymap: Keymap::defaults(),
            pending_keys: Vec::new(),
            pending_since: None,
            pending_fallback: None,
        }
    }

    /// Returns the tag of the currently open overlay.
    #[must_use]
    pub const fn overlay_kind(&self) -> OverlayKind {
        match self.overlay {
            Overlay::None => OverlayKind::None,
            Overlay::Confirm(_) => OverlayKind::Confirm,
            Overlay::RunChoice(_) => OverlayKind::RunChoice,
        }
    }

    /// Opens a new editor tab, focuses it, and returns its [`TabId`].
    #[allow(clippy::needless_pass_by_value)]
    pub fn open_tab(&mut self, title: String, text: String, origin: TabOrigin) -> TabId {
        self.editor.open_tab(title, &text, origin)
    }
}
