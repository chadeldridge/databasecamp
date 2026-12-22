#![allow(clippy::unwrap_used)]

use datagear::sql::SqlDialect;
use datapack::script::{ScriptError, load_script, parse_script};

fn fixture() -> String {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/scripts/find-person.sql"
    );
    std::fs::read_to_string(p).unwrap()
}

#[test]
fn parses_fixture() {
    let f = parse_script(&fixture()).unwrap();
    assert_eq!(f.name, "Find person");
    assert_eq!(f.dialect, "postgres");
    assert_eq!(f.vars.len(), 2);
    assert_eq!(f.vars["SINCE"].default.as_deref(), Some("2020-01-01"));
    assert!(f.body.starts_with("SELECT"));
    let s = load_script(&fixture(), &SqlDialect::postgres()).unwrap();
    assert_eq!(s.parameterized.params, ["NAME", "SINCE"]);
}

#[test]
fn no_header_is_plain_script() {
    let f = parse_script("SELECT 1;\n").unwrap();
    assert_eq!((f.name.as_str(), f.dialect.as_str()), ("", ""));
    assert!(f.vars.is_empty());
    assert_eq!(f.body, "SELECT 1;\n");
}

#[test]
fn crlf_header_and_body_preserved() {
    let src = "-- dbc:script  \r\n-- name = \"x\"\r\n--\r\nSELECT 1;\r\n";
    let f = parse_script(src).unwrap();
    assert_eq!(f.name, "x");
    assert_eq!(f.body, "SELECT 1;\r\n");
}

#[test]
fn undeclared_variable_rejected() {
    let src = "-- dbc:script\n-- name = \"x\"\nSELECT {{A}};\n";
    let e = load_script(src, &SqlDialect::postgres()).unwrap_err();
    assert!(matches!(e, ScriptError::Undeclared { name } if name == "A"));
}

#[test]
fn unused_declaration_rejected() {
    let src = "-- dbc:script\n-- name = \"x\"\n-- [vars.A]\n-- type = \"text\"\nSELECT 1;\n";
    let e = load_script(src, &SqlDialect::postgres()).unwrap_err();
    assert!(matches!(e, ScriptError::Unused { name } if name == "A"));
}

#[test]
fn dialect_mismatch_rejected() {
    let src = "-- dbc:script\n-- name = \"x\"\n-- dialect = \"mysql\"\nSELECT 1;\n";
    let e = load_script(src, &SqlDialect::postgres()).unwrap_err();
    assert!(matches!(e, ScriptError::DialectMismatch { .. }));
}

#[test]
fn secret_default_not_echoed() {
    let src = "-- dbc:script\n-- name = \"x\"\n-- [vars.P]\n-- type = \"text\"\n-- secret = \"yes\"\n-- default = \"hunter2\"\nSELECT {{P}};\n";
    let e = parse_script(src).unwrap_err();
    let ScriptError::Header { line, message } = &e else {
        panic!("{e:?}")
    };
    assert_eq!(*line, 5);
    assert!(!message.contains("hunter2") && !e.to_string().contains("hunter2"));
}

#[test]
fn unknown_key_and_bad_syntax_are_header_errors() {
    let e = parse_script("-- dbc:script\n-- name = \"x\"\n-- bogus = 1\nSELECT 1;").unwrap_err();
    assert!(matches!(e, ScriptError::Header { line: 3, .. }));
    let e = parse_script("-- dbc:script\n-- name = \"x\"\n-- = = hunter2\nSELECT 1;").unwrap_err();
    assert!(matches!(&e, ScriptError::Header { line: 3, message } if !message.contains("hunter2")));
}

#[test]
fn name_required_and_var_names_checked() {
    assert!(matches!(
        parse_script("-- dbc:script\n-- description = \"d\"\nSELECT 1;").unwrap_err(),
        ScriptError::Header { .. }
    ));
    let src = "-- dbc:script\n-- name = \"x\"\n-- [vars.\"a b\"]\n-- type = \"text\"\nSELECT 1;";
    assert!(matches!(
        parse_script(src).unwrap_err(),
        ScriptError::Header { .. }
    ));
}

#[test]
fn secret_non_text_rejected_at_load() {
    let src = "-- dbc:script\n-- name = \"x\"\n-- [vars.N]\n-- type = \"integer\"\n-- secret = true\nSELECT {{N}};";
    assert!(matches!(
        parse_script(src).unwrap_err(),
        ScriptError::Variable(_)
    ));
}

