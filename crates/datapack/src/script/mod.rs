//! Saved scripts: `.sql` files with an optional declared-variable header.

pub mod approval;
pub mod atomic;
pub mod edit;
pub mod file;
pub mod fingerprint;
pub mod library;
pub mod prepared;
pub mod trust;

pub use approval::{Approval, ApprovalsFile, parse_approvals, render_approvals};
pub use edit::{add_approval, read_approvals_src, revoke_approvals, save_script};
pub use file::{Script, ScriptError, ScriptFile, load_script, parse_script};
pub use fingerprint::{Fingerprint, FingerprintError, fingerprint};
pub use library::{
    LibraryKind, LibraryRef, LibraryScript, LoadedLibrary, all_effective_approvals, library_refs,
    load_library, personal_library_dir,
};
pub use prepared::{PreparedScript, prepare};
pub use trust::{TrustState, TrustStore, effective_approvals};
