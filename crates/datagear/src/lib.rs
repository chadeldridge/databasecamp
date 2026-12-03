//! DataGear: extension API for DataBaseCamp drivers, dialects and cloud providers.
//!
//! Phase 1 provides the types the security core is built on:
//!
//! - [`AccessMode`]: the View, Edit, Manage and Admin modes and what each permits.
//! - [`StatementKind`]: the class of a statement, which decides the mode it needs.
//! - [`Dialect`] and [`Classified`]: classify a script into per-statement kinds.
//! - `sql` (feature `sql`): a [`sqlparser`](https://docs.rs/sqlparser)-based classifier.
//!
//! # Limits
//!
//! Access modes are a best-effort application safeguard, not a database
//! permission. Use database-level controls (read-only sessions, separate
//! logins) where you need a guarantee. Known classifier limits:
//!
//! - A function with side effects called from a `SELECT` (for example
//!   `set_config` or `nextval`) classifies as a read.
//! - MySQL `LOAD DATA` classifies as `Unknown` (so it requires Admin), because
//!   sqlparser 0.64 cannot parse it for MySQL.

mod dialect;
mod error;
mod mode;
mod statement;

#[cfg(feature = "sql")]
pub mod sql;

pub use dialect::{Classified, Dialect};
pub use error::ParseModeError;
pub use mode::AccessMode;
pub use statement::StatementKind;
