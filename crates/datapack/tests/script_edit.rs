#![allow(clippy::unwrap_used)]

use std::path::Path;

use datagear::AccessMode;
use datapack::script::{
    Approval, Fingerprint, ScriptError, add_approval, parse_approvals, read_approvals_src,
    revoke_approvals, save_script,
};

fn make_fingerprint(byte: char) -> Fingerprint {
    let hex: String = std::iter::repeat_n(byte, 64).collect();
    Fingerprint::try_from(format!("sha256:{hex}")).unwrap()
}

fn make_approval(script: &str, fp: Fingerprint) -> Approval {
    Approval {
        script: script.to_owned(),
        fingerprint: fp,
        modes: vec![AccessMode::View],
        connections: vec!["dev".to_owned()],
        environments: vec![],
        approved_by: "alice".to_owned(),
        approved_at: "2026-12-22T00:00:00Z".parse().unwrap(),
        note: None,
        signature: None,
    }
}

#[test]
fn save_rejects_escape() {
    let dir = tempfile::tempdir().unwrap();
    for bad in [
        "../x.sql",
        "a/../b.sql",
        "/tmp/x.sql",
        "x.txt",
        "",
        "noext",
        ".",
    ] {
        let err = save_script(dir.path(), Path::new(bad), "").unwrap_err();
        assert!(
            matches!(err, ScriptError::InvalidPath { .. }),
            "expected InvalidPath for {bad:?}, got {err:?}"
        );
    }
}

#[test]
fn save_creates_subdirs_and_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let written = save_script(dir.path(), Path::new("r/q.sql"), "SELECT 1").unwrap();
    assert_eq!(written, dir.path().join("r/q.sql"));
    assert_eq!(std::fs::read_to_string(&written).unwrap(), "SELECT 1");
}

#[cfg(unix)]
#[test]
fn save_preserves_mode() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("q.sql");
    std::fs::write(&target, "SELECT 0").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();

    save_script(dir.path(), Path::new("q.sql"), "SELECT 1").unwrap();
    let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640);

    let created = save_script(dir.path(), Path::new("new.sql"), "SELECT 2").unwrap();
    let new_mode = std::fs::metadata(&created).unwrap().permissions().mode() & 0o777;
    assert_eq!(new_mode, 0o644);
}

#[test]
fn add_then_revoke() {
    let dir = tempfile::tempdir().unwrap();
    let fp_a = make_fingerprint('a');
    let fp_b = make_fingerprint('b');

    add_approval(dir.path(), make_approval("a.sql", fp_a.clone())).unwrap();
    add_approval(dir.path(), make_approval("b.sql", fp_b.clone())).unwrap();

    let (removed, text) = revoke_approvals(dir.path(), &fp_a).unwrap();
    assert_eq!(removed, 1);
    let parsed = parse_approvals(&text).unwrap();
    assert_eq!(parsed.approvals.len(), 1);
    assert_eq!(parsed.approvals[0].fingerprint, fp_b);
    assert_eq!(
        read_approvals_src(dir.path()).unwrap().as_deref(),
        Some(text.as_str())
    );

    let (removed_again, text_again) = revoke_approvals(dir.path(), &fp_a).unwrap();
    assert_eq!(removed_again, 0);
    let parsed_again = parse_approvals(&text_again).unwrap();
    assert_eq!(parsed_again.approvals.len(), 1);
    assert_eq!(parsed_again.approvals[0].fingerprint, fp_b);
}

#[test]
fn add_creates_file() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(read_approvals_src(dir.path()).unwrap(), None);

    let fp = make_fingerprint('c');
    let created = add_approval(dir.path(), make_approval("c.sql", fp)).unwrap();
    assert_eq!(
        read_approvals_src(dir.path()).unwrap().as_deref(),
        Some(created.as_str())
    );
}
