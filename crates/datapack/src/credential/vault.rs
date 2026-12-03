use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use age::{DecryptError, Decryptor, Encryptor, scrypt};
use secrecy::ExposeSecret;
use zeroize::Zeroizing;

use super::{CredentialKey, SecretStore, SecretString, StoreError};

type Table = HashMap<CredentialKey, SecretString>;

/// Passphrase-encrypted secret file, the fallback when no OS keychain exists.
///
/// The file is an age passphrase (scrypt, default work factor) encryption of a
/// TOML table of `key = "secret"`; key names are encrypted too. Every
/// `set`/`delete` re-encrypts the whole table and replaces the file atomically.
/// On Unix the file is mode `0600` and a created parent directory `0700`;
/// permissions are not adjusted on other platforms.
///
/// Decrypted buffers are zeroized on drop. Transient copies made inside the
/// TOML parser and the age library are outside this crate's control.
pub struct VaultStore {
    path: PathBuf,
    passphrase: SecretString,
    table: Mutex<Table>,
}

impl fmt::Debug for VaultStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl VaultStore {
    /// Creates a new, empty vault at `path`, creating the parent directory if needed.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] if the file already exists or cannot be written.
    pub fn create(path: &Path, passphrase: &SecretString) -> Result<Self, StoreError> {
        if path.exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "vault file already exists",
            )
            .into());
        }
        let store = Self {
            path: path.to_path_buf(),
            passphrase: SecretString::from(passphrase.expose_secret()),
            table: Mutex::new(Table::new()),
        };
        write_table(&store.path, &store.passphrase, &Table::new(), true)?;
        Ok(store)
    }

    /// Opens and decrypts an existing vault.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unlock`] for a wrong passphrase, [`StoreError::Corrupt`]
    /// for a damaged file or invalid contents, [`StoreError::WorkFactor`] if the
    /// vault's scrypt work factor is too high for this machine, [`StoreError::Io`] if unreadable.
    pub fn open(path: &Path, passphrase: &SecretString) -> Result<Self, StoreError> {
        let encrypted = fs::read(path)?;
        let table = decrypt_table(&encrypted, passphrase)?;
        Ok(Self {
            path: path.to_path_buf(),
            passphrase: SecretString::from(passphrase.expose_secret()),
            table: Mutex::new(table),
        })
    }

    /// A poisoned lock is reported as [`StoreError::Unavailable`].
    fn lock(&self) -> Result<MutexGuard<'_, Table>, StoreError> {
        self.table
            .lock()
            .map_err(|_| StoreError::Unavailable("vault lock poisoned".into()))
    }
}

impl SecretStore for VaultStore {
    fn get(&self, key: &CredentialKey) -> Result<SecretString, StoreError> {
        self.lock()?
            .get(key)
            .map(|s| SecretString::from(s.expose_secret()))
            .ok_or_else(|| StoreError::NotFound(key.clone()))
    }

    fn set(&self, key: &CredentialKey, secret: &SecretString) -> Result<(), StoreError> {
        let mut table = self.lock()?;
        let previous = table.insert(key.clone(), SecretString::from(secret.expose_secret()));
        if let Err(e) = write_table(&self.path, &self.passphrase, &table, false) {
            // Keep memory consistent with what is on disk.
            match previous {
                Some(p) => table.insert(key.clone(), p),
                None => table.remove(key),
            };
            return Err(e);
        }
        Ok(())
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), StoreError> {
        let mut table = self.lock()?;
        let removed = table
            .remove(key)
            .ok_or_else(|| StoreError::NotFound(key.clone()))?;
        if let Err(e) = write_table(&self.path, &self.passphrase, &table, false) {
            table.insert(key.clone(), removed);
            return Err(e);
        }
        Ok(())
    }
}

/// Appends `s` as a TOML basic string, escaping as required.
fn push_toml_string(out: &mut Zeroizing<String>, s: &str) {
    use std::fmt::Write as _;
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn serialize_table(table: &Table) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::new());
    let mut entries: Vec<_> = table.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    for (k, v) in entries {
        push_toml_string(&mut out, k.as_str());
        out.push_str(" = ");
        push_toml_string(&mut out, v.expose_secret());
        out.push('\n');
    }
    out
}

