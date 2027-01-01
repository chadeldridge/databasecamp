//! Async effect runtime executing [`Effect`]s against DataPack [`Session`]s.

pub mod clipboard;

pub use clipboard::{Clipboard, ClipboardError, MemoryClipboard, SystemClipboard};

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use datagear::{AccessMode, Canceller, Dialect, ExecOpts};
use datapack::config::ConnectionProfile;
use datapack::guard::App;
use datapack::history::{
    HistoryEntry, HistoryOutcome, HistoryStore, HistoryVar, format_utc, history_vars,
};
use datapack::script::{
    Approval, Fingerprint, LoadedLibrary, TrustStore, add_approval, all_effective_approvals,
    library_refs, load_library, load_script, personal_library_dir, prepare, read_approvals_src,
    revoke_approvals, save_script,
};
use datapack::session::{RunOutcome, Session, SessionContext, SessionError};
use secrecy::SecretString;
use tokio::runtime::Handle;
use tokio::sync::{Mutex as AsyncMutex, mpsc};

use crate::editor::TabId;
use crate::effect::Effect;
use crate::message::{Message, ModeChangeReason};
use crate::scripts::{ApproveField, ApproveState};
use crate::settings::{Settings, default_settings_path, parse_settings, render_settings};
use crate::state::{ConnInfo, ScriptCheck};

const NOT_CONNECTED: &str = "not connected";
const APPROVALS_CHANGED_MSG: &str =
    "approvals.toml changed while you were reviewing it; review again";
const MAX_PATH_COMPLETIONS: usize = 200;
const HISTORY_RECENT_LIMIT: usize = 1000;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Executes [`Effect`]s asynchronously on a Tokio runtime and reports results as [`Message`]s.
///
/// The active [`Canceller`] and [`Dialect`] are stored in separate synchronous slots so
/// [`Effect::Cancel`] and dialect lookups never wait on the async session lock held by a
/// running query.
#[derive(Clone)]
pub struct Runtime {
    handle: Handle,
    ctx: Arc<SessionContext>,
    app: App,
    session: Arc<AsyncMutex<Option<Session>>>,
    canceller: Arc<StdMutex<Option<Arc<dyn Canceller>>>>,
    dialect: Arc<StdMutex<Option<Arc<dyn Dialect>>>>,
    clipboard: Arc<StdMutex<Box<dyn Clipboard>>>,
    settings_path: Option<PathBuf>,
    trust_path: Option<PathBuf>,
    history_path: Option<PathBuf>,
}

impl fmt::Debug for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dialect_id = self.dialect().map(|d| d.id());
        let has_canceller = read_slot(&self.canceller).is_some();
        f.debug_struct("Runtime")
            .field("app", &self.app)
            .field("ctx", &self.ctx)
            .field("has_canceller", &has_canceller)
            .field("dialect", &dialect_id)
            .finish_non_exhaustive()
    }
}

impl Runtime {
    /// Creates a new effect runtime bound to `handle`, `ctx`, and `app`.
    #[must_use]
    pub fn new(handle: Handle, ctx: SessionContext, app: App) -> Self {
        Self {
            handle,
            ctx: Arc::new(ctx),
            app,
            session: Arc::new(AsyncMutex::new(None)),
            canceller: Arc::new(StdMutex::new(None)),
            dialect: Arc::new(StdMutex::new(None)),
            clipboard: Arc::new(StdMutex::new(Box::new(SystemClipboard::new()))),
            settings_path: default_settings_path(),
            trust_path: TrustStore::default_path(),
            history_path: None,
        }
    }

    /// Overrides the query history file path used for recording and browsing runs.
    #[must_use]
    pub fn with_history_path(mut self, path: Option<PathBuf>) -> Self {
        self.history_path = path;
        self
    }

    /// Overrides the trust store path used for script library trust operations (for tests).
    #[must_use]
    pub fn with_trust_path(mut self, path: Option<PathBuf>) -> Self {
        self.trust_path = path;
        self
    }

    /// Overrides the destination path used when executing [`Effect::SaveSettings`].
    #[must_use]
    pub fn with_settings_path(mut self, path: Option<PathBuf>) -> Self {
        self.settings_path = path;
        self
    }

