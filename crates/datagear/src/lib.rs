//! DataGear: extension API for DataBaseCamp drivers, dialects and cloud providers.
//!
//! Phase 1 and its follow-ups provide the types the security core is built on:
//!
//! - [`AccessMode`]: the View, Edit, Manage and Admin modes and what each permits.
//! - [`StatementKind`]: the class of a statement, which decides the mode it needs.
//! - [`Dialect`] and [`Classified`]: classify a script into per-statement kinds.
//! - `sql` (feature `sql`): a [`sqlparser`](https://docs.rs/sqlparser)-based classifier
//!   and ready-made `SqlDialect`s for PostgreSQL, MySQL and BigQuery.
//! - [`template`]: script variables (`{{name}}`) and their conversion to bound
//!   parameters.
//! - [`driver`]: the [`Driver`], [`Connection`], and [`Canceller`] traits,
//!   [`Endpoint`], [`TlsMode`], [`SchemaTree`], connection configuration, and
//!   result values. [`DriverError`] messages never include credentials.
//! - `tls` (feature `tls`): builds verified `rustls::ClientConfig` values
//!   matching a [`TlsMode`] via `driver::tls` / [`tls`].
//!
//! # Limits
//!
//! Access modes are a best-effort application safeguard, not a database
//! permission. Use database-level controls (read-only sessions, separate
//! logins) where you need a guarantee. Known classifier limits:
//!
//! - The side-effecting function list (for example `set_config`,
//!   `pg_advisory_*`, `lo_*`, `dblink*`, `get_lock`) is a known list, not an
//!   exhaustive one. A call to a listed function anywhere in a statement makes
//!   it `Unknown`, so it requires Admin; an unlisted function with side effects
//!   still classifies as a read.
//! - Locking reads (`FOR UPDATE`, `FOR SHARE`) and sequence calls (`nextval`,
//!   `setval`) classify as `DataWrite`, except `nextval` stored as a column
//!   default (`CREATE TABLE ... DEFAULT`, `ALTER TABLE ... SET DEFAULT`),
//!   which is exempt so schema DDL remains `SchemaChange`.
//! - `FOR KEY SHARE`, `FOR NO KEY UPDATE`, and MySQL `LOCK IN SHARE MODE` do
//!   not parse in sqlparser 0.64 and fail closed to `Unknown` (Admin).
//! - MySQL `LOAD DATA` classifies as `Unknown` (so it requires Admin), because
//!   sqlparser 0.64 cannot parse it for MySQL.
//! - `COPY ... TO '<file>'` classifies as `Unknown` (Admin only). `COPY ... TO
//!   STDOUT` is a read.
//! - Routine bodies are classified, and nesting is capped. Anything deeper
//!   than the cap, or that cannot be parsed, fails closed as `Unknown`.
//! - BigQuery and Snowflake scripting blocks (`BEGIN ... END`) classify as
//!   `Unknown`, so only Admin may run them.

mod dialect;
pub mod driver;
mod error;
mod mode;
mod statement;
pub mod template;

#[cfg(feature = "sql")]
pub mod sql;
#[cfg(feature = "tls")]
pub mod tls;

pub use dialect::{Classified, Dialect};
pub use driver::{
    Canceller, Column, ColumnNode, ConnectConfig, Connection, Credentials, Driver, DriverError,
    Endpoint, ExecOpts, ExecRequest, GuardSupport, ResultCollector, SchemaNode, SchemaTree,
    StatementResult, TableKind, TableNode, TlsMode, Value,
};
pub use error::ParseModeError;
pub use mode::AccessMode;
pub use statement::StatementKind;
pub use template::{Parameterized, PlaceholderStyle, TemplateError};
