#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use datapack::config::CredentialRef;
use datapack::credential::{
    CredentialKey, ExposeSecret, MemoryStore, ResolveError, SecretStore, SecretString, StoreError,
    resolve,
};
use datapack::registry::GearRegistry;
use support::fake_driver::FakeDriver;

#[test]
fn registry_lookup_and_ids() {
    let mut reg = GearRegistry::new();
    let (d1, _) = FakeDriver::new();
    let d2 = d1.clone().with_id("alpha");
    let d3 = d1.clone().with_id("fake");

    reg.register(Arc::new(d1));
    reg.register(Arc::new(d2));
    assert_eq!(reg.ids(), ["alpha", "fake"]);
    assert_eq!(reg.driver("alpha").unwrap().id(), "alpha");
    assert_eq!(reg.driver("fake").unwrap().default_port(), 1);
    assert!(reg.driver("missing").is_none());

    // Registering a second driver with the same id replaces the first.
    reg.register(Arc::new(d3));
    assert_eq!(reg.ids(), ["alpha", "fake"]);
    assert_eq!(reg.driver("fake").unwrap().id(), "fake");
}

#[test]
fn resolve_keyring_and_vault() {
    let keyring = MemoryStore::new();
    let vault = MemoryStore::new();
    keyring
        .set(
            &CredentialKey::new("k1").unwrap(),
            &SecretString::from("pw1"),
        )
        .unwrap();
    vault
        .set(
            &CredentialKey::new("k2").unwrap(),
            &SecretString::from("pw2"),
        )
        .unwrap();

    let none = resolve(&CredentialRef::None, &keyring, Some(&vault)).unwrap();
    assert!(none.password.is_none());

    let kr = resolve(
        &CredentialRef::Keyring { key: "k1".into() },
        &keyring,
        Some(&vault),
    )
    .unwrap();
    assert_eq!(kr.password.unwrap().expose_secret(), "pw1");

    let vt = resolve(
        &CredentialRef::Vault { key: "k2".into() },
        &keyring,
        Some(&vault),
    )
    .unwrap();
    assert_eq!(vt.password.unwrap().expose_secret(), "pw2");
}

#[test]
fn vault_ref_without_vault_is_unavailable() {
    let keyring = MemoryStore::new();
    let err = resolve(&CredentialRef::Vault { key: "k2".into() }, &keyring, None).unwrap_err();
    assert!(
        matches!(
            &err,
            ResolveError::Store(StoreError::Unavailable(msg)) if msg == "the vault is locked"
        ),
        "{err:?}"
    );
}

#[test]
fn gcp_refs_unsupported() {
    let keyring = MemoryStore::new();
    for (r, want) in [
        (CredentialRef::GcpAdc, "gcp-adc"),
        (CredentialRef::GcpIam, "gcp-iam"),
        (
            CredentialRef::SecretManager {
                resource: "projects/p/secrets/s/versions/latest".into(),
            },
            "secret-manager",
        ),
    ] {
        let err = resolve(&r, &keyring, None).unwrap_err();
        assert!(
            matches!(err, ResolveError::Unsupported(kind) if kind == want),
            "{err:?}"
        );
    }
}

#[test]
fn resolve_errors_never_leak() {
    let keyring = MemoryStore::new();
    let vault = MemoryStore::new();
    keyring
        .set(
            &CredentialKey::new("k1").unwrap(),
            &SecretString::from("s3cr3t-kr"),
        )
        .unwrap();
    vault
        .set(
            &CredentialKey::new("k2").unwrap(),
            &SecretString::from("s3cr3t-vt"),
        )
        .unwrap();

    let errs = [
        resolve(
            &CredentialRef::Keyring {
                key: "missing".into(),
            },
            &keyring,
            Some(&vault),
        )
        .unwrap_err(),
        resolve(
            &CredentialRef::Keyring { key: String::new() },
            &keyring,
            None,
        )
        .unwrap_err(),
        resolve(&CredentialRef::Vault { key: "k2".into() }, &keyring, None).unwrap_err(),
        resolve(&CredentialRef::GcpAdc, &keyring, Some(&vault)).unwrap_err(),
    ];
    for err in errs {
        let text = format!("{err:?} {err}");
        assert!(!text.contains("s3cr3t-kr"), "{text}");
        assert!(!text.contains("s3cr3t-vt"), "{text}");
    }
}
