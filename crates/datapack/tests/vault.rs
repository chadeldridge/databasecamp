#![allow(clippy::unwrap_used)]

use datapack::credential::{
    CredentialKey, ExposeSecret, SecretStore, SecretString, StoreError, VaultStore,
};

fn pw(s: &str) -> SecretString {
    SecretString::from(s)
}

fn key(s: &str) -> CredentialKey {
    CredentialKey::new(s).unwrap()
}

#[test]
fn vault_round_trip_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.age");
    let v = VaultStore::create(&path, &pw("pass")).unwrap();
    v.set(&key("k"), &pw("s3cr3t\"\\\n")).unwrap();
    drop(v);
    let v = VaultStore::open(&path, &pw("pass")).unwrap();
    assert_eq!(v.get(&key("k")).unwrap().expose_secret(), "s3cr3t\"\\\n");
}

#[test]
fn vault_wrong_passphrase_is_unlock_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.age");
    VaultStore::create(&path, &pw("pass")).unwrap();
    assert!(matches!(
        VaultStore::open(&path, &pw("nope")),
        Err(StoreError::Unlock)
    ));
}

#[test]
fn vault_garbage_file_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.age");
    std::fs::write(&path, b"not an age file").unwrap();
    assert!(matches!(
        VaultStore::open(&path, &pw("pass")),
        Err(StoreError::Corrupt)
    ));
}

#[test]
fn vault_file_does_not_contain_plaintext() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.age");
    let v = VaultStore::create(&path, &pw("pass")).unwrap();
    v.set(&key("distinctive-key-name"), &pw("s3cr3t")).unwrap();
    let raw = std::fs::read(&path).unwrap();
    for needle in [&b"s3cr3t"[..], b"distinctive-key-name"] {
        assert!(!raw.windows(needle.len()).any(|w| w == needle));
    }
}

#[cfg(unix)]
#[test]
fn vault_file_mode_is_0600() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub/vault.age");
    let v = VaultStore::create(&path, &pw("pass")).unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    v.set(&key("k"), &pw("v")).unwrap();
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn vault_create_refuses_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.age");
    VaultStore::create(&path, &pw("pass")).unwrap();
    match VaultStore::create(&path, &pw("pass")) {
        Err(StoreError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists),
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn vault_delete_then_get_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.age");
    let v = VaultStore::create(&path, &pw("pass")).unwrap();
    v.set(&key("k"), &pw("v")).unwrap();
    v.delete(&key("k")).unwrap();
    assert!(matches!(v.get(&key("k")), Err(StoreError::NotFound(_))));
    let v = VaultStore::open(&path, &pw("pass")).unwrap();
    assert!(matches!(v.get(&key("k")), Err(StoreError::NotFound(_))));
}

#[test]
fn vault_debug_does_not_leak() {
    let dir = tempfile::tempdir().unwrap();
    let v = VaultStore::create(&dir.path().join("v.age"), &pw("hunter2")).unwrap();
    v.set(&key("k"), &pw("s3cr3t")).unwrap();
    let out = format!("{v:?}");
    assert!(!out.contains("s3cr3t") && !out.contains("hunter2"));
}
