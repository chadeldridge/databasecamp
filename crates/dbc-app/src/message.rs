//! Application messages processed by [`update`](crate::update()).

use std::path::PathBuf;
use std::time::Instant;

use datagear::{AccessMode, SchemaTree};
use datapack::history::HistoryEntry;
use datapack::script::LoadedLibrary;
use datapack::session::RunOutcome;

use crate::editor::{EditorMsg, EditorTabsMsg, TabId};
use crate::grid::GridMotion;
use crate::input::Key;
use crate::palette::ex::ExCommand;
use crate::scripts::ApproveState;
use crate::state::{ConnInfo, Focus, RunChoice, ScriptCheck};
use crate::vim::registers::RegisterKind;

/// Why a session's access mode changed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModeChangeReason {
    /// Explicitly requested by the user.
    User,
    /// Automatically reverted after the idle timeout elapsed.
    IdleRevert,
}

/// Intents routed to the connections list pane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListMsg {
    /// Move selection by a signed row delta.
    Move(i64),
    /// Jump to the first profile.
    First,
    /// Jump to the last profile.
    Last,
    /// Move down by half a page.
    HalfPageDown,
    /// Move up by half a page.
    HalfPageUp,
    /// Activate (connect to) the selected profile.
    Activate,
}

/// Intents routed to the schema tree pane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TreeMsg {
    /// Move selection by a signed row delta.
    Move(i64),
    /// Jump to the first visible row.
    First,
    /// Jump to the last visible row.
    Last,
    /// Move down by half a page.
    HalfPageDown,
    /// Move up by half a page.
    HalfPageUp,
    /// Expand the selected schema or table node.
    Expand,
    /// Collapse the selected node or jump to its parent and collapse it.
    Collapse,
    /// Toggle expansion of the selected schema or table node.
    Toggle,
}

/// Intents routed to the result grid pane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GridMsg {
    /// Move the active cell cursor within the current result tab.
    Move(GridMotion),
    /// Switch to the next result tab (wrapping around).
    NextTab,
    /// Switch to the previous result tab (wrapping around).
    PrevTab,
    /// Jump to the zero-based result tab index (clamped to the last tab).
    SelectTab(usize),
    /// Jump to the last result tab.
    SelectLastTab,
    /// Toggle cell-block visual selection anchored at the current cursor.
    ToggleVisual,
    /// Yank the active cell's formatted text (charwise).
    YankCell,
    /// Yank the active row as tab-separated values with trailing newline (linewise).
    YankRow,
    /// Yank the active visual cell block (blockwise) and clear the selection.
    YankSelection,
}

/// Geometry and count parameters for a deferred clipboard paste.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PasteSpec {
    /// `true` for `P` (put before cursor), `false` for `p` (put after cursor).
    pub before: bool,
    /// Repeat count for the paste (minimum 1).
    pub count: usize,
    /// Requested paste geometry.
    pub kind: RegisterKind,
}

