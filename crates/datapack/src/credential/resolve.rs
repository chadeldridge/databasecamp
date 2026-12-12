use datagear::Credentials;

use crate::config::CredentialRef;

use super::{CredentialKey, SecretStore, StoreError};

/// Why a [`CredentialRef`] could not be turned into [`Credentials`].
///
/// Error variants never carry secret values.
#[derive(Debug, thiserror::Error)]
pub enum ResolveError {
    /// Reading from the backing secret store failed or the key is invalid.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The credential reference kind is not yet wired in this phase.
    #[error("credential kind `{0}` is not supported yet")]
    Unsupported(&'static str),
}

/// Resolves `r` into live [`Credentials`] using `keyring` and optional unlocked `vault`.
///
/// # Errors
///
/// Returns [`ResolveError::Store`] if the key is invalid, the vault is locked
/// when needed, or the backing store lookup fails; returns
/// [`ResolveError::Unsupported`] for cloud credential references not yet
/// supported.
pub fn resolve(
    r: &CredentialRef,
    keyring: &dyn SecretStore,
    vault: Option<&dyn SecretStore>,
) -> Result<Credentials, ResolveError> {
    let (store, key) = match r {
        CredentialRef::None => return Ok(Credentials { password: None }),
        CredentialRef::Keyring { key } => (keyring, key),
        CredentialRef::Vault { key } => (
            vault.ok_or_else(|| StoreError::Unavailable("the vault is locked".to_owned()))?,
            key,
        ),
        CredentialRef::GcpAdc => return Err(ResolveError::Unsupported("gcp-adc")),
        CredentialRef::GcpIam => return Err(ResolveError::Unsupported("gcp-iam")),
        CredentialRef::SecretManager { .. } => {
            return Err(ResolveError::Unsupported("secret-manager"));
        }
    };
    let k = CredentialKey::new(key)?;
    Ok(Credentials {
        password: Some(store.get(&k)?),
    })
}
