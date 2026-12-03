use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

use super::{CredentialKey, SecretStore, SecretString, StoreError};

/// Process-local secret store. Nothing is persisted.
#[derive(Default)]
pub struct MemoryStore {
    map: Mutex<HashMap<CredentialKey, SecretString>>,
}

impl MemoryStore {
    /// Creates an empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A poisoned lock is reported as [`StoreError::Unavailable`] rather than
    /// panicking or silently continuing with possibly inconsistent state.
    fn lock(&self) -> Result<MutexGuard<'_, HashMap<CredentialKey, SecretString>>, StoreError> {
        self.map
            .lock()
            .map_err(|_| StoreError::Unavailable("memory store lock poisoned".into()))
    }
}

impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Only the entry count: neither values nor key names are printed.
        let len = self.map.lock().map(|m| m.len()).ok();
        f.debug_struct("MemoryStore")
            .field("entries", &len)
            .finish()
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, key: &CredentialKey) -> Result<SecretString, StoreError> {
        use secrecy::ExposeSecret;
        self.lock()?
            .get(key)
            .map(|s| SecretString::from(s.expose_secret()))
            .ok_or_else(|| StoreError::NotFound(key.clone()))
    }

    fn set(&self, key: &CredentialKey, secret: &SecretString) -> Result<(), StoreError> {
        use secrecy::ExposeSecret;
        self.lock()?
            .insert(key.clone(), SecretString::from(secret.expose_secret()));
        Ok(())
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), StoreError> {
        self.lock()?
            .remove(key)
            .map(|_| ())
            .ok_or_else(|| StoreError::NotFound(key.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::ExposeSecret;

    #[test]
    fn memory_round_trip() {
        let s = MemoryStore::new();
        let k = CredentialKey::new("k").unwrap();
        s.set(&k, &SecretString::from("v")).unwrap();
        assert_eq!(s.get(&k).unwrap().expose_secret(), "v");
        s.delete(&k).unwrap();
        assert!(matches!(s.get(&k), Err(StoreError::NotFound(_))));
    }

    #[test]
    fn memory_not_found() {
        let k = CredentialKey::new("missing").unwrap();
        assert!(matches!(
            MemoryStore::new().get(&k),
            Err(StoreError::NotFound(_))
        ));
        assert!(matches!(
            MemoryStore::new().delete(&k),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn poisoned_lock_is_unavailable() {
        let s = std::sync::Arc::new(MemoryStore::new());
        let s2 = s.clone();
        let _ = std::thread::spawn(move || {
            let _g = s2.map.lock().unwrap();
            panic!("poison");
        })
        .join();
        let k = CredentialKey::new("k").unwrap();
        assert!(matches!(s.get(&k), Err(StoreError::Unavailable(_))));
    }
}
