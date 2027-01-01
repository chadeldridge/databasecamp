//! Side effects emitted by [`update`](crate::update()) and executed by the runtime.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use datagear::{AccessMode, ExecOpts};
use datapack::config::ConnectionProfile;
use datapack::script::Fingerprint;
use secrecy::{ExposeSecret, SecretString};

use crate::editor::TabId;
use crate::message::PasteSpec;
use crate::scripts::ApprovalDraft;
use crate::settings::Settings;

/// Impure operations requested by the pure state machine.
#[derive(Clone, Debug)]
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
    /// Execute a saved script from disk with validated variable inputs.
    RunScript {
        script_id: String,
        path: PathBuf,
        inputs: BTreeMap<String, SecretString>,
        opts: ExecOpts,
    },
    /// Re-prepare an edited script tab against the active dialect and check its approvals.
    CheckScript {
        tab: TabId,
        text: String,
        approved_fps: Vec<Fingerprint>,
    },
    /// Save an editor tab's text into a script library on disk.
    SaveScript {
        /// Root directory of the target script library.
        lib_dir: PathBuf,
        /// Relative `.sql` path inside `lib_dir`.
        rel: PathBuf,
        /// Buffer text to write.
        text: String,
        /// Editor tab being saved.
        tab: TabId,
    },
    /// Load recent query history entries from disk.
    LoadHistory,
    /// Prepare a saved script on disk against the active dialect for approval review.
    PrepareApproval {
        tab: TabId,
        script_id: String,
        path: PathBuf,
        lib_dir: PathBuf,
        profile: String,
        environment: Option<String>,
        mode: AccessMode,
    },
    /// Append an approval record to `<lib_dir>/approvals.toml` stamped with the current UTC time.
    WriteApproval {
        lib_dir: PathBuf,
        approval: ApprovalDraft,
    },
    /// Remove approvals matching `fingerprint` from `<lib_dir>/approvals.toml`.
    RevokeApproval {
        lib_dir: PathBuf,
        fingerprint: Fingerprint,
    },
}

impl PartialEq for Effect {
    #[rustfmt::skip]
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Connect { profile: a }, Self::Connect { profile: b }) => a == b,
            (Self::Disconnect, Self::Disconnect) | (Self::Cancel, Self::Cancel)
            | (Self::LoadSchema, Self::LoadSchema) | (Self::Tick, Self::Tick)
            | (Self::Quit, Self::Quit) | (Self::LoadLibraries, Self::LoadLibraries)
            | (Self::LoadHistory, Self::LoadHistory) => true,
            (Self::RunAdhoc { text: a, opts: ao }, Self::RunAdhoc { text: b, opts: bo }) => a == b && ao == bo,
            (Self::SwitchMode { to: a }, Self::SwitchMode { to: b }) => a == b,
            (Self::SetIdleRevert(a), Self::SetIdleRevert(b)) => a == b,
            (Self::ClipboardSet(a), Self::ClipboardSet(b))
            | (Self::CompletePath { prefix: a }, Self::CompletePath { prefix: b }) => a == b,
            (Self::ClipboardGet { paste: a }, Self::ClipboardGet { paste: b }) => a == b,
            (Self::OpenFile(a), Self::OpenFile(b))
            | (Self::Untrust { lib_dir: a }, Self::Untrust { lib_dir: b }) => a == b,
            (Self::WriteExport { path: ap, contents: ac, overwrite: ao }, Self::WriteExport { path: bp, contents: bc, overwrite: bo }) => ap == bp && ac == bc && ao == bo,
            (Self::SaveSettings(a), Self::SaveSettings(b)) => a == b,
            (Self::Trust { lib_dir: ad, approvals_src: asrc }, Self::Trust { lib_dir: bd, approvals_src: bsrc }) => ad == bd && asrc == bsrc,
            (Self::RunScript { script_id: ai, path: ap, inputs: ain, opts: ao }, Self::RunScript { script_id: bi, path: bp, inputs: bin, opts: bo }) => {
                ai == bi && ap == bp && ao == bo && ain.len() == bin.len()
                    && ain.iter().zip(bin).all(|((ak, av), (bk, bv))| ak == bk && av.expose_secret() == bv.expose_secret())
            }
            (Self::CheckScript { tab: at, text: ax, approved_fps: af }, Self::CheckScript { tab: bt, text: bx, approved_fps: bf }) => {
                at == bt && ax == bx && af == bf
            }
            (Self::SaveScript { lib_dir: al, rel: ar, text: at, tab: atab }, Self::SaveScript { lib_dir: bl, rel: br, text: bt, tab: btab }) => al == bl && ar == br && at == bt && atab == btab,
            (Self::PrepareApproval { tab: at, script_id: ai, path: ap, lib_dir: al, profile: apr, environment: ae, mode: am },
             Self::PrepareApproval { tab: bt, script_id: bi, path: bp, lib_dir: bl, profile: bpr, environment: be, mode: bm }) => {
                at == bt && ai == bi && ap == bp && al == bl && apr == bpr && ae == be && am == bm
            }
            (Self::WriteApproval { lib_dir: al, approval: a1 }, Self::WriteApproval { lib_dir: bl, approval: b1 }) => al == bl && a1 == b1,
            (Self::RevokeApproval { lib_dir: al, fingerprint: af }, Self::RevokeApproval { lib_dir: bl, fingerprint: bf }) => al == bl && af == bf,
            _ => false,
        }
    }
}
