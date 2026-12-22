#![allow(clippy::unwrap_used, clippy::duration_suboptimal_units)]

use std::collections::BTreeMap;
use std::time::{Duration, UNIX_EPOCH};

use datagear::AccessMode;
use datagear::template::{VarDecl, VariableType};
use datapack::history::{
    HistoryEntry, HistoryOutcome, HistoryStore, HistoryVar, format_utc, history_vars,
};
use secrecy::SecretString;

fn sample_entry(sql: &str, vars: Vec<HistoryVar>) -> HistoryEntry {
    HistoryEntry {
        at: format_utc(UNIX_EPOCH + Duration::from_secs(1_733_788_800)),
        connection: "local-pg".to_owned(),
        login_mode: AccessMode::View,
        sql: sql.to_owned(),
        script: None,
        fingerprint: None,
        approved_by: None,
        verified: None,
        vars,
        outcome: HistoryOutcome::Ok { rows: 1 },
        elapsed_ms: 12,
    }
}

#[test]
fn secret_values_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    let store = HistoryStore::open(path.clone());

    let mut decls = BTreeMap::new();
    decls.insert(
        "NAME".to_owned(),
        VarDecl {
            ty: VariableType::Text,
            nullable: false,
            secret: false,
            default: None,
        },
    );
    decls.insert(
        "PW".to_owned(),
        VarDecl {
            ty: VariableType::Text,
            nullable: false,
            secret: true,
            default: None,
        },
    );

    let mut inputs = BTreeMap::new();
    inputs.insert("NAME".to_owned(), SecretString::from("alice"));
    inputs.insert("PW".to_owned(), SecretString::from("hunter2-secret"));

    let vars = history_vars(&decls, &inputs);
    assert_eq!(
        vars,
        vec![
            HistoryVar {
                name: "NAME".to_owned(),
                value: Some("alice".to_owned()),
                secret: false,
            },
            HistoryVar {
                name: "PW".to_owned(),
                value: None,
                secret: true,
            },
        ]
    );

    let entry = sample_entry("SELECT 1", vars);
    store.append(&entry).unwrap();

    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("hunter2-secret"));
    assert!(raw.contains(r#""name":"PW","value":null,"secret":true"#));
    assert!(raw.contains(r#""name":"NAME","value":"alice","secret":false"#));
}

#[test]
fn recent_is_newest_first_and_limited() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    let store = HistoryStore::open(path);

    for i in 1..=5 {
        store.append(&sample_entry(&i.to_string(), vec![])).unwrap();
    }

    let got = store.recent(3).unwrap();
    let sqls: Vec<&str> = got.iter().map(|e| e.sql.as_str()).collect();
    assert_eq!(sqls, vec!["5", "4", "3"]);
}

#[test]
fn skips_corrupt_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    let store = HistoryStore::open(path.clone());

    std::fs::write(&path, b"not json\n\xff\xfe\n").unwrap();
    store.append(&sample_entry("SELECT 1", vec![])).unwrap();

    let got = store.recent(10).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].sql, "SELECT 1");
}

#[test]
fn missing_file_returns_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("history.jsonl");
    let store = HistoryStore::open(path);

    assert!(store.recent(10).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn file_mode_is_0600() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub").join("history.jsonl");
    let store = HistoryStore::open(path.clone());

    store.append(&sample_entry("SELECT 1", vec![])).unwrap();

    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn rotates_at_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    let rotated = dir.path().join("history.1.jsonl");
    let store = HistoryStore::with_limit(path.clone(), 200);

    for i in 0..5 {
        let mut entry = sample_entry(&i.to_string(), vec![]);
        entry.at = String::new();
        entry.connection = "c".to_owned();
        entry.elapsed_ms = 0;
        store.append(&entry).unwrap();
    }

    assert!(rotated.exists());
    let new_len = std::fs::metadata(&path).unwrap().len();
    assert!(
        new_len < 200,
        "expected rotated file < 200 bytes, got {new_len}"
    );
    let recent = store.recent(10).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].sql, "4");
}

#[test]
fn utc_format() {
    assert_eq!(
        format_utc(UNIX_EPOCH + Duration::from_secs(1_733_788_800)),
        "2024-12-10T00:00:00Z"
    );
    assert_eq!(format_utc(UNIX_EPOCH), "1970-01-01T00:00:00Z");
    assert_eq!(
        format_utc(UNIX_EPOCH + Duration::from_secs(1_709_164_799)),
        "2024-02-28T23:59:59Z"
    );
    assert_eq!(
        format_utc(UNIX_EPOCH + Duration::from_secs(1_709_251_199)),
        "2024-02-29T23:59:59Z"
    );
}