#[test]
fn secret_with_default_rejected_without_echo() {
    let src = "-- dbc:script\n-- name = \"x\"\n-- [vars.P]\n-- type = \"text\"\n-- secret = true\n-- default = \"hunter2\"\nSELECT {{P}};\n";
    let e = parse_script(src).unwrap_err();
    assert!(matches!(e, ScriptError::Variable(_)));
    assert!(!e.to_string().contains("hunter2"));
}

mod approvals {
    use datagear::AccessMode;
    use datapack::config::ConnectionProfile;
    use datapack::script::{
        Approval, ApprovalsFile, Fingerprint, fingerprint, load_script, parse_approvals,
        render_approvals,
    };

    use super::SqlDialect;

    fn fp(src: &str, dialect: &str) -> Fingerprint {
        let d = if dialect == "mysql" {
            SqlDialect::mysql()
        } else {
            SqlDialect::postgres()
        };
        fingerprint(&load_script(src, &d).unwrap(), dialect)
    }

    const BASE: &str = "-- dbc:script\n-- name = \"x\"\n-- [vars.N]\n-- type = \"text\"\nSELECT 'a', {{N}}\nFROM t;\n";

    #[test]
    fn fingerprint_normalises_only_line_endings_and_trailing_space() {
        let base = fp(BASE, "postgres");
        let s = base.as_str().strip_prefix("sha256:").unwrap();
        assert_eq!(s.len(), 64);
        assert!(
            s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        let messy = BASE.replace('\n', " \t\r\n");
        let messy = messy.replacen("-- dbc:script \t\r\n", "-- dbc:script\n", 1);
        assert_eq!(fp(&messy, "postgres"), base);
        assert_ne!(fp(&BASE.replace("'a'", "'b'"), "postgres"), base);
        assert_ne!(
            fp(&BASE.replace("\"text\"", "\"integer\""), "postgres"),
            base
        );
        assert_ne!(fp(BASE, "mysql"), base);
        assert_ne!(fp(&BASE.replace("FROM", " FROM"), "postgres"), base);
    }

    fn var(name: &str, extra: &str) -> String {
        format!("-- [vars.{name}]\n-- type = \"text\"\n{extra}")
    }

    #[test]
    fn fingerprint_binds_param_order() {
        let h = "-- dbc:script\n-- name = \"x\"\n";
        let decl = format!("{}{}", var("A", ""), var("B", ""));
        let pg = |b: &str| format!("{h}{decl}{b}");
        assert_ne!(
            fp(&pg("UPDATE t SET r = {{A}} WHERE id = {{B}}"), "postgres"),
            fp(&pg("UPDATE t SET r = {{B}} WHERE id = {{A}}"), "postgres")
        );
        assert_ne!(
            fp(
                &pg("SELECT 1 WHERE a = {{A}} OR b = {{A}}; SELECT {{B}}"),
                "mysql"
            ),
            fp(
                &pg("SELECT 1 WHERE a = {{A}} OR b = {{B}}; SELECT {{A}}"),
                "mysql"
            )
        );
    }

    #[test]
    fn fingerprint_is_unambiguous() {
        let h = "-- dbc:script\n-- name = \"x\"\n";
        // Under the first scheme these two collided: both hashed the same
        // three `var` lines.
        let tail = "var B text nullable=false secret=false default=";
        let one = format!(
            "{h}{}{}SELECT {{{{A}}}}, {{{{B}}}}",
            var("A", &format!("-- default = \"x\\n{tail}y\"\n")),
            var("B", "-- default = \"z\"\n")
        );
        let two = format!(
            "{h}{}{}SELECT {{{{A}}}}, {{{{B}}}}",
            var("A", "-- default = \"x\"\n"),
            var("B", &format!("-- default = \"y\\n{tail}z\"\n"))
        );
        assert_ne!(fp(&one, "postgres"), fp(&two, "postgres"));
        let dash = fp(
            &format!("{h}{}SELECT {{{{A}}}}", var("A", "-- default = \"-\"\n")),
            "postgres",
        );
        let none = fp(&format!("{h}{}SELECT {{{{A}}}}", var("A", "")), "postgres");
        assert_ne!(dash, none);
    }

    fn profile(name: &str, env: Option<&str>) -> ConnectionProfile {
        let env = env.map_or(String::new(), |e| format!("environment = \"{e}\"\n"));
        toml::from_str(&format!(
            "name = \"{name}\"\ndriver = \"postgres\"\n{env}[credential]\nkind = \"none\"\n"
        ))
        .unwrap()
    }

    fn approval(extra: &str) -> Approval {
        toml::from_str(&format!(
            "script = \"a.sql\"\nfingerprint = \"{}\"\nmodes = [\"view\"]\napproved_by = \"me\"\napproved_at = 2026-12-03T10:00:00Z\n{extra}",
            fp(BASE, "postgres")
        ))
        .unwrap()
    }

    #[test]
    fn approval_scoped_to_connection_or_environment() {
        let f = fp(BASE, "postgres");
        let a = approval("connections = [\"reporting-dev\"]\n");
        assert!(a.applies(&f, AccessMode::View, &profile("reporting-dev", None)));
        assert!(!a.applies(&f, AccessMode::View, &profile("reporting-prod", None)));
        let a = approval("environments = [\"prod\"]\n");
        assert!(a.applies(&f, AccessMode::View, &profile("x", Some("prod"))));
        assert!(!a.applies(&f, AccessMode::View, &profile("x", Some("dev"))));
        assert!(!a.applies(&f, AccessMode::View, &profile("x", None)));
        let a = approval("");
        assert!(!a.applies(&f, AccessMode::View, &profile("x", Some("prod"))));
        let other = fp(&BASE.replace("'a'", "'b'"), "postgres");
        assert!(!approval("connections = [\"x\"]\n").applies(
            &other,
            AccessMode::View,
            &profile("x", None)
        ));
    }

    #[test]
    fn approval_requires_listed_mode() {
        let f = fp(BASE, "postgres");
        let a = approval("connections = [\"x\"]\n");
        assert!(a.applies(&f, AccessMode::View, &profile("x", None)));
        assert!(!a.applies(&f, AccessMode::Edit, &profile("x", None)));
    }

    #[test]
    fn approvals_round_trip() {
        let mut a = approval("connections = [\"x\"]\nnote = \"ok\"\n");
        a.environments = vec!["prod".into()];
        let file = ApprovalsFile { approvals: vec![a] };
        assert_eq!(parse_approvals(&render_approvals(&file)).unwrap(), file);
        assert_eq!(parse_approvals("").unwrap(), ApprovalsFile::default());
    }

    #[test]
    fn approvals_reject_unknown_keys_and_bad_fingerprints() {
        let ok = render_approvals(&ApprovalsFile {
            approvals: vec![approval("connections = [\"x\"]\n")],
        });
        assert!(parse_approvals(&format!("{ok}\nbogus = 1\n")).is_err());
        let bad = ok.replace("sha256:", "sha1:SECRETISH");
        let err = parse_approvals(&bad).unwrap_err().to_string();
        assert!(err.contains("fingerprint"), "{err}");
        assert!(!err.contains("SECRETISH"), "{err}");
    }
}

mod trust {
    use std::fmt::Write as _;

