//! DataPack: core engine for DataBaseCamp (sessions, access modes, credentials, config).
//!
//! Modules:
//!
//! - [`config`]: connection profiles loaded from TOML; secrets are never stored in them.
//! - [`credential`]: secret stores (OS keychain, encrypted vault file, in-memory).
//! - [`script`]: saved script files with `{{name}}` variable declarations.
//! - [`guard`]: statement authorization against the current access mode, and the
//!   mode state machine (ceiling, escalation, idle revert).
//!
//! Access modes are a best-effort application safeguard, not a database
//! permission. A statement the classifier cannot see through, such as a
//! `SELECT` that calls a side-effecting function, may still change data.

pub mod config;
pub mod credential;
pub mod guard;
pub mod script;
