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