    use datapack::script::{
        ApprovalsFile, ScriptError, TrustState, TrustStore, effective_approvals, parse_approvals,
    };

    const FP: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

    fn approvals_src(n: usize) -> String {
        let mut s = String::new();
        for i in 0..n {
            let _ = write!(
                s,
                "[[approval]]\nscript = \"s{i}.sql\"\nfingerprint = \"{FP}\"\nmodes = [\"view\"]\nconnections = [\"c\"]\napproved_by = \"x\"\napproved_at = 2026-12-03T10:00:00Z\n\n"
            );
        }
        s
    }

    fn setup() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let lib = d.path().join("lib");
        std::fs::create_dir(&lib).unwrap();
        let tf = d.path().join("data").join("trust.toml");
        (d, lib, tf)
    }

    fn effective(state: &TrustState, src: &str) -> ApprovalsFile {
        effective_approvals(state, parse_approvals(src).unwrap())
    }

    #[test]
    fn untrusted_library_has_no_approvals() {
        let (_d, lib, tf) = setup();
        let store = TrustStore::open(&tf, None).unwrap();
        let src = approvals_src(1);
        let st = store.state(&lib, &src);
        assert_eq!(st, TrustState::Untrusted);
        assert!(effective(&st, &src).approvals.is_empty());
    }

    #[test]
    fn trusted_library_keeps_approvals() {
        let (_d, lib, tf) = setup();
        let mut store = TrustStore::open(&tf, None).unwrap();
        let src = approvals_src(1);
        store.trust(&lib, &src).unwrap();
        let st = store.state(&lib, &src);
        assert_eq!(st, TrustState::Trusted);
        assert_eq!(effective(&st, &src).approvals.len(), 1);
        // Survives a reopen.
        let again = TrustStore::open(&tf, None).unwrap();
        assert_eq!(again.state(&lib, &src), TrustState::Trusted);
    }

