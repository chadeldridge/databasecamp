//! Secret storage: where the secret a [`CredentialRef`](crate::config::CredentialRef)
//! names actually lives.
//!
//! Three stores are provided: [`KeyringStore`] (the OS keychain), [`MemoryStore`]
//! (process-local, for tests and short-lived sessions) and [`VaultStore`], a
//! passphrase-encrypted file used when no OS keychain is available. Secret
//! values are held in [`SecretString`] and never appear in `Debug`, `Display`
//! or error output.

mod keyring;
mod memory;
mod resolve;
mod vault;

use std::fmt;

pub use keyring::KeyringStore;
pub use memory::MemoryStore;
pub use resolve::{ResolveError, resolve};
pub use secrecy::{ExposeSecret, SecretString};
pub use vault::VaultStore;

/// Profile-scoped name of a stored secret. Key names are not secret.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct CredentialKey(String);

impl CredentialKey {
    /// Creates a key, rejecting empty names and names with control characters.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::InvalidKey`] if `name` is empty or contains a
    /// control character.
    pub fn new(name: impl Into<String>) -> Result<Self, StoreError> {
        let name = name.into();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err(StoreError::InvalidKey);
        }
        Ok(Self(name))
    }

    /// The key name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CredentialKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Failure of a secret store operation. No variant carries a secret value.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// No secret is stored under this key.
    #[error("no secret stored for key `{0}`")]
    NotFound(CredentialKey),
    /// The key name is empty, contains control characters, or is rejected by the backend.
    #[error("invalid credential key: must be non-empty and free of control characters")]
    InvalidKey,
    /// The passphrase is wrong, so the vault could not be decrypted.
    #[error("could not unlock the vault: wrong passphrase")]
    Unlock,
    /// The vault's scrypt work factor exceeds what this machine accepts.
    #[error("the vault's scrypt work factor exceeds what this machine accepts")]
    WorkFactor,
    /// The store cannot be used right now (for example a poisoned lock).
    #[error("secret store unavailable: {0}")]
    Unavailable(String),
    /// Reading or writing the backing file failed.
    #[error("secret store I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The vault file is damaged, in an unknown format, or holds an invalid table.
    #[error("secret store contents are corrupt")]
    Corrupt,
}

/// A place secrets can be read from and written to.
pub trait SecretStore: Send + Sync {
    /// Fetches the secret for `key`.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] if absent, or a backend failure.
    fn get(&self, key: &CredentialKey) -> Result<SecretString, StoreError>;

    /// Stores `secret` under `key`, replacing any existing value.
    ///
    /// # Errors
    ///
    /// A backend failure.
    fn set(&self, key: &CredentialKey, secret: &SecretString) -> Result<(), StoreError>;

    /// Removes the secret for `key`.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] if absent, or a backend failure.
    fn delete(&self, key: &CredentialKey) -> Result<(), StoreError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_rejects_empty_and_control() {
        assert!(matches!(
            CredentialKey::new(""),
            Err(StoreError::InvalidKey)
        ));
        assert!(matches!(
            CredentialKey::new("a\nb"),
            Err(StoreError::InvalidKey)
        ));
        assert!(matches!(
            CredentialKey::new("a\u{0}"),
            Err(StoreError::InvalidKey)
        ));
        assert_eq!(CredentialKey::new("prod/db").unwrap().as_str(), "prod/db");
    }

    #[test]
    fn debug_never_leaks() {
        let key = CredentialKey::new("k").unwrap();
        let secret = SecretString::from("s3cr3t");
        let store = MemoryStore::new();
        store.set(&key, &secret).unwrap();
        for out in [
            format!("{:?}", StoreError::NotFound(key)),
            format!("{secret:?}"),
            format!("{store:?}"),
        ] {
            assert!(!out.contains("s3cr3t"), "{out}");
        }
    }
}
