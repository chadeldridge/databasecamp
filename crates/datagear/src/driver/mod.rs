//! Driver, connection and execution model implemented by database gears.

mod schema;
mod tls_mode;
mod value;

use std::path::PathBuf;
use std::sync::Arc;

use secrecy::SecretString;
use thiserror::Error;

use crate::Dialect;
use crate::template::ParamValue;

pub use schema::{ColumnNode, SchemaNode, SchemaTree, TableKind, TableNode};
pub use tls_mode::TlsMode;
pub use value::{Column, ResultCollector, StatementResult, Value};

/// Network or Unix socket address of a database server.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Endpoint {
    Tcp { host: String, port: u16 },
    Unix { path: PathBuf },
}

/// Non-secret parameters required to open a database connection.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ConnectConfig {
    pub endpoint: Endpoint,
    pub tls: TlsMode,
    pub tls_server_name: Option<String>,
    pub database: Option<String>,
    pub user: Option<String>,
}

/// Secret credentials used when establishing a connection; redacted in `Debug`.
#[derive(Clone, Default, Debug)]
pub struct Credentials {
    pub password: Option<SecretString>,
}

/// Per-execution limits and options.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ExecOpts {
    pub max_rows: usize,
}

impl Default for ExecOpts {
    fn default() -> Self {
        Self { max_rows: 10_000 }
    }
}

/// A statement or script to execute with bound parameters.
#[derive(Clone, Copy, Debug)]
pub struct ExecRequest<'a> {
    pub sql: &'a str,
    pub params: &'a [ParamValue],
    pub opts: ExecOpts,
}

/// Outcome of applying a session-level read-only guard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuardSupport {
    Enforced,
    Unsupported,
}

/// Failure returned by a [`Driver`], [`Connection`] or [`Canceller`].
///
/// Error messages never include credentials or secret values.
#[derive(Clone, PartialEq, Eq, Debug, Error)]
pub enum DriverError {
    #[error("connection failed: {0}")]
    Connect(String),
    #[error("TLS error: {0}")]
    Tls(String),
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("{message}{}", .code.as_deref().map_or_else(String::new, |c| format!(" (SQLSTATE {c})")))]
    Database {
        code: Option<String>,
        message: String,
    },
    #[error("query cancelled")]
    Cancelled,
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("I/O error: {0}")]
    Io(String),
}

/// A database backend that supplies a [`Dialect`] and opens connections.
#[async_trait::async_trait]
pub trait Driver: Send + Sync {
    fn id(&self) -> &'static str;
    fn dialect(&self) -> Arc<dyn Dialect>;
    fn default_port(&self) -> u16;
    /// Opens a live connection using `cfg` and `creds`.
    ///
    /// # Errors
    /// Returns [`DriverError`] on transport, TLS or auth failure (never includes credentials).
    async fn connect(
        &self,
        cfg: &ConnectConfig,
        creds: &Credentials,
    ) -> Result<Box<dyn Connection>, DriverError>;
}

/// An open database session capable of running queries and introspecting schema.
#[async_trait::async_trait]
pub trait Connection: Send {
    /// Executes one or more SQL statements and returns one result per statement.
    ///
    /// # Errors
    /// Returns [`DriverError`] on execution, cancellation or I/O failure.
    async fn execute(&mut self, req: ExecRequest<'_>) -> Result<Vec<StatementResult>, DriverError>;
    /// Returns a handle that can cancel an in-flight execution.
    fn canceller(&self) -> Arc<dyn Canceller>;
    /// Applies or clears the session's read-only database guard.
    ///
    /// # Errors
    /// Returns [`DriverError`] if updating the session state fails.
    async fn apply_guard(&mut self, read_only: bool) -> Result<GuardSupport, DriverError>;
    /// Introspects schemas, tables and columns visible on this connection.
    ///
    /// # Errors
    /// Returns [`DriverError`] if catalog queries fail.
    async fn introspect(&mut self) -> Result<SchemaTree, DriverError>;
    /// Gracefully closes the connection.
    ///
    /// # Errors
    /// Returns [`DriverError`] if closing the session fails.
    async fn close(self: Box<Self>) -> Result<(), DriverError>;
}

/// Handle for cancelling an active query on a [`Connection`].
#[async_trait::async_trait]
pub trait Canceller: Send + Sync {
    /// Requests cancellation of the currently running query.
    ///
    /// # Errors
    /// Returns [`DriverError`] if cancellation fails or is unsupported.
    async fn cancel(&self) -> Result<(), DriverError>;
}
