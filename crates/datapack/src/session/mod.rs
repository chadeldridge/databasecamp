//! Live database sessions with mode-aware logins and read-only guard control.

mod cancel;
mod connect;
mod run;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use datagear::template::ValueError;
use datagear::{
    AccessMode, Canceller, Classified, ConnectConfig, Connection, Dialect, Driver, DriverError,
    SchemaTree, StatementResult,
};
use thiserror::Error;

use cancel::ProxyCanceller;
use connect::{build_connect_config, connect_guarded, open_connection, validate_host};

use crate::config::ConnectionProfile;
use crate::credential::{ResolveError, SecretStore, StoreError, resolve};
use crate::guard::{App, ModeError, ModeState, RunDenied, classify_checked};
use crate::registry::GearRegistry;
use crate::script::{Fingerprint, ScriptError};
use crate::tunnel::{Tunnel, TunnelError};

/// Shared environment needed to open and manage database sessions.
#[derive(Clone)]
pub struct SessionContext {
    pub registry: GearRegistry,
    pub secrets: Arc<dyn SecretStore>,
    pub vault: Option<Arc<dyn SecretStore>>,
    pub idle_revert: Duration,
    pub runtime_dir: PathBuf,
}

impl fmt::Debug for SessionContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionContext")
            .field("registry", &self.registry)
            .field("secrets", &"<SecretStore>")
            .field("vault", &self.vault.as_ref().map(|_| "<SecretStore>"))
            .field("idle_revert", &self.idle_revert)
            .field("runtime_dir", &self.runtime_dir)
            .finish()
    }
}

/// Returns the default runtime directory for `dbc`, without touching disk.
#[must_use]
pub fn default_runtime_dir() -> Option<PathBuf> {
    let dirs = crate::paths::project_dirs()?;
    Some(
        dirs.runtime_dir()
            .map_or_else(|| dirs.cache_dir().join("run"), Path::to_path_buf),
    )
}

/// Result of running a query or script inside a session.
#[derive(Clone, Debug)]
pub struct RunOutcome {
    pub results: Vec<StatementResult>,
    pub statements: Vec<Classified>,
    pub login_mode: AccessMode,
    pub approval: Option<ApprovalUsed>,
    pub elapsed: Duration,
}

/// Details of the script approval used for a run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ApprovalUsed {
    pub fingerprint: Fingerprint,
    pub approved_by: String,
    pub verified: bool,
}

