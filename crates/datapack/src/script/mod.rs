//! Saved scripts: `.sql` files with an optional declared-variable header.

pub mod approval;
pub mod file;
pub mod fingerprint;

pub use approval::{Approval, ApprovalsFile, parse_approvals, render_approvals};
pub use file::{Script, ScriptError, ScriptFile, load_script, parse_script};
pub use fingerprint::{Fingerprint, FingerprintError, fingerprint};