    /// Replaces the clipboard backend used to execute clipboard effects (for tests).
    #[must_use]
    pub fn with_clipboard(mut self, clipboard: Box<dyn Clipboard>) -> Self {
        self.clipboard = Arc::new(StdMutex::new(clipboard));
        self
    }

    /// Returns the SQL dialect of the active session, if connected.
    #[must_use]
    pub fn dialect(&self) -> Option<Arc<dyn Dialect>> {
        read_slot(&self.dialect)
    }

    /// Spawns asynchronous execution of `effect` without blocking the caller.
    ///
    /// Result messages, if any, are sent to `tx`. Send errors are ignored if the
    /// receiver has already been dropped during shutdown.
    pub fn spawn(&self, effect: Effect, tx: mpsc::UnboundedSender<Message>) {
        let rt = self.clone();
        self.handle.spawn(async move {
            rt.execute(effect, tx).await;
        });
    }

    async fn execute(&self, effect: Effect, tx: mpsc::UnboundedSender<Message>) {
        match effect {
            Effect::Connect { profile } => self.connect(profile, &tx).await,
            Effect::Disconnect => {
                self.close_session("disconnect").await;
                let _ = tx.send(Message::Disconnected);
            }
            Effect::RunAdhoc { text, opts } => self.run_adhoc(&text, opts, &tx).await,
            Effect::Cancel => self.cancel().await,
            Effect::SwitchMode { to } => self.switch_mode(to, &tx).await,
            Effect::SetIdleRevert(duration) => self.set_idle_revert(duration).await,
            Effect::LoadSchema => self.load_schema(&tx).await,
            Effect::Tick => self.tick(&tx).await,
            Effect::Quit => self.close_session("quit").await,
            Effect::ClipboardSet(text) => {
                let res = self
                    .clipboard
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set(&text);
                if res.is_err() {
                    let _ = tx.send(Message::ClipboardFailed { paste: None });
                }
            }
            Effect::ClipboardGet { paste } => {
                let msg = match self
                    .clipboard
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get()
                {
                    Ok(text) => Message::ClipboardText { text, paste },
                    Err(_) => Message::ClipboardFailed { paste: Some(paste) },
                };
                let _ = tx.send(msg);
            }
            Effect::OpenFile(path) => self.open_file(path, &tx).await,
            Effect::WriteExport {
                path,
                contents,
                overwrite,
            } => self.write_export(path, contents, overwrite, &tx).await,
            Effect::CompletePath { prefix } => complete_path(prefix, &tx).await,
            Effect::SaveSettings(settings) => self.save_settings(settings).await,
            Effect::LoadLibraries => self.load_libraries(&tx).await,
            Effect::Trust {
                lib_dir,
                approvals_src,
            } => self.trust_library(lib_dir, approvals_src, &tx).await,
            Effect::Untrust { lib_dir } => self.untrust_library(lib_dir, &tx).await,
            Effect::RunScript {
                script_id,
                path,
                inputs,
                opts,
            } => self.run_script(script_id, path, inputs, opts, &tx).await,
            Effect::CheckScript {
                tab,
                text,
                approved_fps,
            } => self.check_script(tab, &text, &approved_fps, &tx),
            Effect::SaveScript {
                lib_dir,
                rel,
                text,
                tab,
            } => self.save_script_file(lib_dir, rel, text, tab, &tx).await,
            Effect::LoadHistory => self.load_history(&tx).await,
            Effect::PrepareApproval { .. }
            | Effect::WriteApproval { .. }
            | Effect::RevokeApproval { .. } => self.handle_approval(effect, &tx).await,
        }
    }

    async fn connect(&self, profile: ConnectionProfile, tx: &mpsc::UnboundedSender<Message>) {
        let mut guard = self.session.lock().await;
        set_slot(&self.canceller, None);
        set_slot(&self.dialect, None);
        if let Some(prev) = guard.take()
            && let Err(err) = prev.close().await
        {
            tracing::warn!(error = %err, "failed to close previous session before reconnect");
        }

        match Session::open(&self.ctx, profile, self.app, Instant::now()).await {
            Ok(opened) => {
                set_slot(&self.canceller, Some(opened.canceller()));
                set_slot(&self.dialect, Some(opened.dialect()));
                let info = ConnInfo {
                    profile: opened.profile().name.clone(),
                    driver: opened.profile().driver.clone(),
                    environment: opened.profile().environment.clone(),
                    mode: opened.mode(),
                    max_mode: opened.profile().max_mode,
                };
                *guard = Some(opened);
                drop(guard);
                let _ = tx.send(Message::Connected(info));
            }
            Err(err) => {
                drop(guard);
                let _ = tx.send(Message::ConnectFailed(err.to_string()));
            }
        }
    }