fn encrypt_table(table: &Table, passphrase: &SecretString) -> Result<Vec<u8>, StoreError> {
    let plaintext = serialize_table(table);
    let encryptor = Encryptor::with_user_passphrase(SecretString::from(passphrase.expose_secret()));
    let mut out = Vec::new();
    let mut writer = encryptor.wrap_output(&mut out)?;
    writer.write_all(plaintext.as_bytes())?;
    writer.finish()?;
    Ok(out)
}

fn map_decrypt_error(e: &DecryptError) -> StoreError {
    match e {
        DecryptError::DecryptionFailed
        | DecryptError::NoMatchingKeys
        | DecryptError::KeyDecryptionFailed => StoreError::Unlock,
        DecryptError::ExcessiveWork { .. } => StoreError::WorkFactor,
        _ => StoreError::Corrupt,
    }
}

/// Maps age failures: a failed key unwrap or tag mismatch means the passphrase
/// is wrong (`Unlock`); anything else (bad header, unknown format, truncated or
/// tampered payload) is `Corrupt`; an excessive scrypt work factor is
/// `WorkFactor`.
fn decrypt_table(encrypted: &[u8], passphrase: &SecretString) -> Result<Table, StoreError> {
    let decryptor = Decryptor::new_buffered(encrypted).map_err(|_| StoreError::Corrupt)?;
    let identity = scrypt::Identity::new(SecretString::from(passphrase.expose_secret()));
    let mut reader = decryptor
        .decrypt(std::iter::once(&identity as _))
        .map_err(|e| map_decrypt_error(&e))?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(encrypted.len()));
    reader
        .read_to_end(&mut bytes)
        .map_err(|_| StoreError::Corrupt)?;
    let text = Zeroizing::new(
        String::from_utf8(std::mem::take(&mut *bytes)).map_err(|_| StoreError::Corrupt)?,
    );
    let parsed: toml::Table = toml::from_str(&text).map_err(|_| StoreError::Corrupt)?;
    let mut table = Table::new();
    for (k, v) in parsed {
        let toml::Value::String(s) = v else {
            return Err(StoreError::Corrupt);
        };
        table.insert(
            CredentialKey::new(k).map_err(|_| StoreError::Corrupt)?,
            SecretString::from(s),
        );
    }
    Ok(table)
}

/// Encrypts `table` and atomically writes it to `path`. With `no_clobber`, an
/// existing file is never replaced and `AlreadyExists` is returned instead.
fn write_table(
    path: &Path,
    passphrase: &SecretString,
    table: &Table,
    no_clobber: bool,
) -> Result<(), StoreError> {
    let encrypted = encrypt_table(table, passphrase)?;
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    if !parent.exists() {
        create_private_dir(parent)?;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    set_private_mode(tmp.as_file())?;
    tmp.write_all(&encrypted)?;
    tmp.as_file().sync_all()?;
    if no_clobber {
        tmp.persist_noclobber(path).map_err(|e| e.error)?;
    } else {
        tmp.persist(path).map_err(|e| e.error)?;
    }
    Ok(())
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)
}

#[cfg(unix)]
fn set_private_mode(file: &fs::File) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn set_private_mode(_file: &fs::File) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excessive_work_maps_to_work_factor() {
        let e = DecryptError::ExcessiveWork {
            required: 30,
            target: 18,
        };
        assert!(matches!(map_decrypt_error(&e), StoreError::WorkFactor));
        assert!(matches!(
            map_decrypt_error(&DecryptError::InvalidMac),
            StoreError::Corrupt
        ));
    }

    #[test]
    fn no_clobber_write_keeps_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.age");
        std::fs::write(&path, b"existing").unwrap();
        let pass = SecretString::from("p");
        match write_table(&path, &pass, &Table::new(), true) {
            Err(StoreError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists),
            other => panic!("unexpected: {other:?}"),
        }
        assert_eq!(std::fs::read(&path).unwrap(), b"existing");
    }
}
