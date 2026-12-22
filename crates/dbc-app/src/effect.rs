//! Side effects emitted by [`update`](crate::update()) and executed by the runtime.

use std::path::PathBuf;
use std::time::Duration;

use datagear::{AccessMode, ExecOpts};
use datapack::config::ConnectionProfile;

use crate::message::PasteSpec;
use crate::settings::Settings;

/// Impure operations requested by the pure state machine.
#[derive(Clone, PartialEq, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Effect {
    /// Open a database session for `profile`.
    Connect {
        /// Connection profile to open.
        profile: ConnectionProfile,
    },
    /// Close the active database session.
    Disconnect,
    /// Execute ad-hoc SQL text against the active session.
    RunAdhoc {
        /// Exact SQL text to classify and execute.
        text: String,
        /// Per-execution limits.
        opts: ExecOpts,
    },
    /// Cancel the currently running query.
    Cancel,
    /// Switch the active session's access mode.
    SwitchMode {
        /// Target access mode.
        to: AccessMode,
    },
    /// Update the session's idle-revert timeout.
    SetIdleRevert(Duration),
    /// Introspect schemas, tables, and columns on the active session.
    LoadSchema,
    /// Run periodic session maintenance (such as idle-revert checks).
    Tick,
    /// Terminate the front-end event loop.
    Quit,
    /// Write text to the system clipboard.
    ClipboardSet(String),
    /// Read text from the system clipboard for a pending paste operation.
    ClipboardGet {
        /// Paste parameters forwarded back on [`Message::ClipboardText`](crate::Message::ClipboardText).
        paste: PasteSpec,
    },
    /// Read a local SQL file into a new editor tab.
    OpenFile(PathBuf),
    /// Write CSV export contents to `path`, refusing to overwrite when `overwrite` is `false`.
    WriteExport {
        /// Destination file path.
        path: PathBuf,
        /// Serialized CSV contents.
        contents: String,
        /// Whether an existing file may be overwritten (`:export!`).
        overwrite: bool,
    },
    /// List filesystem entries matching `prefix` for palette path completion.
    CompletePath {
        /// Path prefix typed by the user (may begin with `~`).
        prefix: String,
    },
    /// Persist updated settings atomically to `settings.toml`.
    SaveSettings(Settings),
    /// Scan and load personal and shared saved-script libraries from disk.
    LoadLibraries,
    /// Trust a shared library pinned to the exact `approvals_src` reviewed by the user.
    Trust {
        /// Library directory path.
        lib_dir: PathBuf,
        /// Exact `approvals.toml` contents reviewed in the trust overlay.
        approvals_src: String,
    },
    /// Remove trust for a library directory or raw stored path.
    Untrust {
        /// Library directory or exact stored path to remove from the trust store.
        lib_dir: PathBuf,
    },
}