    async fn close_session(&self, reason: &'static str) {
        let prev = {
            let mut guard = self.session.lock().await;
            set_slot(&self.canceller, None);
            set_slot(&self.dialect, None);
            guard.take()
        };
        if let Some(prev) = prev
            && let Err(err) = prev.close().await
        {
            tracing::warn!(error = %err, reason, "failed to close session");
        }
    }

    async fn run_adhoc(&self, text: &str, opts: ExecOpts, tx: &mpsc::UnboundedSender<Message>) {
        let mut guard = self.session.lock().await;
        let Some(active) = guard.as_mut() else {
            drop(guard);
            let _ = tx.send(Message::RunFailed(NOT_CONNECTED.to_owned()));
            return;
        };

        let (before, started) = (active.mode(), Instant::now());
        let res = active.run_adhoc(text, opts, started).await;
        let after = active.mode();
        let entry = active.profile().history.then(|| {
            build_history_entry(
                &active.profile().name,
                after,
                text.to_owned(),
                None,
                &res,
                started.elapsed(),
            )
        });
        drop(guard);

        if after != before {
            let _ = tx.send(Message::ModeChanged {
                mode: after,
                reason: ModeChangeReason::IdleRevert,
            });
        }
        let msg = match res {
            Ok(outcome) => Message::RunFinished(outcome),
            Err(err) => Message::RunFailed(err.to_string()),
        };
        self.finish_with_history(tx, msg, entry).await;
    }

    async fn run_script(
        &self,
        script_id: String,
        path: PathBuf,
        inputs: BTreeMap<String, SecretString>,
        opts: ExecOpts,
        tx: &mpsc::UnboundedSender<Message>,
    ) {
        let (res, entry) = self.exec_script(&script_id, path, &inputs, opts, tx).await;
        let msg = match res {
            Ok(outcome) => Message::ScriptRunFinished { script_id, outcome },
            Err(error) => Message::ScriptRunFailed { script_id, error },
        };
        self.finish_with_history(tx, msg, entry).await;
    }

    fn check_script(
        &self,
        tab: TabId,
        text: &str,
        approved_fps: &[Fingerprint],
        tx: &mpsc::UnboundedSender<Message>,
    ) {
        let check = match self.dialect() {
            None => ScriptCheck::NoApprovals,
            Some(dialect) => match load_script(text, dialect.as_ref())
                .and_then(|loaded| prepare(loaded, dialect.as_ref()))
            {
                Ok(prepared) if approved_fps.contains(prepared.fingerprint()) => {
                    ScriptCheck::Applies
                }
                Ok(_) if !approved_fps.is_empty() => ScriptCheck::NoLongerApplies,
                Ok(_) => ScriptCheck::NoApprovals,
                Err(err) => ScriptCheck::Invalid(err.to_string()),
            },
        };
        let _ = tx.send(Message::ScriptChecked { tab, check });
    }

    async fn exec_script(
        &self,
        script_id: &str,
        path: PathBuf,
        inputs: &BTreeMap<String, SecretString>,
        opts: ExecOpts,
        tx: &mpsc::UnboundedSender<Message>,
    ) -> (Result<RunOutcome, String>, Option<HistoryEntry>) {
        let Some(dialect) = self.dialect() else {
            return (Err(NOT_CONNECTED.to_owned()), None);
        };
        let (sp, tp) = (self.settings_path.clone(), self.trust_path.clone());
        let prep = tokio::task::spawn_blocking(move || {
            let src =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let (libs, _) = load_all_libraries(sp.as_deref(), tp.as_deref());
            let loaded = load_script(&src, dialect.as_ref()).map_err(|e| e.to_string())?;
            let prepared = prepare(loaded, dialect.as_ref()).map_err(|e| e.to_string())?;
            Ok::<_, String>((prepared, all_effective_approvals(&libs)))
        })
        .await
        .map_err(|e| format!("script load task failed: {e}"))
        .and_then(|inner| inner);
        let (prepared, approvals) = match prep {
            Ok(pair) => pair,
            Err(err) => return (Err(err), None),
        };
        let mut guard = self.session.lock().await;
        let Some(active) = guard.as_mut() else {
            return (Err(NOT_CONNECTED.to_owned()), None);
        };
        let (before, started) = (active.mode(), Instant::now());
        let res = active
            .run_script(&prepared, inputs, &approvals, opts, started)
            .await;
        let after = active.mode();
        let entry = active.profile().history.then(|| {
            let vars = history_vars(&prepared.script().file.vars, inputs);
            let meta = (
                script_id.to_owned(),
                prepared.fingerprint().to_string(),
                vars,
            );
            build_history_entry(
                &active.profile().name,
                after,
                prepared.sql().to_owned(),
                Some(meta),
                &res,
                started.elapsed(),
            )
        });
        drop(guard);
        if after != before {
            let _ = tx.send(Message::ModeChanged {
                mode: after,
                reason: ModeChangeReason::IdleRevert,
            });
        }
        (res.map_err(|e| e.to_string()), entry)
    }

