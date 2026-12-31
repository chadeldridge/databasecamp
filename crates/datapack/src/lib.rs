//! DataPack: core engine for DataBaseCamp (sessions, access modes, credentials, config).
//!
//! Modules:
//!
//! - [`config`]: connection profiles loaded from TOML; secrets are never stored in them.
//! - [`credential`]: secret stores (OS keychain, encrypted vault file, in-memory)
//!   and credential resolution into driver [`Credentials`](datagear::Credentials).
//! - [`guard`]: statement authorization against the current access mode, the
//!   mode state machine (ceiling, escalation, idle revert), and planning of
//!   approved runs.
//! - [`history`]: append-only JSON Lines query history ([`history::HistoryStore`])
//!   at `<data_dir>/history.jsonl` (mode `0600`), with size-based rotation to
//!   `history.1.jsonl` at 10 MiB and redaction of secret variables.
//! - [`paths`]: platform-appropriate configuration, data, and runtime paths.
//! - [`registry`]: registry of database [`Driver`](datagear::Driver)s keyed by id.
//! - [`script`]: saved script files with `{{name}}` variable declarations, script
//!   fingerprints, approvals, and trust for shared script libraries, including
//!   [`script::library`] (scanning and loading personal and shared libraries) and
//!   [`script::edit`] (atomic saving of `.sql` scripts and `approvals.toml` updates).
//! - [`session`]: live database sessions with mode-aware logins, idle revert,
//!   and database read-only guard control.
//! - [`tunnel`]: SSH tunnels with `known_hosts` verification and local
//!   Unix-socket port forwarding.
//!
//! Access modes are a best-effort application safeguard, not a database
//! permission. A statement the classifier cannot see through, such as a
//! `SELECT` that calls a side-effecting function, may still change data.
//!
//! Approvals and library trust are application safeguards, not permissions.
//! The files that hold them are user-editable, so a local user can alter them.
//! A shared library's `approvals.toml` applies only after the user runs
//! `trust-library` on it, and any change to that file requires trusting it
//! again.
//!
//! [`session::Session`] enforces the exact-text rule: ad-hoc text is classified
//! with [`guard::classify_checked`] rather than calling the dialect directly
//! and planned with [`guard::plan_adhoc`]; saved scripts go through
//! [`script::prepare`] and [`guard::plan_script`] and run
//! [`script::PreparedScript::sql`] with bound parameters. Mode switching,
//! idle revert, short-lived approved runs, and optional [`tunnel`] SSH
//! forwarding are managed by [`session::Session`].

pub mod config;
pub mod credential;
pub mod guard;
pub mod history;
pub mod paths;
pub mod registry;
pub mod script;
pub mod session;
pub mod tunnel;