/// Errors returned when opening, managing, or executing on a [`Session`].
///
/// `Debug` and `Display` never include passwords or secret material.
#[derive(Debug, Error)]
pub enum SessionError {
    #[error(transparent)]
    Denied(#[from] RunDenied),
    #[error(transparent)]
    Mode(#[from] ModeError),
    #[error(transparent)]
    Credential(#[from] StoreError),
    #[error(transparent)]
    Driver(#[from] DriverError),
    #[error(transparent)]
    Tunnel(#[from] TunnelError),
    #[error("unknown driver `{0}`")]
    UnknownDriver(String),
    #[error(transparent)]
    Template(#[from] ValueError),
    #[error("credential kind `{0}` is not supported yet")]
    UnsupportedCredential(&'static str),
    #[error("invalid session configuration: {0}")]
    Config(String),
    #[error(transparent)]
    Script(#[from] ScriptError),
}

impl From<ResolveError> for SessionError {
    fn from(err: ResolveError) -> Self {
        match err {
            ResolveError::Store(e) => Self::Credential(e),
            ResolveError::Unsupported(kind) => Self::UnsupportedCredential(kind),
        }
    }
}

/// A live database session enforcing access modes, per-mode logins, and the
/// database read-only guard.
pub struct Session {
    app: App,
    profile: ConnectionProfile,
    mode_state: ModeState,
    idle_revert: Duration,
    driver: Arc<dyn Driver>,
    dialect: Arc<dyn Dialect>,
    connect_cfg: ConnectConfig,
    secrets: Arc<dyn SecretStore>,
    vault: Option<Arc<dyn SecretStore>>,
    conn: Box<dyn Connection>,
    canceller: Arc<ProxyCanceller>,
    tunnel: Option<Tunnel>,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("profile", &self.profile.name)
            .field("mode", &self.mode_state.current())
            .field("idle_revert", &self.idle_revert)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Opens a live database session for `profile` under `app`'s mode rules.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError`] on unknown driver, invalid mode or host config,
    /// credential failure, SSH tunnel failure, or driver connect/guard failure.
    pub async fn open(
        ctx: &SessionContext,
        profile: ConnectionProfile,
        app: App,
        now: Instant,
    ) -> Result<Self, SessionError> {
        let _ = now;
        let driver = ctx
            .registry
            .driver(&profile.driver)
            .ok_or_else(|| SessionError::UnknownDriver(profile.driver.clone()))?;
        let mode_state = match app {
            App::Scout => ModeState::locked(AccessMode::View),
            App::Studio => ModeState::new(profile.default_mode, profile.max_mode)?,
        };
        let host = validate_host(&profile)?;
        let mode = mode_state.current();
        let creds = resolve(
            profile.credential_for(mode),
            ctx.secrets.as_ref(),
            ctx.vault.as_deref(),
        )?;
        let (connect_cfg, tunnel) = build_connect_config(
            &profile,
            host,
            driver.default_port(),
            &ctx.runtime_dir,
            ctx.secrets.as_ref(),
            ctx.vault.as_deref(),
        )
        .await?;
        let conn = connect_guarded(
            driver.as_ref(),
            &connect_cfg,
            &creds,
            profile.db_guard && mode == AccessMode::View,
        )
        .await?;
        let canceller = Arc::new(ProxyCanceller::new(conn.canceller()));
        let dialect = driver.dialect();

        Ok(Self {
            app,
            profile,
            mode_state,
            idle_revert: ctx.idle_revert,
            driver,
            dialect,
            connect_cfg,
            secrets: Arc::clone(&ctx.secrets),
            vault: ctx.vault.clone(),
            conn,
            canceller,
            tunnel,
        })
    }

    /// The connection profile this session was opened with.
    #[must_use]
    pub fn profile(&self) -> &ConnectionProfile {
        &self.profile
    }

    /// The session's current access mode.
    #[must_use]
    pub fn mode(&self) -> AccessMode {
        self.mode_state.current()
    }

    /// Whether switching to `to` escalates beyond the current mode and needs confirmation.
    #[must_use]
    pub fn needs_confirmation(&self, to: AccessMode) -> bool {
        self.mode_state.needs_confirmation(to)
    }

    /// Switches the session to `to`, recording activity at `now`.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError::Mode`] if disallowed, or credential/driver errors
    /// if reconnecting or updating the guard fails.
    pub async fn switch_mode(&mut self, to: AccessMode, now: Instant) -> Result<(), SessionError> {
        let old_mode = self.mode_state.current();
        let next_state = self.mode_state.clone().switch(to, now)?;
        let new_mode = next_state.current();
        self.apply_mode_transition(old_mode, new_mode, next_state)
            .await
    }

    /// Updates the idle timeout before an elevated mode reverts to default.
    pub fn set_idle_revert(&mut self, idle: Duration) {
        self.idle_revert = idle;
    }

    /// Reverts an elevated session if `idle_revert` has elapsed, returning the new mode.
    ///
    /// # Errors
    ///
    /// Returns credential or driver errors if reconnecting or updating the guard fails.
    pub async fn tick(&mut self, now: Instant) -> Result<Option<AccessMode>, SessionError> {
        let old_mode = self.mode_state.current();
        let reverted = self
            .mode_state
            .clone()
            .revert_if_idle(now, self.idle_revert);
        let new_mode = reverted.current();
        if new_mode == old_mode {
            self.mode_state = reverted;
            Ok(None)
        } else {
            self.apply_mode_transition(old_mode, new_mode, reverted)
                .await?;
            Ok(Some(new_mode))
        }
    }

    /// Classifies `text` using the fail-closed guard classifier.
    #[must_use]
    pub fn classify(&self, text: &str) -> Vec<Classified> {
        classify_checked(self.dialect.as_ref(), text)
    }

    /// Returns the driver's SQL dialect.
    #[must_use]
    pub fn dialect(&self) -> Arc<dyn Dialect> {
        Arc::clone(&self.dialect)
    }

    /// Returns a canceller handle that tracks the session's active connection.
    #[must_use]
    pub fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::clone(&self.canceller) as Arc<dyn Canceller>
    }

    /// Introspects schemas, tables, and columns visible on the connection.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError::Driver`] if catalog queries fail.
    pub async fn introspect(&mut self) -> Result<SchemaTree, SessionError> {
        Ok(self.conn.introspect().await?)
    }

    /// Gracefully closes the active connection and tears down any SSH tunnel.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError::Driver`] if closing the connection fails.
    pub async fn close(self) -> Result<(), SessionError> {
        let Self { conn, tunnel, .. } = self;
        let res = conn.close().await;
        drop(tunnel);
        res.map_err(SessionError::from)
    }

    async fn touch_activity(&mut self, now: Instant) -> Result<(), SessionError> {
        let old_mode = self.mode_state.current();
        let next = self.mode_state.clone().touch(now, self.idle_revert);
        let new_mode = next.current();
        if new_mode == old_mode {
            self.mode_state = next;
            Ok(())
        } else {
            self.apply_mode_transition(old_mode, new_mode, next).await
        }
    }

    async fn apply_mode_transition(
        &mut self,
        old_mode: AccessMode,
        new_mode: AccessMode,
        next_state: ModeState,
    ) -> Result<(), SessionError> {
        if old_mode == new_mode {
            self.mode_state = next_state;
            return Ok(());
        }
        let old_cred = self.profile.credential_for(old_mode);
        let new_cred = self.profile.credential_for(new_mode);
        let new_guarded = self.profile.db_guard && new_mode == AccessMode::View;

        if new_cred == old_cred {
            let old_guarded = self.profile.db_guard && old_mode == AccessMode::View;
            if new_guarded != old_guarded {
                self.conn.apply_guard(new_guarded).await?;
            }
            self.mode_state = next_state;
        } else {
            let new_conn = open_connection(
                self.driver.as_ref(),
                &self.connect_cfg,
                new_cred,
                self.secrets.as_ref(),
                self.vault.as_deref(),
                new_guarded,
            )
            .await?;
            let next_canceller = new_conn.canceller();
            let old_conn = std::mem::replace(&mut self.conn, new_conn);
            self.canceller.swap(next_canceller);
            self.mode_state = next_state;
            old_conn.close().await?;
        }
        Ok(())
    }
}
