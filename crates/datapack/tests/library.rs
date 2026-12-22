#![allow(clippy::unwrap_used)]

use std::path::Path;

use datapack::script::{
    LibraryKind, LibraryRef, LibraryScript, LoadedLibrary, TrustState, TrustStore,
    all_effective_approvals, library_refs, load_library, personal_library_dir,
};

const FP: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

fn one_approval_toml() -> String {
    format!(
        "[[approval]]\n\
         script = \"a.sql\"\n\
         fingerprint = \"{FP}\"\n\
         modes = [\"view\"]\n\
         connections = [\"c\"]\n\
         approved_by = \"me\"\n\
         approved_at = 2026-12-03T10:00:00Z\n"
    )
}

fn write_file(path: &Path, contents: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

fn open_trust(dir: &Path, personal: Option<&Path>) -> TrustStore {
    TrustStore::open(&dir.join("data").join("trust.toml"), personal).unwrap()
}

fn assert_traits<T: Clone + PartialEq + Eq + std::fmt::Debug>() {}

#[test]
fn library_types_derive_required_traits() {
    assert_traits::<LibraryKind>();
    assert_traits::<LibraryRef>();
    assert_traits::<LibraryScript>();
    assert_traits::<LoadedLibrary>();
    if let Some(p) = personal_library_dir() {
        assert_eq!(p.file_name().and_then(|n| n.to_str()), Some("scripts"));
    }
}

#[test]
fn scans_nested_sql_and_skips_hidden() {
    let tmp = tempfile::tempdir().unwrap();
    let team = tmp.path().join("team");
    write_file(&team.join("sub").join("b.sql"), b"SELECT 2;\n");
    write_file(&team.join("a.sql"), b"SELECT 1;\n");
    write_file(&team.join(".git").join("x.sql"), b"SELECT 3;\n");
    write_file(&team.join(".hidden.sql"), b"SELECT 4;\n");
    write_file(&team.join("notes.txt"), b"not sql\n");

    #[cfg(unix)]
    {
        let outside = tmp.path().join("outside.sql");
        write_file(&outside, b"SELECT 5;\n");
        std::os::unix::fs::symlink(&outside, team.join("link.sql")).unwrap();

        let outside_dir = tmp.path().join("outside_dir");
        write_file(&outside_dir.join("nested.sql"), b"SELECT 6;\n");
        std::os::unix::fs::symlink(&outside_dir, team.join("dir_link")).unwrap();
    }

    let trust = open_trust(tmp.path(), None);
    let lib = LibraryRef {
        label: "team".to_owned(),
        dir: team,
        kind: LibraryKind::Shared,
    };
    let loaded = load_library(&lib, &trust);
    let ids: Vec<&str> = loaded.scripts.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["team/a", "team/sub/b"]);
    assert!(loaded.scripts.iter().all(|s| s.file.is_ok()));
}

#[test]
fn skips_entries_deeper_than_max_depth() {
    let tmp = tempfile::tempdir().unwrap();
    let team = tmp.path().join("team");
    let mut depth_8 = team.clone();
    for i in 1..=7 {
        depth_8 = depth_8.join(format!("d{i}"));
    }
    write_file(&depth_8.join("ok.sql"), b"SELECT 1;\n");
    write_file(&depth_8.join("d8").join("too_deep.sql"), b"SELECT 2;\n");

    let trust = open_trust(tmp.path(), None);
    let lib = LibraryRef {
        label: "team".to_owned(),
        dir: team,
        kind: LibraryKind::Shared,
    };
    let loaded = load_library(&lib, &trust);
    let ids: Vec<&str> = loaded.scripts.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["team/d1/d2/d3/d4/d5/d6/d7/ok"]);
}

#[test]
fn bad_file_is_listed_not_fatal() {
    let tmp = tempfile::tempdir().unwrap();
    let team = tmp.path().join("team");
    write_file(&team.join("bad.sql"), &[0xff, 0xfe]);
    write_file(&team.join("good.sql"), b"SELECT 1;\n");

    let trust = open_trust(tmp.path(), None);
    let lib = LibraryRef {
        label: "team".to_owned(),
        dir: team,
        kind: LibraryKind::Shared,
    };
    let loaded = load_library(&lib, &trust);
    assert_eq!(loaded.scripts.len(), 2);

    let bad = loaded.scripts.iter().find(|s| s.id == "team/bad").unwrap();
    let err = bad.file.as_ref().unwrap_err();
    assert!(
        !err.contains('\u{fffd}'),
        "unexpected replacement char: {err}"
    );

    let good = loaded.scripts.iter().find(|s| s.id == "team/good").unwrap();
    assert!(good.file.is_ok());
}