    async fn finish_with_history(
        &self,
        tx: &mpsc::UnboundedSender<Message>,
        msg: Message,
        entry: Option<HistoryEntry>,
    ) {
        let write_err = match (self.history_path.clone(), entry) {
            (Some(path), Some(e)) => {
                match tokio::task::spawn_blocking(move || HistoryStore::open(path).append(&e)).await
                {
                    Ok(Ok(())) => None,
                    Ok(Err(err)) => Some(format!("history write failed: {err}")),
                    Err(err) => Some(format!("history write task failed: {err}")),
                }
            }
            _ => None,
        };
        let _ = tx.send(msg);
        if let Some(err) = write_err {
            let _ = tx.send(Message::SetStatus(err));
        }
    }

    async fn load_history(&self, tx: &mpsc::UnboundedSender<Message>) {
        let Some(path) = self.history_path.clone() else {
            let _ = tx.send(Message::HistoryLoaded(Vec::new()));
            return;
        };
        let res = tokio::task::spawn_blocking(move || {
            HistoryStore::open(path).recent(HISTORY_RECENT_LIMIT)
        })
        .await
        .map_err(|e| format!("history load task failed: {e}"))
        .and_then(|r| r.map_err(|e| format!("failed to read history: {e}")));
        let entries = res.unwrap_or_else(|err| {
            let _ = tx.send(Message::SetStatus(err));
            Vec::new()
        });
        let _ = tx.send(Message::HistoryLoaded(entries));
    }

    async fn cancel(&self) {
        if let Some(handle) = read_slot(&self.canceller)
            && let Err(err) = handle.cancel().await
        {
            tracing::warn!(error = %err, "query cancel request failed");
        }
    }

    async fn switch_mode(&self, to: AccessMode, tx: &mpsc::UnboundedSender<Message>) {
        let mut guard = self.session.lock().await;
        let Some(active) = guard.as_mut() else {
            drop(guard);
            let _ = tx.send(Message::ModeFailed(NOT_CONNECTED.to_owned()));
            return;
        };

        let msg = match active.switch_mode(to, Instant::now()).await {
            Ok(()) => Message::ModeChanged {
                mode: active.mode(),
                reason: ModeChangeReason::User,
            },
            Err(err) => Message::ModeFailed(err.to_string()),
        };
        drop(guard);
        let _ = tx.send(msg);
    }

    async fn set_idle_revert(&self, duration: Duration) {
        let mut guard = self.session.lock().await;
        if let Some(active) = guard.as_mut() {
            active.set_idle_revert(duration);
        }
    }

    async fn load_schema(&self, tx: &mpsc::UnboundedSender<Message>) {
        let mut guard = self.session.lock().await;
        let Some(active) = guard.as_mut() else {
            drop(guard);
            let _ = tx.send(Message::SchemaFailed(NOT_CONNECTED.to_owned()));
            return;
        };

        let msg = match active.introspect().await {
            Ok(tree) => Message::SchemaLoaded(tree),
            Err(err) => Message::SchemaFailed(err.to_string()),
        };
        drop(guard);
        let _ = tx.send(msg);
    }

