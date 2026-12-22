//! The approvals file: which script bodies may run in which modes.

use datagear::AccessMode;
use serde::{Deserialize, Serialize};

use super::{Fingerprint, ScriptError};
use crate::config::{ConnectionProfile, locate_error};

/// One approval of an exact script body.
#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    /// The script's path; informational, matching is by fingerprint.
    pub script: String,
    /// The approved body's fingerprint.
    pub fingerprint: Fingerprint,
    /// Modes this approval unlocks.
    pub modes: Vec<AccessMode>,
    /// Profile names it applies to.
    #[serde(default)]
    pub connections: Vec<String>,
    /// Profile environment tags it applies to.
    #[serde(default)]
    pub environments: Vec<String>,
    /// Who approved, as self-declared text.
    pub approved_by: String,
    /// When it was approved.
    pub approved_at: toml::value::Datetime,
    /// Free-form note.
    #[serde(default)]
    pub note: Option<String>,
    /// Reserved for signed approvals.
    #[serde(default)]
    pub signature: Option<String>,
}

/// The contents of an `approvals.toml` file.
#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Default, Debug)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsFile {
    /// The `[[approval]]` entries, in file order.
    #[serde(default, rename = "approval")]
    pub approvals: Vec<Approval>,
}

impl Approval {
    /// Whether this approval covers running the script with fingerprint `fp`
    /// in `mode` on `profile`.
    ///
    /// The fingerprint must be equal and `mode` listed. The profile must be
    /// named in `connections` or have an `environment` listed in
    /// `environments`; with neither list set, the approval never applies. Name and environment
    /// comparison is case-sensitive.
    #[must_use]
    pub fn applies(&self, fp: &Fingerprint, mode: AccessMode, profile: &ConnectionProfile) -> bool {
        self.fingerprint == *fp
            && self.modes.contains(&mode)
            && (self.connections.contains(&profile.name)
                || profile
                    .environment
                    .as_ref()
                    .is_some_and(|e| self.environments.contains(e)))
    }
}

/// Parses an `approvals.toml` file.
///
/// # Errors
///
/// [`ScriptError::Approvals`] for invalid TOML, unknown keys or a malformed
/// fingerprint. The message never contains a value from the file.
pub fn parse_approvals(src: &str) -> Result<ApprovalsFile, ScriptError> {
    toml::from_str(src).map_err(|e| {
        let (line, message) = locate_error(src, &e);
        ScriptError::Approvals { line, message }
    })
}

/// Renders an approvals file as TOML that [`parse_approvals`] reads back.
///
/// # Panics
///
/// Never in practice: the types here always serialise.
#[must_use]
pub fn render_approvals(file: &ApprovalsFile) -> String {
    toml::to_string_pretty(file).expect("approvals serialise to TOML")
}