    #[test]
    fn edited_approvals_need_retrust() {
        let (_d, lib, tf) = setup();
        let mut store = TrustStore::open(&tf, None).unwrap();
        let old = approvals_src(1);
        store.trust(&lib, &old).unwrap();
        let new = approvals_src(2);
        let st = store.state(&lib, &new);
        assert_eq!(
            st,
            TrustState::Changed {
                previous: old.clone()
            }
        );
        assert!(effective(&st, &new).approvals.is_empty());
        store.trust(&lib, &new).unwrap();
        assert_eq!(store.state(&lib, &new), TrustState::Trusted);
    }

    #[cfg(unix)]
    #[test]
    fn trust_file_mode_is_0600() {
        use std::os::unix::fs::PermissionsExt;
        let (_d, lib, tf) = setup();
        let mut store = TrustStore::open(&tf, None).unwrap();
        store.trust(&lib, &approvals_src(1)).unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&tf), 0o600);
        assert_eq!(mode(tf.parent().unwrap()), 0o700);
    }

    #[test]
    fn untrust_removes_entry() {
        let (_d, lib, tf) = setup();
        let mut store = TrustStore::open(&tf, None).unwrap();
        let src = approvals_src(1);
        store.trust(&lib, &src).unwrap();
        store.untrust(&lib).unwrap();
        assert_eq!(store.state(&lib, &src), TrustState::Untrusted);
        let again = TrustStore::open(&tf, None).unwrap();
        assert_eq!(again.state(&lib, &src), TrustState::Untrusted);
    }

    #[test]
    fn personal_library_needs_no_trust() {
        let (d, lib, tf) = setup();
        let store = TrustStore::open(&tf, Some(&lib)).unwrap();
        assert_eq!(store.state(&lib, &approvals_src(1)), TrustState::Personal);
        let other = d.path().join("other");
        std::fs::create_dir(&other).unwrap();
        assert_eq!(store.state(&other, ""), TrustState::Untrusted);
    }

    #[test]
    fn missing_library_is_untrusted_and_cannot_be_trusted() {
        let (d, _lib, tf) = setup();
        let mut store = TrustStore::open(&tf, None).unwrap();
        let gone = d.path().join("gone");
        assert_eq!(store.state(&gone, ""), TrustState::Untrusted);
        assert!(store.trust(&gone, "").is_err());
    }

    #[test]
    fn corrupt_trust_file_is_an_error() {
        let (_d, _lib, tf) = setup();
        std::fs::create_dir_all(tf.parent().unwrap()).unwrap();
        std::fs::write(&tf, "[[library]]\nbogus = 1\n").unwrap();
        assert!(TrustStore::open(&tf, None).is_err());
    }

    #[test]
    fn paths_are_canonicalised() {
        let (_d, lib, tf) = setup();
        let mut store = TrustStore::open(&tf, None).unwrap();
        let src = approvals_src(1);
        store.trust(&lib, &src).unwrap();
        let indirect = lib.join("..").join("lib");
        assert_eq!(store.state(&indirect, &src), TrustState::Trusted);
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_library_path_is_rejected() {
        use std::os::unix::ffi::OsStrExt;
        let (d, _lib, tf) = setup();
        let bad = d.path().join(std::ffi::OsStr::from_bytes(b"lib\xff"));
        // Some filesystems (APFS) forbid non-UTF-8 names, which rules the case out.
        if std::fs::create_dir(&bad).is_err() {
            return;
        }
        let mut store = TrustStore::open(&tf, None).unwrap();
        let err = store.trust(&bad, "").unwrap_err();
        assert!(matches!(&err, ScriptError::Io(e) if e.kind() == std::io::ErrorKind::InvalidInput));
        assert_eq!(store.state(&bad, ""), TrustState::Untrusted);
    }

    #[cfg(unix)]
    #[test]
    fn personal_dir_created_later_under_symlink_is_personal() {
        let (d, _lib, tf) = setup();
        let real = d.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = d.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let personal = link.join("scripts");
        let store = TrustStore::open(&tf, Some(&personal)).unwrap();
        std::fs::create_dir(&personal).unwrap();
        assert_eq!(store.state(&real.join("scripts"), ""), TrustState::Personal);
    }

    #[test]
    fn load_effective_approvals_ties_state_to_parsed_text() {
        let (_d, lib, tf) = setup();
        let mut store = TrustStore::open(&tf, None).unwrap();
        let src = approvals_src(1);
        let (st, f) = store.load_effective_approvals(&lib, &src).unwrap();
        assert_eq!((st, f.approvals.len()), (TrustState::Untrusted, 0));
        store.trust(&lib, &src).unwrap();
        let (st, f) = store.load_effective_approvals(&lib, &src).unwrap();
        assert_eq!((st, f.approvals.len()), (TrustState::Trusted, 1));
        assert!(store.load_effective_approvals(&lib, "bogus = 1").is_err());
    }

    #[test]
    fn corrupt_trust_file_error_is_trust_variant() {
        let (_d, _lib, tf) = setup();
        std::fs::create_dir_all(tf.parent().unwrap()).unwrap();
        std::fs::write(&tf, "[[library]]\nbogus = 1\n").unwrap();
        let err = TrustStore::open(&tf, None).unwrap_err();
        assert!(matches!(err, ScriptError::Trust { .. }));
    }

    #[test]
    fn untrust_by_missing_path() {
        let (_d, lib, tf) = setup();
        let canon = std::fs::canonicalize(&lib).unwrap();
        let mut store = TrustStore::open(&tf, None).unwrap();
        store.trust(&lib, &approvals_src(1)).unwrap();
        std::fs::remove_dir_all(&lib).unwrap();
        assert!(!lib.exists());

        assert!(store.untrust(&canon).is_err());
        assert!(!store.untrust_path(&canon.join("other")).unwrap());
        assert!(store.untrust_path(&canon).unwrap());
        assert!(!store.untrust_path(&canon).unwrap());

        let saved = std::fs::read_to_string(&tf).unwrap();
        assert!(!saved.contains(&canon.display().to_string()));
        let mut again = TrustStore::open(&tf, None).unwrap();
        assert!(!again.untrust_path(&canon).unwrap());
    }
}