    async fn tick(&self, tx: &mpsc::UnboundedSender<Message>) {
        let mut guard = self.session.lock().await;
        let Some(active) = guard.as_mut() else {
            return;
        };

        let msg = match active.tick(Instant::now()).await {
            Ok(Some(mode)) => Some(Message::ModeChanged {
                mode,
                reason: ModeChangeReason::IdleRevert,
            }),
            Ok(None) => None,
            Err(err) => Some(Message::ModeFailed(err.to_string())),
        };
        drop(guard);
        if let Some(msg) = msg {
            let _ = tx.send(msg);
        }
    }

    async fn open_file(&self, path: std::path::PathBuf, tx: &mpsc::UnboundedSender<Message>) {
        let read_path = path.clone();
        let res = tokio::task::spawn_blocking(move || std::fs::read_to_string(&read_path)).await;
        let msg = match res {
            Ok(Ok(text)) => Message::FileOpened { path, text },
            Ok(Err(err)) => Message::FileError {
                error: format!("{}: {err}", path.display()),
                path,
            },
            Err(err) => Message::FileError {
                error: format!("{}: {err}", path.display()),
                path,
            },
        };
        let _ = tx.send(msg);
    }

    async fn write_export(
        &self,
        path: std::path::PathBuf,
        contents: String,
        overwrite: bool,
        tx: &mpsc::UnboundedSender<Message>,
    ) {
        let write_path = path.clone();
        let res = tokio::task::spawn_blocking(move || {
            use std::io::Write as _;

            let mut opts = std::fs::OpenOptions::new();
            opts.write(true)
                .create_new(!overwrite)
                .create(true)
                .truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                opts.mode(0o600);
            }
            let mut file = opts.open(&write_path)?;
            file.write_all(contents.as_bytes())?;
            Ok::<usize, std::io::Error>(crate::export::count_csv_rows(&contents))
        })
        .await;
        let msg = match res {
            Ok(Ok(rows)) => Message::ExportDone { path, rows },
            Ok(Err(err)) if !overwrite && err.kind() == std::io::ErrorKind::AlreadyExists => {
                Message::ExportFailed {
                    path,
                    error: "file exists; use :export! to overwrite".to_owned(),
                }
            }
            Ok(Err(err)) => Message::ExportFailed {
                error: format!("{}: {err}", path.display()),
                path,
            },
            Err(err) => Message::ExportFailed {
                error: format!("{}: {err}", path.display()),
                path,
            },
        };
        let _ = tx.send(msg);
    }

    async fn save_settings(&self, settings: Settings) {
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        let res =
            tokio::task::spawn_blocking(move || write_settings_atomic(&path, &settings)).await;
        match res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!(error = %err, "failed to save settings.toml"),
            Err(err) => tracing::warn!(error = %err, "settings save task failed"),
        }
    }

    async fn save_script_file(
        &self,
        lib_dir: PathBuf,
        rel: PathBuf,
        text: String,
        tab: TabId,
        tx: &mpsc::UnboundedSender<Message>,
    ) {
        let settings_path = self.settings_path.clone();
        let res = tokio::task::spawn_blocking(move || {
            let label = library_label_for_dir(&lib_dir, settings_path.as_deref());
            save_script(&lib_dir, &rel, &text)?;
            Ok::<String, datapack::script::ScriptError>(script_id_for(&label, &rel))
        })
        .await;
        let msg = match res {
            Ok(Ok(id)) => Message::ScriptSaved { tab, id },
            Ok(Err(err)) => Message::ScriptSaveFailed {
                tab,
                error: err.to_string(),
            },
            Err(err) => Message::ScriptSaveFailed {
                tab,
                error: format!("save task failed: {err}"),
            },
        };
        let _ = tx.send(msg);
    }

    async fn load_libraries(&self, tx: &mpsc::UnboundedSender<Message>) {
        let settings_path = self.settings_path.clone();
        let trust_path = self.trust_path.clone();
        let res = tokio::task::spawn_blocking(move || {
            load_all_libraries(settings_path.as_deref(), trust_path.as_deref())
        })
        .await;
        match res {
            Ok((libs, warning)) => {
                if let Some(msg) = warning {
                    let _ = tx.send(Message::SetStatus(msg));
                }
                let _ = tx.send(Message::LibrariesLoaded(libs));
            }
            Err(err) => {
                tracing::warn!(error = %err, "script library load task failed");
                let _ = tx.send(Message::SetStatus(format!(
                    "failed to load script libraries: {err}"
                )));
                let _ = tx.send(Message::LibrariesLoaded(Vec::new()));
            }
        }
    }

    async fn trust_library(
        &self,
        lib_dir: PathBuf,
        src: String,
        tx: &mpsc::UnboundedSender<Message>,
    ) {
        let trust_path = self.trust_path.clone();
        let display = lib_dir.display().to_string();
        let res = tokio::task::spawn_blocking(move || {
            let cur = read_approvals_src(&lib_dir)
                .map_err(|e| format!("failed to read approvals.toml: {e}"))?;
            if cur.as_deref() != Some(src.as_str()) {
                return Err(APPROVALS_CHANGED_MSG.to_owned());
            }
            open_trust_store(trust_path.as_deref())?
                .trust(&lib_dir, &src)
                .map_err(|e| format!("failed to trust library: {e}"))
        })
        .await;
        match res {
            Ok(Ok(())) => {
                let _ = tx.send(Message::SetStatus(format!("trusted {display}")));
                self.load_libraries(tx).await;
            }
            Ok(Err(err)) => {
                let _ = tx.send(Message::TrustFailed(err));
            }
            Err(err) => {
                let _ = tx.send(Message::TrustFailed(format!("trust task failed: {err}")));
            }
        }
    }

    async fn untrust_library(&self, lib_dir: PathBuf, tx: &mpsc::UnboundedSender<Message>) {
        let trust_path = self.trust_path.clone();
        let display = lib_dir.display().to_string();
        let res = tokio::task::spawn_blocking(move || {
            let mut store = open_trust_store(trust_path.as_deref())?;
            let mut removed = store
                .untrust_path(&lib_dir)
                .map_err(|e| format!("failed to untrust library: {e}"))?;
            if !removed
                && let Ok(canon) = std::fs::canonicalize(&lib_dir)
                && canon != lib_dir
            {
                removed = store
                    .untrust_path(&canon)
                    .map_err(|e| format!("failed to untrust library: {e}"))?;
            }
            Ok(removed)
        })
        .await;
        match res {
            Ok(Ok(true)) => {
                let _ = tx.send(Message::SetStatus(format!("removed trust for {display}")));
                self.load_libraries(tx).await;
            }
            Ok(Ok(false)) => {
                let _ = tx.send(Message::SetStatus(format!(
                    "library is not trusted: {display}"
                )));
            }
            Ok(Err(err)) => {
                let _ = tx.send(Message::TrustFailed(err));
            }
            Err(err) => {
                let _ = tx.send(Message::TrustFailed(format!("untrust task failed: {err}")));
            }
        }
    }

    async fn handle_approval(&self, effect: Effect, tx: &mpsc::UnboundedSender<Message>) {
        use Effect::{PrepareApproval, RevokeApproval, WriteApproval};
        let d = self.dialect();
        let res = tokio::task::spawn_blocking(move || match effect {
            PrepareApproval {
                tab,
                script_id,
                path,
                lib_dir,
                profile,
                environment,
                mode,
            } => {
                let d = d.ok_or_else(|| (Some(tab), NOT_CONNECTED.into()))?;
                let src = std::fs::read_to_string(&path)
                    .map_err(|e| (Some(tab), format!("{}: {e}", path.display())))?;
                let p = load_script(&src, d.as_ref())
                    .and_then(|l| prepare(l, d.as_ref()))
                    .map_err(|e| (Some(tab), e.to_string()))?;
                Ok(Message::ApprovalPrepared(ApproveState {
                    script_id,
                    lib_dir,
                    sql: p.sql().into(),
                    statements: p.statements().to_vec(),
                    vars: p.script().file.vars.clone(),
                    fingerprint: p.fingerprint().clone(),
                    modes: vec![mode],
                    connections: vec![profile],
                    environments: environment.into_iter().collect(),
                    approved_by: default_approved_by(),
                    note: String::new(),
                    focus: ApproveField::Modes,
                    confirm: false,
                }))
            }
            WriteApproval { lib_dir, approval } => {
                let approved_at = format_utc(SystemTime::now())
                    .parse()
                    .map_err(|e| (None, format!("invalid UTC timestamp: {e}")))?;
                let stamped = Approval {
                    script: approval.script,
                    fingerprint: approval.fingerprint,
                    modes: approval.modes,
                    connections: approval.connections,
                    environments: approval.environments,
                    approved_by: approval.approved_by,
                    approved_at,
                    note: approval.note,
                    signature: None,
                };
                add_approval(&lib_dir, stamped).map_err(|e| (None, e.to_string()))?;
                Ok(Message::ApprovalWritten {
                    shared: is_shared(&lib_dir),
                    lib_dir,
                })
            }
            RevokeApproval {
                lib_dir,
                fingerprint,
            } => {
                let removed = revoke_approvals(&lib_dir, &fingerprint)
                    .map_err(|e| (None, e.to_string()))?
                    .0;
                Ok(Message::ApprovalRevoked { removed })
            }
            _ => unreachable!(),
        })
        .await;
        let msg = match res {
            Ok(Ok(m)) => m,
            Ok(Err((Some(tab), error))) => Message::ScriptSaveFailed { tab, error },
            Ok(Err((None, e))) => Message::ApprovalFailed(e),
            Err(e) => Message::ApprovalFailed(format!("approval task failed: {e}")),
        };
        let _ = tx.send(msg);
    }
}

