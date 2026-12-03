//! Saved scripts: `.sql` files with an optional declared-variable header.

pub mod approval;
pub mod file;
pub mod fingerprint;
pub mod prepared;
pub mod trust;

pub use approval::{Approval, ApprovalsFile, parse_approvals, render_approvals};
pub use file::{Script, ScriptError, ScriptFile, load_script, parse_script};
pub use fingerprint::{Fingerprint, FingerprintError, fingerprint};
pub use prepared::{PreparedScript, prepare};
pub use trust::{TrustState, TrustStore, effective_approvals};