mod prepared {
    use datagear::StatementKind::{DataWrite, Read, Unknown};
    use datapack::guard::classify_checked;
    use datapack::script::{ScriptError, fingerprint, load_script, prepare};

    use super::SqlDialect;

    const DELETE: &str = "-- dbc:script\n-- name = \"x\"\n-- [vars.ID]\n-- type = \"integer\"\nDELETE FROM t WHERE id = {{ID}}\n";

    fn kinds(stmts: &[datagear::Classified]) -> Vec<datagear::StatementKind> {
        stmts.iter().map(|s| s.kind).collect()
    }

    #[test]
    fn prepare_classifies_parameterised_sql() {
        for d in [
            SqlDialect::postgres(),
            SqlDialect::mysql(),
            SqlDialect::bigquery(),
        ] {
            let script = load_script(DELETE, &d).unwrap();
            let want_fp = fingerprint(&script, datagear::Dialect::id(&d));
            let p = prepare(script.clone(), &d).unwrap();
            assert_eq!(kinds(p.statements()), [DataWrite], "{d:?}");
            assert_eq!(p.sql(), script.parameterized.sql);
            assert_eq!(p.params(), ["ID"]);
            assert_eq!(p.fingerprint(), &want_fp);
            assert_eq!(p.dialect_id(), datagear::Dialect::id(&d));
            assert_eq!(p.script(), &script);
        }
    }

    #[test]
    fn raw_template_body_classifies_as_unknown() {
        // Pins the hazard `prepare` avoids: the raw `{{ID}}` template does not
        // parse, so it hides the write behind a single Unknown statement.
        let d = SqlDialect::postgres();
        let script = load_script(DELETE, &d).unwrap();
        assert_eq!(kinds(&classify_checked(&d, &script.file.body)), [Unknown]);
    }

    #[test]
    fn variables_need_a_single_statement() {
        let src = "-- dbc:script\n-- name = \"x\"\n-- [vars.A]\n-- type = \"text\"\nSELECT {{A}}; SELECT 1\n";
        let d = SqlDialect::postgres();
        let err = prepare(load_script(src, &d).unwrap(), &d).unwrap_err();
        assert!(
            matches!(err, ScriptError::MultiStatementVariables { statements: 2 }),
            "{err:?}"
        );
        assert_eq!(
            err.to_string(),
            "scripts with variables must contain a single statement (found 2)"
        );
    }

    #[test]
    fn multi_statement_without_variables_is_fine() {
        let d = SqlDialect::postgres();
        let p = prepare(load_script("SELECT 1; SELECT 2\n", &d).unwrap(), &d).unwrap();
        assert_eq!(kinds(p.statements()), [Read, Read]);
    }

    #[test]
    fn prepare_rejects_other_dialect() {
        let script = load_script("SELECT 1\n", &SqlDialect::postgres()).unwrap();
        let err = prepare(script, &SqlDialect::mysql()).unwrap_err();
        assert!(
            matches!(
                &err,
                ScriptError::DialectMismatch { expected, found }
                    if expected == "mysql" && found == "postgres"
            ),
            "{err:?}"
        );
    }
}