fn default_approved_by() -> String {
    let git = std::process::Command::new("git")
        .args(["config", "user.name"])
        .output()
        .ok();
    let from_git = git
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok());
    from_git
        .or_else(|| std::env::var("USER").ok())
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

fn is_shared(lib_dir: &Path) -> bool {
    let Some(p) = personal_library_dir() else {
        return true;
    };
    let (a, b) = (
        std::fs::canonicalize(&p).ok(),
        std::fs::canonicalize(lib_dir).ok(),
    );
    p != lib_dir && a.zip(b).is_none_or(|(x, y)| x != y)
}

fn build_history_entry(
    connection: &str,
    mode: AccessMode,
    sql: String,
    script: Option<(String, String, Vec<HistoryVar>)>,
    res: &Result<RunOutcome, SessionError>,
    elapsed: Duration,
) -> HistoryEntry {
    let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
    let (login_mode, approved_by, verified, outcome, elapsed_ms) = match res {
        Ok(out) => {
            let rows = out.results.iter().fold(0_u64, |acc, r| {
                let n = r.total_rows.or(r.rows_affected);
                acc.saturating_add(
                    n.unwrap_or_else(|| u64::try_from(r.rows.len()).unwrap_or(u64::MAX)),
                )
            });
            let (by, ver) = out.approval.as_ref().map_or((None, None), |a| {
                (Some(a.approved_by.clone()), Some(a.verified))
            });
            (
                out.login_mode,
                by,
                ver,
                HistoryOutcome::Ok { rows },
                ms(out.elapsed),
            )
        }
        Err(SessionError::Denied(d)) => (
            mode,
            None,
            None,
            HistoryOutcome::Denied {
                reason: d.to_string(),
            },
            ms(elapsed),
        ),
        Err(err) => (
            mode,
            None,
            None,
            HistoryOutcome::Error {
                message: err.to_string(),
            },
            ms(elapsed),
        ),
    };
    let (script_id, fingerprint, vars) =
        script.map_or((None, None, Vec::new()), |(s, f, v)| (Some(s), Some(f), v));
    HistoryEntry {
        at: format_utc(SystemTime::now()),
        connection: connection.to_owned(),
        login_mode,
        sql,
        script: script_id,
        fingerprint,
        approved_by,
        verified,
        vars,
        outcome,
        elapsed_ms,
    }
}

