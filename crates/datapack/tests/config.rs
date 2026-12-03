//! Connection profile parsing and validation.

use std::path::PathBuf;

use datagear::AccessMode;
use datapack::config::{ConfigError, CredentialRef, TlsMode, load_profiles, parse_profiles};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/connections.toml")
}

const BASE: &str = "name = \"a\"\ndriver = \"postgres\"\ncredential = { kind = \"none\" }\n";

fn one(extra: &str) -> String {
    format!("[[connection]]\n{BASE}{extra}\n")
}

fn parse_message(toml: &str) -> String {
    match parse_profiles(toml) {
        Err(ConfigError::Parse { message }) => message,
        other => panic!("expected Parse error, got {other:?}"),
    }
}

#[test]
fn parses_fixture() {
    let file = load_profiles(&fixture()).unwrap();
    assert_eq!(file.connections.len(), 2);
    let local = &file.connections[0];
    assert_eq!(local.name, "local-postgres");
    assert!(matches!(local.credential, CredentialRef::Keyring { .. }));
    assert_eq!(local.default_mode, AccessMode::View);
    assert_eq!(local.max_mode, AccessMode::View);
    assert!(local.db_guard);
    assert_eq!(local.tls, TlsMode::VerifyFull);
    let cloud = &file.connections[1];
    assert_eq!(cloud.credential, CredentialRef::GcpIam);
}

#[test]
fn password_field_is_rejected_without_echo() {
    let msg = parse_message(&one("password = \"hunter2\""));
    assert!(msg.contains("`password`"), "{msg}");
    assert!(msg.contains("keyring"), "{msg}");
    assert!(msg.contains("connection `a`"), "{msg}");
    assert!(!msg.contains("hunter2"), "{msg}");
}

#[test]
fn secret_keys_are_rejected_in_nested_tables_case_insensitively() {
    for extra in [
        "credential = { kind = \"keyring\", key = \"k\", Password = \"hunter2\" }",
        "[connection.mode_credentials.edit]\nkind = \"none\"\nTOKEN = \"hunter2\"",
        "[connection.credential]\nkind = \"none\"\n[connection.credential.extra]\nprivate_key = \"hunter2\"",
    ] {
        // Replace the base credential so the TOML stays well formed.
        let toml = format!(
            "[[connection]]
name = \"a\"
driver = \"postgres\"
{extra}
"
        );
        let msg = parse_message(&toml);
        assert!(msg.contains("keyring"), "{msg}");
        assert!(!msg.contains("hunter2"), "{msg}");
    }
}

#[test]
fn secret_in_unnamed_connection_uses_index() {
    let toml = "[[connection]]\nname = \"ok\"\ndriver = \"x\"\ncredential = { kind = \"none\" }\n\
                [[connection]]\ndriver = \"x\"\nsecret = \"hunter2\"\n";
    let msg = parse_message(toml);
    assert!(msg.contains("`secret`"), "{msg}");
    assert!(msg.contains("#1"), "{msg}");
    assert!(!msg.contains("hunter2"), "{msg}");
}

#[test]
fn malformed_toml_does_not_echo_values() {
    let msg = parse_message("[[connection]]\nname = \"a\"\npassword = \"hunter2\"\nbroken = = 1\n");
    assert!(!msg.contains("hunter2"), "{msg}");
    assert!(msg.contains("line"), "{msg}");
}

#[test]
fn deserialize_errors_never_echo_values() {
    for extra in [
        "port = \"hunter2\"",
        "default_mode = \"hunter2\"",
        "tls = \"hunter2\"",
        "credential = { kind = \"hunter2\" }",
        "port = 99999",
        "host = 123456",
        "db_guard = 424242",
    ] {
        // Later keys override nothing; duplicates would be a TOML error, so
        // build the profile without the base credential when overriding it.
        let base = if extra.starts_with("credential") {
            "name = \"a\"\ndriver = \"postgres\"\n"
        } else {
            BASE
        };
        let msg = parse_message(&format!("[[connection]]\n{base}{extra}\n"));
        for secret in ["hunter2", "99999", "123456", "424242"] {
            assert!(!msg.contains(secret), "{extra}: {msg}");
        }
        assert!(msg.contains("line"), "{extra}: {msg}");
    }
}