#[test]
fn untrusted_library_contributes_no_approvals() {
    let tmp = tempfile::tempdir().unwrap();
    let team = tmp.path().join("team");
    let approvals_src = one_approval_toml();
    write_file(&team.join("a.sql"), b"SELECT 1;\n");
    write_file(&team.join("approvals.toml"), approvals_src.as_bytes());

    let mut trust = open_trust(tmp.path(), None);
    let lib = LibraryRef {
        label: "team".to_owned(),
        dir: team.clone(),
        kind: LibraryKind::Shared,
    };

    let loaded = load_library(&lib, &trust);
    assert_eq!(loaded.trust, TrustState::Untrusted);
    assert_eq!(
        loaded.approvals_src.as_deref(),
        Some(approvals_src.as_str())
    );
    assert!(loaded.approvals_error.is_none());
    assert!(all_effective_approvals(&[loaded]).is_empty());

    trust.trust(&team, &approvals_src).unwrap();
    let reloaded = load_library(&lib, &trust);
    assert_eq!(reloaded.trust, TrustState::Trusted);
    assert_eq!(all_effective_approvals(&[reloaded]).len(), 1);
}

#[test]
fn personal_library_needs_no_trust() {
    let tmp = tempfile::tempdir().unwrap();
    let personal = tmp.path().join("data").join("scripts");
    let trust = open_trust(tmp.path(), Some(&personal));
    let lib = LibraryRef {
        label: "personal".to_owned(),
        dir: personal.clone(),
        kind: LibraryKind::Personal,
    };

    // Missing personal directory on first launch loads cleanly as empty.
    let missing = load_library(&lib, &trust);
    assert_eq!(missing.trust, TrustState::Personal);
    assert!(missing.scripts.is_empty());
    assert!(missing.approvals.approvals.is_empty());
    assert!(missing.approvals_src.is_none());
    assert!(missing.approvals_error.is_none());

    let approvals_src = one_approval_toml();
    write_file(&personal.join("a.sql"), b"SELECT 1;\n");
    write_file(&personal.join("approvals.toml"), approvals_src.as_bytes());

    let loaded = load_library(&lib, &trust);
    assert_eq!(loaded.trust, TrustState::Personal);
    assert_eq!(loaded.scripts.len(), 1);
    assert_eq!(
        loaded.approvals_src.as_deref(),
        Some(approvals_src.as_str())
    );
    assert!(loaded.approvals_error.is_none());
    assert_eq!(all_effective_approvals(&[loaded]).len(), 1);
}

#[test]
fn shared_library_without_approvals_file() {
    let tmp = tempfile::tempdir().unwrap();
    let team = tmp.path().join("team");
    write_file(&team.join("a.sql"), b"SELECT 1;\n");

    let trust = open_trust(tmp.path(), None);
    let lib = LibraryRef {
        label: "team".to_owned(),
        dir: team,
        kind: LibraryKind::Shared,
    };
    let loaded = load_library(&lib, &trust);
    assert_eq!(loaded.scripts.len(), 1);
    assert_eq!(loaded.trust, TrustState::Untrusted);
    assert!(loaded.approvals.approvals.is_empty());
    assert!(loaded.approvals_src.is_none());
    assert!(loaded.approvals_error.is_none());
}

#[test]
fn duplicate_labels_get_suffix() {
    let tmp = tempfile::tempdir().unwrap();
    let personal = tmp.path().join("personal_dir");
    let shared_one = tmp.path().join("a").join("sql");
    let shared_two = tmp.path().join("b").join("sql");

    let refs = library_refs(Some(&personal), &[shared_one.clone(), shared_two.clone()]);
    let labels: Vec<&str> = refs.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, vec!["personal", "sql", "sql-2"]);
    assert_eq!(refs[0].kind, LibraryKind::Personal);
    assert_eq!(refs[0].dir, personal);
    assert_eq!(refs[1].kind, LibraryKind::Shared);
    assert_eq!(refs[1].dir, shared_one);
    assert_eq!(refs[2].kind, LibraryKind::Shared);
    assert_eq!(refs[2].dir, shared_two);
}

#[test]
fn malformed_approvals_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let team = tmp.path().join("team");
    write_file(&team.join("a.sql"), b"SELECT 1;\n");
    write_file(&team.join("approvals.toml"), b"bogus = 1\n");

    let trust = open_trust(tmp.path(), None);
    let lib = LibraryRef {
        label: "team".to_owned(),
        dir: team,
        kind: LibraryKind::Shared,
    };
    let loaded = load_library(&lib, &trust);
    assert_eq!(loaded.scripts.len(), 1);
    assert_eq!(loaded.trust, TrustState::Untrusted);
    assert!(loaded.approvals_error.is_some());
    assert!(loaded.approvals.approvals.is_empty());
    assert_eq!(loaded.approvals_src.as_deref(), Some("bogus = 1\n"));
}