fn open_trust_store(trust_path: Option<&Path>) -> Result<TrustStore, String> {
    let Some(path) = trust_path else {
        return Err("could not determine trust store path".to_owned());
    };
    let personal_dir = personal_library_dir();
    TrustStore::open(path, personal_dir.as_deref())
        .map_err(|e| format!("failed to open trust store: {e}"))
}

fn library_label_for_dir(lib_dir: &Path, settings_path: Option<&Path>) -> String {
    let personal_dir = personal_library_dir();
    let shared_dirs = load_shared_library_dirs(settings_path);
    let refs = library_refs(personal_dir.as_deref(), &shared_dirs);
    let canon = std::fs::canonicalize(lib_dir).ok();
    refs.into_iter()
        .find(|r| {
            r.dir == lib_dir
                || canon
                    .as_ref()
                    .is_some_and(|c| std::fs::canonicalize(&r.dir).ok().as_ref() == Some(c))
        })
        .map_or_else(
            || {
                lib_dir.file_name().map_or_else(
                    || "library".to_owned(),
                    |n| n.to_string_lossy().into_owned(),
                )
            },
            |r| r.label,
        )
}

fn script_id_for(label: &str, rel: &Path) -> String {
    let stem = rel.with_extension("");
    let parts: Vec<String> = stem
        .components()
        .filter_map(|c| {
            if let std::path::Component::Normal(s) = c {
                Some(s.to_string_lossy().into_owned())
            } else {
                None
            }
        })
        .collect();
    format!("{label}/{}", parts.join("/"))
}

