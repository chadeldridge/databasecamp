use std::fmt;

use super::{CredentialKey, SecretStore, SecretString, StoreError};

/// Service name under which all entries are filed in the OS keychain.
const SERVICE: &str = "dbc";

/// Secret store backed by the OS keychain (macOS Keychain, Linux Secret
/// Service).
pub struct KeyringStore {
    service: String,
}

impl KeyringStore {
    /// Connects to the platform keychain.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] if there is no usable keychain, for example
    /// no Secret Service on the session bus.
    pub fn new() -> Result<Self, StoreError> {
        match keyring::Entry::store_status() {
            Ok(()) => Ok(Self {
                service: SERVICE.to_owned(),
            }),
            Err(e) => Err(map_error(e, None)),
        }
    }

    fn entry(&self, key: &CredentialKey) -> Result<keyring::Entry, StoreError> {
        keyring::Entry::new(&self.service, key.as_str()).map_err(|e| map_error(&e, Some(key)))
    }
}

impl fmt::Debug for KeyringStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyringStore")
            .field("service", &self.service)
            .finish()
    }
}

/// Maps a keyring error without ever echoing a secret: only the error class
/// is described.
fn map_error(err: &keyring::Error, key: Option<&CredentialKey>) -> StoreError {
    use keyring::Error;
    match (err, key) {
        (Error::NoEntry, Some(key)) => StoreError::NotFound(key.clone()),
        (Error::NoStorageAccess(_), _) => StoreError::Unavailable("keychain access denied".into()),
        (Error::NoDefaultStore | Error::PlatformFailure(_), _) => {
            StoreError::Unavailable("no usable OS keychain".into())
        }
        (Error::Invalid(..) | Error::TooLong(..), _) => StoreError::InvalidKey,
        _ => StoreError::Unavailable("keychain operation failed".into()),
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, key: &CredentialKey) -> Result<SecretString, StoreError> {
        self.entry(key)?
            .get_password()
            .map(SecretString::from)
            .map_err(|e| map_error(&e, Some(key)))
    }

    fn set(&self, key: &CredentialKey, secret: &SecretString) -> Result<(), StoreError> {
        use secrecy::ExposeSecret;
        self.entry(key)?
            .set_password(secret.expose_secret())
            .map_err(|e| map_error(&e, Some(key)))
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), StoreError> {
        self.entry(key)?
            .delete_credential()
            .map_err(|e| map_error(&e, Some(key)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyring_store_debug_has_no_secret() {
        let Ok(store) = KeyringStore::new() else {
            return; // no keychain on this machine
        };
        let out = format!("{store:?}");
        assert!(out.contains("dbc"), "{out}");
        assert_eq!(out, "KeyringStore { service: \"dbc\" }");
    }

    #[test]
    fn no_entry_maps_to_not_found() {
        let key = CredentialKey::new("k").unwrap();
        assert!(matches!(
            map_error(&keyring::Error::NoEntry, Some(&key)),
            StoreError::NotFound(_)
        ));
        assert!(matches!(
            map_error(&keyring::Error::NoDefaultStore, None),
            StoreError::Unavailable(_)
        ));
    }

    #[test]
    fn rejected_names_map_to_invalid_key() {
        let key = CredentialKey::new("k").unwrap();
        for err in [
            keyring::Error::TooLong("account".into(), 1),
            keyring::Error::Invalid("account".into(), "bad".into()),
        ] {
            assert!(matches!(
                map_error(&err, Some(&key)),
                StoreError::InvalidKey
            ));
        }
    }

    #[cfg(feature = "keychain-tests")]
    #[test]
    #[ignore = "touches the real OS keychain"]
    fn keyring_round_trip() {
        use secrecy::ExposeSecret;
        let store = KeyringStore::new().unwrap();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let key = CredentialKey::new(format!("test-{}-{nanos}", std::process::id())).unwrap();
        let outcome = std::panic::catch_unwind(|| {
            store.set(&key, &SecretString::from("v")).unwrap();
            assert_eq!(store.get(&key).unwrap().expose_secret(), "v");
        });
        let deleted = store.delete(&key);
        assert!(outcome.is_ok(), "round trip failed");
        deleted.unwrap();
        assert!(matches!(store.get(&key), Err(StoreError::NotFound(_))));
    }
}