/// Input events, user intents, and async runtime results for the TEA loop.
#[derive(Clone, Debug)]
pub enum Message {
    /// Emitted once before the front-end event loop starts.
    Started,
    /// A normalized key event from the front end.
    Key(Key),
    /// Periodic clock tick supplied by the front end.
    Tick(Instant),
    /// Switch keyboard focus to a pane.
    Focus(Focus),
    /// Exit the application.
    Quit,
    /// Connect to the named profile.
    Connect(String),
    /// Disconnect the active session.
    Disconnect,
    /// Run the whole active editor buffer.
    Run,
    /// Run the selection or statement under the cursor.
    RunAtCursor,
    /// Run only the current selection.
    RunSelection,
    /// Confirm a choice in the run-choice overlay.
    ConfirmRunChoice(RunChoice),
    /// Cancel an in-flight query.
    Cancel,
    /// Introspect the connected database schema.
    LoadSchema,
    /// Request switching the session to a new access mode.
    RequestMode(AccessMode),
    /// Confirm the active confirmation overlay.
    ConfirmYes,
    /// Dismiss the active confirmation overlay.
    ConfirmNo,
    /// Runtime result: connection opened.
    Connected(ConnInfo),
    /// Runtime result: connection attempt failed.
    ConnectFailed(String),
    /// Runtime result: session closed.
    Disconnected,
    /// Runtime result: query execution finished.
    RunFinished(RunOutcome),
    /// Runtime result: query execution failed.
    RunFailed(String),
    /// Runtime result: schema introspection succeeded.
    SchemaLoaded(SchemaTree),
    /// Runtime result: schema introspection failed.
    SchemaFailed(String),
    /// Runtime result: session access mode changed.
    ModeChanged {
        /// New active access mode.
        mode: AccessMode,
        /// Reason the mode changed.
        reason: ModeChangeReason,
    },
    /// Runtime result: access-mode change failed.
    ModeFailed(String),
    /// Intent routed to the active editor buffer.
    Editor(EditorMsg),
    /// Intent routed to the editor tab bar.
    Tabs(EditorTabsMsg),
    /// Intent routed to the result grid.
    Grid(GridMsg),
    /// Intent routed to the connections list.
    Connections(ListMsg),
    /// Intent routed to the schema tree.
    Schema(TreeMsg),
    /// Open the command palette, optionally prefilled with text (for example `":"`).
    OpenPalette {
        /// Initial text placed in the palette input.
        prefill: String,
    },
    /// Display an informational message in the status line.
    SetStatus(String),
    /// Store yanked or deleted text in a Vim register.
    Yank {
        /// Yanked text content.
        text: String,
        /// Charwise, linewise, or blockwise paste geometry.
        kind: RegisterKind,
        /// Target register name (`"` for unnamed, `a`–`z`/`A`–`Z`, `+`).
        register: char,
        /// `true` for explicit yanks (`y`/`yy`/Visual `y`), `false` for deletes and changes.
        is_yank: bool,
    },
    /// Request reading the system clipboard to perform a paste.
    PasteClipboard(PasteSpec),
    /// Runtime reply carrying plain text read from the system clipboard.
    ClipboardText {
        /// Text read from the system clipboard.
        text: String,
        /// Paste parameters from the initiating [`Effect::ClipboardGet`](crate::Effect::ClipboardGet).
        paste: PasteSpec,
    },
    /// Runtime notice that reading or writing the system clipboard failed.
    ClipboardFailed {
        /// Present when the failure occurred during a paste and should fall back to `"`.
        paste: Option<PasteSpec>,
    },
    /// Replay a recorded sequence of Vim keys as a single undo group (used by `.`).
    ReplayVimKeys(Vec<Key>),
    /// Toggle modal Vim editing on or off.
    ToggleVim,
    /// Export the active result set to a CSV file.
    ExportCsv {
        /// Destination file path.
        path: PathBuf,
        /// Whether an existing file may be overwritten (`:export!`).
        overwrite: bool,
    },
    /// Runtime result: CSV export finished successfully.
    ExportDone {
        /// Destination file path written.
        path: PathBuf,
        /// Number of data rows exported.
        rows: usize,
    },
    /// Runtime result: CSV export failed.
    ExportFailed {
        /// Destination file path that failed.
        path: PathBuf,
        /// Human-readable error message.
        error: String,
    },
    /// Save the active editor script, optionally to a new path.
    SaveScript(Option<String>),
    /// Open a SQL file into a new editor tab.
    OpenFile(PathBuf),
    /// Runtime result: a SQL file was read successfully.
    FileOpened {
        /// Path of the opened file.
        path: PathBuf,
        /// UTF-8 contents read from the file.
        text: String,
    },
    /// Runtime result: reading a SQL file failed.
    FileError {
        /// Path that failed to open.
        path: PathBuf,
        /// Human-readable error naming the path without file contents.
        error: String,
    },
    /// Runtime reply carrying sorted filesystem path completion entries.
    PathCompletions {
        /// Original prefix requested by [`Effect::CompletePath`](crate::Effect::CompletePath).
        prefix: String,
        /// Matching paths (directories suffixed with `/`), capped at 200 entries.
        entries: Vec<String>,
    },
    /// Apply one or more `:set` expressions.
    Set(Vec<String>),
    /// Open the help overlay, optionally focused on a topic.
    Help(Option<String>),
    /// Open the inline literal search prompt in the active non-editor pane.
    PaneSearchOpen,
    /// Jump to the next pane search match.
    PaneSearchNext,
    /// Jump to the previous pane search match.
    PaneSearchPrev,
    /// Move selection up in the run-choice overlay.
    RunChoicePrev,
    /// Move selection down in the run-choice overlay.
    RunChoiceNext,
    /// Confirm the highlighted option in the run-choice overlay.
    RunChoiceConfirm,
    /// Dismiss the run-choice overlay.
    RunChoiceCancel,
    /// Apply a resolved ex command to the active editor buffer inside one undo group.
    Ex(ExCommand),
    /// Runtime result: script libraries scanned and loaded from disk.
    LibrariesLoaded(Vec<LoadedLibrary>),
    /// Open the saved-scripts browser overlay.
    OpenScriptBrowser,
    /// Rescan saved script libraries from disk.
    ReloadScripts,
    /// Open the trust-review overlay for the named script library.
    TrustLibrary(String),
    /// Remove trust for a script library by label or raw path.
    UntrustLibrary(String),
    /// Runtime result: trusting or untrusting a library failed.
    TrustFailed(String),
    /// Run a saved script by optional id (or active `Script`-origin tab).
    RunScript(Option<String>),
    /// Runtime result: saved script execution finished.
    ScriptRunFinished {
        script_id: String,
        outcome: RunOutcome,
    },
    /// Runtime result: saved script execution failed or was denied.
    ScriptRunFailed { script_id: String, error: String },
    /// Runtime result: background approval check completed for an editor tab.
    ScriptChecked { tab: TabId, check: ScriptCheck },
    /// Runtime result: saved script was written to disk.
    ScriptSaved { tab: TabId, id: String },
    /// Runtime result: saving a script failed.
    ScriptSaveFailed { tab: TabId, error: String },
    /// Open the query history browser overlay.
    OpenHistory,
    /// Runtime result: recent query history entries loaded from disk.
    HistoryLoaded(Vec<HistoryEntry>),
    /// Begin approving the active saved script tab.
    ApproveScript,
    /// Revoke approvals matching the active saved script tab.
    RevokeApproval,
    /// Runtime result: saved script prepared for the approval review overlay.
    ApprovalPrepared(ApproveState),
    /// Runtime result: approval record written to `<lib_dir>/approvals.toml`.
    ApprovalWritten { lib_dir: PathBuf, shared: bool },
    /// Runtime result: matching approvals removed from `approvals.toml`.
    ApprovalRevoked { removed: usize },
    /// Runtime result: writing or revoking an approval failed.
    ApprovalFailed(String),
}