fn load_all_libraries(
    settings_path: Option<&Path>,
    trust_path: Option<&Path>,
) -> (Vec<LoadedLibrary>, Option<String>) {
    let personal_dir = personal_library_dir();
    let shared_dirs = load_shared_library_dirs(settings_path);
    let refs = library_refs(personal_dir.as_deref(), &shared_dirs);

    let (store, warning) = match trust_path {
        Some(trust_path) => match TrustStore::open(trust_path, personal_dir.as_deref()) {
            Ok(store) => (store, None),
            Err(err) => {
                tracing::warn!(error = %err, "failed to open trust store; treating libraries as untrusted");
                let warning = format!(
                    "could not open trust store ({err}); script libraries treated as untrusted"
                );
                (TrustStore::empty(trust_path, None), Some(warning))
            }
        },
        None => (TrustStore::empty(Path::new(""), None), None),
    };
    let libs = refs.iter().map(|lib| load_library(lib, &store)).collect();
    (libs, warning)
}

fn load_shared_library_dirs(settings_path: Option<&Path>) -> Vec<PathBuf> {
    let Some(path) = settings_path else {
        return Vec::new();
    };
    let label = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("settings.toml");
    let src = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "failed to read settings.toml for script libraries");
            return Vec::new();
        }
    };
    match parse_settings(&src, label) {
        Ok(settings) => {
            let dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            settings.library_dirs(dir)
        }
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "failed to parse settings.toml for script libraries");
            Vec::new()
        }
    }
}

fn write_settings_atomic(path: &std::path::Path, settings: &Settings) -> std::io::Result<()> {
    use std::io::Write as _;

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(parent)?;
    let contents = render_settings(settings);
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("settings.toml");
    let tmp = parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));

    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let write_res = (|| -> std::io::Result<()> {
        let mut file = opts.open(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_res
}

async fn complete_path(prefix: String, tx: &mpsc::UnboundedSender<Message>) {
    let lookup = prefix.clone();
    let entries = tokio::task::spawn_blocking(move || list_path_completions(&lookup))
        .await
        .unwrap_or_default();
    let _ = tx.send(Message::PathCompletions { prefix, entries });
}

fn list_path_completions(prefix: &str) -> Vec<String> {
    let expanded = expand_tilde(prefix);
    let (search_dir, out_dir, file_prefix) = split_path_prefix(&expanded);
    let Ok(read_dir) = std::fs::read_dir(search_dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(file_prefix) {
            continue;
        }
        let suffix = if entry.path().is_dir() { "/" } else { "" };
        entries.push(format!("{out_dir}{name}{suffix}"));
    }
    entries.sort();
    entries.truncate(MAX_PATH_COMPLETIONS);
    entries
}

fn expand_tilde(prefix: &str) -> String {
    let rest = if prefix == "~" {
        Some("")
    } else {
        prefix.strip_prefix("~/")
    };
    let Some(rest) = rest else {
        return prefix.to_owned();
    };
    let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) else {
        return prefix.to_owned();
    };
    let home = home.to_string_lossy();
    let base = home.trim_end_matches('/');
    format!("{base}/{rest}")
}

fn split_path_prefix(expanded: &str) -> (&str, &str, &str) {
    expanded.rfind('/').map_or((".", "", expanded), |idx| {
        let search_dir = if idx == 0 { "/" } else { &expanded[..idx] };
        (search_dir, &expanded[..=idx], &expanded[idx + 1..])
    })
}

fn read_slot<T: Clone>(slot: &StdMutex<Option<T>>) -> Option<T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn set_slot<T>(slot: &StdMutex<Option<T>>, value: Option<T>) {
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = value;
}
