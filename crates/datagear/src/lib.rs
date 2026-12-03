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
//!
//! # Limits
//!
//! Access modes are a best-effort application safeguard, not a database
//! permission. Use database-level controls (read-only sessions, separate
//! logins) where you need a guarantee. Known classifier limits:
//!
//! - The side-effecting function list (for example `set_config`, `nextval`,
//!   `pg_advisory_*`, `lo_*`, `dblink*`, `get_lock`) is a known list, not an
//!   exhaustive one. A call to a listed function anywhere in a statement makes
//!   it `Unknown`, so it requires Admin; an unlisted function with side effects
//!   still classifies as a read.
//! - As a consequence, DDL that merely mentions a listed function, such as
//!   `CREATE TABLE t (id int DEFAULT nextval('s'))`, also needs Admin.
//! - MySQL `LOAD DATA` classifies as `Unknown` (so it requires Admin), because
//!   sqlparser 0.64 cannot parse it for MySQL.
//! - `COPY ... TO '<file>'` classifies as `Unknown` (Admin only). `COPY ... TO
//!   STDOUT` is a read.
//! - Routine bodies are classified, and nesting is capped. Anything deeper
//!   than the cap, or that cannot be parsed, fails closed as `Unknown`.
//! - BigQuery and Snowflake scripting blocks (`BEGIN ... END`) classify as
//!   `Unknown`, so only Admin may run them.

mod dialect;
mod error;
mod mode;
mod statement;
pub mod template;

#[cfg(feature = "sql")]
pub mod sql;

pub use dialect::{Classified, Dialect};
pub use error::ParseModeError;
pub use mode::AccessMode;
pub use statement::StatementKind;
pub use template::{Parameterized, PlaceholderStyle, TemplateError};
