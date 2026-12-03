//! Profile data types and validation.

use std::collections::{BTreeMap, HashSet};

use datagear::AccessMode;
use serde::{Deserialize, Serialize};

use crate::credential::CredentialKey;

fn view() -> AccessMode {
    AccessMode::View
}

fn yes() -> bool {
    true
}

/// The contents of a `connections.toml` file.
#[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct ProfilesFile {
    /// The `[[connection]]` entries, in file order.
    #[serde(default, rename = "connection")]
    pub connections: Vec<ConnectionProfile>,
}

/// One named database connection.
#[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct ConnectionProfile {
    /// Unique profile name.
    pub name: String,
    /// Driver identifier, for example `postgres`.
    pub driver: String,
    /// Server host name or address.
    pub host: Option<String>,
    /// Server port.
    pub port: Option<u16>,
    /// Database name.
    pub database: Option<String>,
    /// Login user name.
    pub user: Option<String>,
    /// Free-form environment label, for example `prod`.
    #[serde(default)]
    pub environment: Option<String>,
    /// Mode a session starts in.
    #[serde(default = "view")]
    pub default_mode: AccessMode,
    /// Highest mode a session may escalate to.
    #[serde(default = "view")]
    pub max_mode: AccessMode,
    /// Whether the database-side guard (for example read-only transactions) is applied.
    #[serde(default = "yes")]
    pub db_guard: bool,
    /// TLS verification level.
    #[serde(default)]
    pub tls: TlsMode,
    /// Default credential reference.
    pub credential: CredentialRef,
    /// Optional per-mode credential overrides (separate logins per mode).
    #[serde(default)]
    pub mode_credentials: BTreeMap<AccessMode, CredentialRef>,
}

impl ConnectionProfile {
    /// The credential to use in `mode`: the per-mode override if present,
    /// otherwise the default credential.
    #[must_use]
    pub fn credential_for(&self, mode: AccessMode) -> &CredentialRef {
        self.mode_credentials.get(&mode).unwrap_or(&self.credential)
    }
}

/// How the server certificate is verified. Weakening this is always explicit.
#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum TlsMode {
    /// Verify the certificate chain and host name.
    #[default]
    VerifyFull,
    /// Verify the certificate chain only.
    VerifyCa,
    /// Encrypt but do not verify the server.
    InsecureSkipVerify,
    /// No TLS.
    Disabled,
}

/// A reference to where a credential lives. Never the secret itself.
#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum CredentialRef {
    /// No credential.
    None,
    /// An entry in the OS keychain.
    Keyring {
        /// Keychain entry key.
        key: String,
    },
    /// A secret in a Vault store.
    Vault {
        /// Vault secret key.
        key: String,
    },
    /// Google application default credentials.
    GcpAdc,
    /// Google Cloud IAM database authentication.
    GcpIam,
    /// A Google Secret Manager resource.
    SecretManager {
        /// Full resource name.
        resource: String,
    },
}

impl CredentialRef {
    /// The secret-store key for keyring and Vault references.
    fn store_key(&self) -> Option<&str> {
        match self {
            Self::Keyring { key } | Self::Vault { key } => Some(key),
            _ => None,
        }
    }
}

/// Errors from loading or validating connection profiles.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file is not valid TOML, has an unknown or mistyped field, or
    /// contains a secret field. The message never includes a value.
    #[error("invalid connection config: {message}")]
    Parse {
        /// Description of the problem, free of any configuration values.
        message: String,
    },
    /// A profile is internally inconsistent.
    #[error("invalid connection `{profile}`: {reason}")]
    Invalid {
        /// Profile name.
        profile: String,
        /// What is wrong.
        reason: String,
    },
    /// Two profiles share a name.
    #[error("duplicate connection name `{name}`")]
    Duplicate {
        /// The repeated name.
        name: String,
    },
    /// The file could not be read.
    #[error("cannot read connection config: {0}")]
    Io(#[from] std::io::Error),
}

impl ProfilesFile {
    /// Checks cross-field invariants.
    ///
    /// # Errors
    /// [`ConfigError::Duplicate`] for repeated names, [`ConfigError::Invalid`]
    /// when a default mode or per-mode credential exceeds `max_mode`, or a
    /// keyring or Vault key is not a valid
    /// [`CredentialKey`](crate::credential::CredentialKey).
    pub(super) fn validate(&self) -> Result<(), ConfigError> {
        let mut seen = HashSet::new();
        for p in &self.connections {
            if !seen.insert(p.name.as_str()) {
                return Err(ConfigError::Duplicate {
                    name: p.name.clone(),
                });
            }
            if !p.default_mode.within(p.max_mode) {
                return Err(ConfigError::Invalid {
                    profile: p.name.clone(),
                    reason: format!(
                        "default_mode `{:?}` exceeds max_mode `{:?}`",
                        p.default_mode, p.max_mode
                    ),
                });
            }
            if let Some(mode) = p.mode_credentials.keys().find(|m| !m.within(p.max_mode)) {
                return Err(ConfigError::Invalid {
                    profile: p.name.clone(),
                    reason: format!("mode_credentials entry `{mode:?}` exceeds max_mode"),
                });
            }
            let bad_key = std::iter::once(&p.credential)
                .chain(p.mode_credentials.values())
                .filter_map(CredentialRef::store_key)
                .any(|k| CredentialKey::new(k).is_err());
            if bad_key {
                // The key may hold control characters, so it is not echoed.
                return Err(ConfigError::Invalid {
                    profile: p.name.clone(),
                    reason: "credential key is empty or contains control characters".to_owned(),
                });
            }
        }
        Ok(())
    }
}
