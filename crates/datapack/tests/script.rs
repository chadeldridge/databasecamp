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
