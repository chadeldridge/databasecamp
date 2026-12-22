//! Profile data types and validation.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use datagear::{AccessMode, TlsMode};
use serde::{Deserialize, Serialize};

use crate::credential::CredentialKey;

fn view() -> AccessMode {
    AccessMode::View
}

fn yes() -> bool {
    true
}

fn ssh_port() -> u16 {
    22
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
    /// Optional SSH tunnel configuration.
    #[serde(default)]
    pub ssh: Option<SshConfig>,
    /// Whether queries run on this connection are recorded in local history.
    #[serde(default = "yes")]
    pub history: bool,
}

/// SSH bastion tunnel configuration for reaching the database host.
#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub struct SshConfig {
    /// SSH bastion host name or IP address.
    pub host: String,
    /// SSH port (defaults to 22).
    #[serde(default = "ssh_port")]
    pub port: u16,
    /// SSH login user name.
    pub user: String,
    /// Authentication method for the SSH connection.
    pub auth: SshAuth,
    /// Optional path to a `known_hosts` file (defaults to `~/.ssh/known_hosts`).
    #[serde(default)]
    pub known_hosts: Option<PathBuf>,
}

/// Authentication method for an SSH tunnel.
#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum SshAuth {
    /// Authenticate via the running SSH agent (`SSH_AUTH_SOCK`).
    Agent,
    /// Authenticate with a private key file on disk.
    KeyFile {
        /// Path to the private key file.
        path: PathBuf,
        /// Optional reference to the key passphrase (never an inline secret).
        #[serde(default)]
        passphrase: Option<CredentialRef>,
    },
}

impl ConnectionProfile {
    /// The credential to use in `mode`: the per-mode override if present,
    /// otherwise the default credential.
    #[must_use]
    pub fn credential_for(&self, mode: AccessMode) -> &CredentialRef {
        self.mode_credentials.get(&mode).unwrap_or(&self.credential)
    }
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
            if let Some(ssh) = &p.ssh {
                if ssh.host.trim().is_empty() {
                    return Err(ConfigError::Invalid {
                        profile: p.name.clone(),
                        reason: "ssh.host must not be empty".to_owned(),
                    });
                }
                if ssh.user.trim().is_empty() {
                    return Err(ConfigError::Invalid {
                        profile: p.name.clone(),
                        reason: "ssh.user must not be empty".to_owned(),
                    });
                }
                match p.host.as_deref() {
                    Some(h) if !h.trim().is_empty() && !h.starts_with('/') => {}
                    _ => {
                        return Err(ConfigError::Invalid {
                            profile: p.name.clone(),
                            reason: "ssh requires a non-empty TCP `host` (not a Unix socket path)"
                                .to_owned(),
                        });
                    }
                }
            }
            let ssh_passphrase = p.ssh.as_ref().and_then(|s| match &s.auth {
                SshAuth::KeyFile {
                    passphrase: Some(r),
                    ..
                } => Some(r),
                _ => None,
            });
            let bad_key = std::iter::once(&p.credential)
                .chain(p.mode_credentials.values())
                .chain(ssh_passphrase)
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