#[test]
fn invalid_value_names_the_key() {
    let msg = parse_message(&one("tls = \"hunter2\""));
    assert!(msg.contains("`tls`"), "{msg}");
}

#[test]
fn default_above_ceiling_is_invalid() {
    let err = parse_profiles(&one("default_mode = \"edit\"\nmax_mode = \"view\"")).unwrap_err();
    assert!(matches!(err, ConfigError::Invalid { .. }), "{err:?}");
}

#[test]
fn mode_credential_above_ceiling_is_invalid() {
    let toml =
        format!("[[connection]]\n{BASE}[connection.mode_credentials.admin]\nkind = \"gcp-iam\"\n");
    let err = parse_profiles(&toml).unwrap_err();
    assert!(matches!(err, ConfigError::Invalid { .. }), "{err:?}");
}

#[test]
fn invalid_credential_keys_are_rejected_without_echo() {
    let cases = [
        "[[connection]]\nname = \"a\"\ndriver = \"postgres\"\n\
         credential = { kind = \"keyring\", key = \"\" }\n",
        "[[connection]]\nname = \"a\"\ndriver = \"postgres\"\n\
         credential = { kind = \"vault\", key = \"pg\\u0007bell\" }\n",
        "[[connection]]\nname = \"a\"\ndriver = \"postgres\"\n\
         credential = { kind = \"keyring\", key = \"pg\" }\n\
         [connection.mode_credentials.view]\nkind = \"keyring\"\nkey = \"pg\\nbell\"\n",
    ];
    for toml in cases {
        let err = parse_profiles(toml).unwrap_err();
        match &err {
            ConfigError::Invalid { profile, reason } => {
                assert_eq!(profile, "a");
                assert_eq!(
                    reason,
                    "credential key is empty or contains control characters"
                );
            }
            other => panic!("expected Invalid, got {other:?}"),
        }
        assert!(!err.to_string().contains("bell"), "{err}");
    }
}

#[test]
fn duplicate_names_rejected() {
    let toml = format!("{}{}", one(""), one(""));
    let err = parse_profiles(&toml).unwrap_err();
    assert!(
        matches!(err, ConfigError::Duplicate { ref name } if name == "a"),
        "{err:?}"
    );
}

#[test]
fn unknown_field_rejected() {
    let msg = parse_message(&one("hots = \"x\""));
    assert!(msg.contains("hots"), "{msg}");
}

#[test]
fn per_mode_credential_falls_back() {
    let toml = format!(
        "[[connection]]\n{BASE}max_mode = \"edit\"\n[connection.mode_credentials.view]\nkind = \"gcp-adc\"\n"
    );
    let file = parse_profiles(&toml).unwrap();
    let p = &file.connections[0];
    assert_eq!(p.credential_for(AccessMode::View), &CredentialRef::GcpAdc);
    assert_eq!(p.credential_for(AccessMode::Edit), &CredentialRef::None);
}

#[test]
fn insecure_tls_must_be_explicit() {
    let p = &parse_profiles(&one("")).unwrap().connections[0];
    assert_eq!(p.tls, TlsMode::VerifyFull);
    let p = &parse_profiles(&one("tls = \"insecure-skip-verify\""))
        .unwrap()
        .connections[0];
    assert_eq!(p.tls, TlsMode::InsecureSkipVerify);
}

#[test]
fn missing_file_is_io_error() {
    let err = load_profiles(&fixture().with_file_name("nope.toml")).unwrap_err();
    assert!(matches!(err, ConfigError::Io(_)), "{err:?}");
}
