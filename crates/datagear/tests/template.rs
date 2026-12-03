//! Turning `{{name}}` script variables into driver parameters.
#![cfg(feature = "sql")]

use datagear::sql::SqlDialect;
use datagear::sql::sqlparser::dialect::{
    BigQueryDialect, Dialect, MySqlDialect, PostgreSqlDialect,
};
use datagear::template::{Parameterized, PlaceholderStyle, TemplateError, parameterize};
use datagear::{Dialect as _, StatementKind};
use proptest::prelude::*;

const PG: &dyn Dialect = &PostgreSqlDialect {};
const MY: &dyn Dialect = &MySqlDialect {};
const BQ: &dyn Dialect = &BigQueryDialect {};

const STYLES: [(&dyn Dialect, PlaceholderStyle); 3] = [
    (PG, PlaceholderStyle::Numbered),
    (MY, PlaceholderStyle::Positional),
    (BQ, PlaceholderStyle::Named),
];

const ABC: &str = "SELECT * FROM p WHERE a = {{A}} OR b = {{A}} AND c = {{B}}";

fn want(sql: &str, params: &[&str]) -> Parameterized {
    Parameterized {
        sql: sql.to_owned(),
        params: params.iter().map(|&p| p.to_owned()).collect(),
    }
}

fn in_string(name: &str, line: usize) -> TemplateError {
    let name = name.into();
    TemplateError::InString { name, line }
}

fn pg(script: &str) -> Result<Parameterized, TemplateError> {
    parameterize(PG, PlaceholderStyle::Numbered, script)
}

#[test]
fn each_style_numbers_its_parameters() {
    for ((d, style), sql, params) in [
        (STYLES[0], "a = $1 OR b = $1 AND c = $2", &["A", "B"][..]),
        (STYLES[1], "a = ? OR b = ? AND c = ?", &["A", "A", "B"]),
        (STYLES[2], "a = @A OR b = @A AND c = @B", &["A", "B"]),
    ] {
        let got = parameterize(d, style, ABC);
        assert_eq!(
            got,
            Ok(want(&format!("SELECT * FROM p WHERE {sql}"), params))
        );
    }
}

#[test]
fn placeholder_in_string_is_error() {
    let err = pg("SELECT 1 WHERE name LIKE '%{{NAME}}'").unwrap_err();
    assert_eq!(err, in_string("NAME", 1));
    assert!(err.to_string().contains("'%' || {{NAME}}"), "{err}");
}

#[test]
fn placeholder_in_comment_is_ignored() {
    let script = "SELECT 1 -- {{X}}\n";
    assert_eq!(pg(script), Ok(want(script, &[])));
    let script = "SELECT /* {{X}} */ {{Y}}";
    assert_eq!(pg(script), Ok(want("SELECT /* {{X}} */ $1", &["Y"])));
}

#[test]
fn bad_name() {
    assert_eq!(pg("SELECT {{1x}}"), Err(TemplateError::BadName { line: 1 }));
    assert_eq!(
        parameterize(MY, PlaceholderStyle::Positional, "SELECT {{1x}}"),
        Err(TemplateError::BadName { line: 1 })
    );
}

#[test]
fn no_placeholders_is_identity() {
    for script in [
        "",
        "SELECT 1",
        "SELECT '{' || '}' FROM t WHERE x = '{x}'",
        "SELECT 'unterminated",
        "SELECT {a}, { {",
    ] {
        assert_eq!(pg(script).map(|p| p.sql), Ok(script.to_owned()), "{script}");
    }
}

#[test]
fn sql_dialect_ids() {
    assert_eq!(SqlDialect::postgres().id(), "postgres");
    assert_eq!(SqlDialect::mysql().id(), "mysql");
    assert_eq!(SqlDialect::bigquery().id(), "bigquery");
    assert_eq!(
        SqlDialect::postgres().classify("DELETE FROM t")[0].kind,
        StatementKind::DataWrite
    );
}

#[test]
fn sql_dialects_use_their_placeholder_style() {
    let script = "SELECT {{A}}, {{A}}";
    let got = |d: SqlDialect| d.parameterize(script).map(|p| (p.sql, p.params.len()));
    assert_eq!(got(SqlDialect::postgres()), Ok(("SELECT $1, $1".into(), 1)));
    assert_eq!(got(SqlDialect::mysql()), Ok(("SELECT ?, ?".into(), 2)));
    assert_eq!(got(SqlDialect::bigquery()), Ok(("SELECT @A, @A".into(), 1)));
}

#[test]
fn whitespace_inside_braces_is_bad_name() {
    assert_eq!(
        pg("SELECT {{ A }}"),
        Err(TemplateError::BadName { line: 1 })
    );
    assert_eq!(pg("SELECT {{A }}"), Err(TemplateError::BadName { line: 1 }));
    assert_eq!(pg("SELECT {{A} }"), Err(TemplateError::BadName { line: 1 }));
    assert_eq!(
        pg("SELECT {{{A}}}"),
        Err(TemplateError::BadName { line: 1 })
    );
    assert_eq!(
        pg("SELECT {{a$b}}"),
        Err(TemplateError::BadName { line: 1 })
    );
    assert_eq!(pg("SELECT {{é}}"), Err(TemplateError::BadName { line: 1 }));
}

#[test]
fn every_string_form_is_rejected() {
    for (d, script) in [
        (PG, "SELECT $${{X}}$$"),
        (PG, "SELECT $tag${{X}}$tag$"),
        (PG, "SELECT E'{{X}}'"),
        (PG, "SELECT N'{{X}}'"),
        (PG, "SELECT U&'{{X}}'"),
        (PG, "SELECT \"{{X}}\""),
        (MY, "SELECT \"{{X}}\""),
        (MY, "SELECT `{{X}}`"),
        (BQ, "SELECT r'{{X}}'"),
        (BQ, "SELECT b'{{X}}'"),
        (BQ, "SELECT '''{{X}}'''"),
        (BQ, "SELECT \"\"\"{{X}}\"\"\""),
        (BQ, "SELECT `{{X}}`"),
    ] {
        let style = PlaceholderStyle::Numbered;
        assert_eq!(
            parameterize(d, style, script),
            Err(in_string("X", 1)),
            "{script}"
        );
    }
    assert_eq!(
        pg("SELECT 1,\n'{{X} {{X}}'"),
        Err(TemplateError::BadName { line: 2 })
    );
}

#[test]
fn copy_data_is_rejected() {
    let script = "COPY t FROM STDIN;\n{{X}}\n\\.\n";
    assert_eq!(pg(script), Err(in_string("X", 2)));
}

#[test]
fn mysql_executable_comment_fails_closed() {
    // MySQL runs the body of `/*! ... */`, and the tokenizer reports
    // positions inside it that do not match the source.
    let script = "/*!50000 SELECT 1 */ SELECT {{A}}";
    let got = parameterize(MY, PlaceholderStyle::Positional, script);
    assert_eq!(got, Err(TemplateError::Tokenize { line: 1 }));
    // A plain block comment is still ignored.
    let got = parameterize(MY, PlaceholderStyle::Positional, "/* {{A}} */ SELECT {{A}}");
    assert_eq!(got, Ok(want("/* {{A}} */ SELECT ?", &["A"])));
}

#[test]
fn mysql_at_brace_is_rejected() {
    // MySQL reads `@{` as the start of a variable name.
    assert_eq!(
        parameterize(MY, PlaceholderStyle::Positional, "SELECT @{{A}}"),
        Err(TemplateError::BadName { line: 1 })
    );
}

#[test]
fn source_text_is_kept_byte_for_byte() {
    let script =
        "SELECT 'é',\r\n  \"Ü\" -- ☃ {{X}}\r\n FROM t WHERE a = {{A_1}}+{{b}};\n\tSELECT {{A_1}}";
    assert_eq!(
        pg(script),
        Ok(want(
            "SELECT 'é',\r\n  \"Ü\" -- ☃ {{X}}\r\n FROM t WHERE a = $1+$2;\n\tSELECT $1",
            &["A_1", "b"]
        ))
    );
}

#[test]
fn errors_report_the_line_without_sql() {
    let err = pg("SELECT 1;\n\nSELECT 'secret {{NAME}}'").unwrap_err();
    assert_eq!(err, in_string("NAME", 3));
    let msg = err.to_string();
    assert!(msg.contains("NAME") && msg.contains('3'), "{msg}");
    assert!(!msg.contains("secret"), "{msg}");
    let err = pg("SELECT 1;\nSELECT {{ secret }}").unwrap_err();
    assert_eq!(err, TemplateError::BadName { line: 2 });
    assert!(!err.to_string().contains("secret"));
    let err = pg("SELECT {{A}},\n'secret").unwrap_err();
    assert_eq!(err, TemplateError::Tokenize { line: 2 });
    assert!(!err.to_string().contains("secret"));
}

#[test]
fn placeholders_must_not_merge_with_neighbours() {
    let adjacent = |name: &str| {
        Err(TemplateError::Adjacent {
            name: name.into(),
            line: 1,
        })
    };
    for ((d, style), script, want) in [
        (STYLES[0], "SELECT {{A}}0", adjacent("A")),
        (STYLES[0], "SELECT x{{A}}", adjacent("A")),
        (STYLES[0], "SELECT {{A}}{{B}}", adjacent("A")),
        (STYLES[2], "SELECT {{A}}_x", adjacent("A")),
        (
            STYLES[0],
            "SELECT $a{{A}}",
            Err(TemplateError::NativePlaceholder { line: 1 }),
        ),
    ] {
        assert_eq!(
            parameterize(d, style, script).map(|p| p.sql),
            want,
            "{script}"
        );
    }
    // A dollar quote that a placeholder would reopen, exposing the DELETE.
    let exploit = "SELECT $a{{A}}, $b$ $a$ ; DELETE FROM t; -- $b$, 1";
    assert!(pg(exploit).is_err());
    // BigQuery lexes `x@A` as two tokens and MySQL `??` as two placeholders.
    let got = parameterize(BQ, PlaceholderStyle::Named, "SELECT x{{A}}");
    assert_eq!(got.map(|p| p.sql), Ok("SELECT x@A".into()));
    let got = parameterize(MY, PlaceholderStyle::Positional, "SELECT {{A}}{{B}}");
    assert_eq!(got.map(|p| p.sql), Ok("SELECT ??".into()));
}

#[test]
fn native_placeholders_are_rejected_beside_variables() {
    for ((d, style), script) in [
        (STYLES[0], "SELECT $1,\n{{A}}"),
        (STYLES[1], "SELECT ?,\n{{A}}"),
        (STYLES[2], "SELECT @A,\n{{A}}, @B"),
    ] {
        let got = parameterize(d, style, script);
        assert_eq!(
            got,
            Err(TemplateError::NativePlaceholder { line: 1 }),
            "{script}"
        );
    }
    let got = parameterize(BQ, PlaceholderStyle::Named, "SELECT @@v, {{A}}");
    assert_eq!(got.map(|p| p.sql), Ok("SELECT @@v, @A".into()));
}

proptest! {
    #[test]
    fn scripts_without_braces_pass_through(script in "[^{]*|.*", d in 0..3usize) {
        prop_assume!(!script.contains("{{"));
        let (dialect, style) = STYLES[d];
        let got = parameterize(dialect, style, &script);
        prop_assert_eq!(got, Ok(want(&script, &[])));
    }

    #[test]
    fn arbitrary_scripts_never_panic(script in ".*", d in 0..3usize) {
        let (dialect, style) = STYLES[d];
        let _ = parameterize(dialect, style, &script);
    }
}

mod values {
    use super::pg;
    use datagear::template::{ParamValue, ValueError, VarDecl, VariableType, bind, parse_value};
    use secrecy::SecretString;
    use std::collections::BTreeMap;

    fn decl(ty: VariableType) -> VarDecl {
        VarDecl {
            ty,
            nullable: false,
            secret: false,
            default: None,
        }
    }

    fn parse(ty: VariableType, input: &str) -> Result<ParamValue, ValueError> {
        parse_value("V", &decl(ty), Some(input))
    }

    fn invalid(ty: VariableType) -> ValueError {
        ValueError::Invalid {
            name: "V".into(),
            expected: ty,
        }
    }

    #[test]
    fn types_parse() {
        use VariableType::*;
        assert!(matches!(parse(Integer, "42"), Ok(ParamValue::Integer(42))));
        assert!(
            matches!(parse(Number, "4.5"), Ok(ParamValue::Number(n)) if n.to_bits() == 4.5_f64.to_bits())
        );
        assert!(matches!(parse(Date, "2024-02-29"), Ok(ParamValue::Date(d)) if d == "2024-02-29"));
        assert_eq!(parse(Date, "2023-02-29").unwrap_err(), invalid(Date));
        assert!(matches!(
            parse(Timestamp, "2026-12-03T10:00:00Z"),
            Ok(ParamValue::Timestamp(_))
        ));
        assert_eq!(parse(Uuid, "not-a-uuid").unwrap_err(), invalid(Uuid));
        assert!(matches!(
            parse(Boolean, "true"),
            Ok(ParamValue::Boolean(true))
        ));
        assert!(matches!(parse(Text, " a "), Ok(ParamValue::Text(t)) if t == " a "));
    }

    #[test]
    fn strict_validation() {
        use VariableType::*;
        for (ty, bad) in [
            (Integer, " 1"),
            (Integer, "1.0"),
            (Number, "NaN"),
            (Number, "inf"),
            (Number, "-infinity"),
            (Boolean, "True"),
            (Boolean, "1"),
            (Date, "2024-13-01"),
            (Date, "2024-00-10"),
            (Date, "2024-04-31"),
            (Date, "1900-02-29"),
            (Date, "2024-1-01"),
            (Date, "2024-01-01 "),
            (Timestamp, "2026-12-03T10:00:00"),
            (Timestamp, "2026-12-03T24:00:00Z"),
            (Timestamp, "2026-12-03T10:60:00Z"),
            (Timestamp, "2026-12-03T10:00:60Z"),
            (Timestamp, "2026-12-03T10:00:00.Z"),
            (Timestamp, "2026-12-03T10:00:00.1234567890Z"),
            (Timestamp, "2026-12-03T10:00:00+24:00"),
            (Timestamp, "2026-12-03T10:00:00+01:60"),
            (Timestamp, "2026-12-03T10:00:00+0100"),
            (Timestamp, "2026-02-30T10:00:00Z"),
            (Uuid, "123e4567-e89b-12d3-a456-42661417400"),
            (Uuid, "123e4567e89b12d3a45642661417400000"),
            (Uuid, "123e4567-e89b-12d3-a456-42661417400g"),
        ] {
            assert_eq!(parse(ty, bad).unwrap_err(), invalid(ty), "{ty:?} {bad:?}");
        }
        for (ty, ok) in [
            (Date, "2000-02-29"),
            (Timestamp, "2026-12-03T23:59:59.123456789+05:30"),
            (Timestamp, "2026-12-03T00:00:00-23:59"),
            (Uuid, "123E4567-e89b-12d3-A456-426614174000"),
        ] {
            assert!(parse(ty, ok).is_ok(), "{ty:?} {ok:?}");
        }
    }

    #[test]
    fn defaults_and_nulls() {
        let mut d = decl(VariableType::Integer);
        d.default = Some("7".into());
        assert!(matches!(
            parse_value("V", &d, None),
            Ok(ParamValue::Integer(7))
        ));
        assert!(matches!(
            parse_value("V", &d, Some("8")),
            Ok(ParamValue::Integer(8))
        ));
        d.default = None;
        d.nullable = true;
        assert!(matches!(parse_value("V", &d, None), Ok(ParamValue::Null)));
        d.nullable = false;
        assert_eq!(
            parse_value("V", &d, None).unwrap_err(),
            ValueError::Missing { name: "V".into() }
        );
    }

    #[test]
    fn secret_text_is_secret() {
        let mut d = decl(VariableType::Text);
        d.secret = true;
        let v = parse_value("V", &d, Some("hunter2")).unwrap();
        assert!(matches!(v, ParamValue::SecretText(_)));
        let shown = format!("{v:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert_eq!(shown, "SecretText(<redacted>)");
    }

    fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, SecretString> {
        pairs
            .iter()
            .map(|&(k, v)| (k.to_owned(), SecretString::from(v)))
            .collect()
    }

    #[test]
    fn value_never_changes_sql() {
        let script = "SELECT * FROM p WHERE name = {{NAME}}";
        let p = pg(script).unwrap();
        let decls = BTreeMap::from([("NAME".to_owned(), decl(VariableType::Text))]);
        let evil = "x'; DROP TABLE t; --";
        let vals = bind(&p, &decls, &inputs(&[("NAME", evil)])).unwrap();
        assert_eq!(p.sql, "SELECT * FROM p WHERE name = $1");
        assert!(!p.sql.contains("DROP"));
        assert_eq!(vals.len(), 1);
        assert!(matches!(&vals[0], ParamValue::Text(t) if t == evil));
    }

    #[test]
    fn bind_follows_params_and_reports_missing_declaration() {
        let p = super::parameterize(
            super::MY,
            super::PlaceholderStyle::Positional,
            "SELECT {{A}}, {{B}}, {{A}}",
        )
        .unwrap();
        let decls = BTreeMap::from([
            ("A".to_owned(), decl(VariableType::Integer)),
            ("B".to_owned(), decl(VariableType::Boolean)),
        ]);
        let vals = bind(&p, &decls, &inputs(&[("A", "1"), ("B", "false")])).unwrap();
        assert!(matches!(
            vals.as_slice(),
            [
                ParamValue::Integer(1),
                ParamValue::Boolean(false),
                ParamValue::Integer(1)
            ]
        ));
        let err = bind(&p, &BTreeMap::new(), &inputs(&[])).unwrap_err();
        assert_eq!(err, ValueError::Missing { name: "A".into() });
    }

    #[test]
    fn errors_and_debug_hide_values() {
        let err = parse(VariableType::Integer, "hunter2").unwrap_err();
        assert!(!err.to_string().contains("hunter2"));
        assert!(!format!("{err:?}").contains("hunter2"));
        let mut d = decl(VariableType::Text);
        d.secret = true;
        let p = pg("SELECT {{A}}").unwrap();
        let decls = BTreeMap::from([("A".to_owned(), d)]);
        let vals = bind(&p, &decls, &inputs(&[("A", "hunter2")])).unwrap();
        assert!(!format!("{vals:?}").contains("hunter2"));
    }

    #[test]
    fn secret_requires_text() {
        for ty in [VariableType::Integer, VariableType::Uuid] {
            let mut d = decl(ty);
            d.secret = true;
            let err = ValueError::SecretRequiresText { name: "V".into() };
            assert_eq!(d.validate("V").unwrap_err(), err);
            assert_eq!(parse_value("V", &d, Some("1")).unwrap_err(), err);
            assert_eq!(parse_value("V", &d, None).unwrap_err(), err);
        }
    }

    #[test]
    fn secret_with_default_is_invalid() {
        let mut d = decl(VariableType::Text);
        d.secret = true;
        d.default = Some("hunter2".into());
        let err = d.validate("V").unwrap_err();
        assert_eq!(err, ValueError::SecretDefault { name: "V".into() });
        assert!(!err.to_string().contains("hunter2"));
    }

    #[test]
    fn decl_debug_redacts_secret_default() {
        let mut d = decl(VariableType::Text);
        d.secret = true;
        d.default = Some("hunter2".into());
        assert!(!format!("{d:?}").contains("hunter2"));
        d.secret = false;
        assert!(format!("{d:?}").contains("hunter2"));
    }

    #[test]
    fn empty_input() {
        let mut d = decl(VariableType::Integer);
        d.default = Some("7".into());
        d.nullable = true;
        assert!(matches!(
            parse_value("V", &d, Some("")),
            Ok(ParamValue::Null)
        ));
        let date = decl(VariableType::Date);
        assert_eq!(
            parse_value("V", &date, Some("")).unwrap_err(),
            ValueError::NullNotAllowed { name: "V".into() }
        );
        let text = decl(VariableType::Text);
        assert!(
            matches!(parse_value("V", &text, Some("")), Ok(ParamValue::Text(t)) if t.is_empty())
        );
        let mut secret = decl(VariableType::Text);
        secret.secret = true;
        assert!(matches!(
            parse_value("V", &secret, Some("")),
            Ok(ParamValue::SecretText(_))
        ));
    }

    #[test]
    fn integer_and_number_edges() {
        assert_eq!(
            parse(VariableType::Number, "1e400").unwrap_err(),
            invalid(VariableType::Number)
        );
        assert!(matches!(
            parse(VariableType::Integer, "+5"),
            Ok(ParamValue::Integer(5))
        ));
        assert!(matches!(
            parse(VariableType::Integer, "-0"),
            Ok(ParamValue::Integer(0))
        ));
    }

    #[test]
    fn bind_uses_default_for_absent_input() {
        let p = pg("SELECT {{A}}").unwrap();
        let mut d = decl(VariableType::Integer);
        d.default = Some("3".into());
        let decls = BTreeMap::from([("A".to_owned(), d)]);
        let vals = bind(&p, &decls, &inputs(&[])).unwrap();
        assert!(matches!(vals.as_slice(), [ParamValue::Integer(3)]));
    }

    proptest::proptest! {
        #[test]
        fn parse_never_panics(input in ".*") {
            use VariableType::*;
            for ty in [Text, Integer, Number, Boolean, Date, Timestamp, Uuid] {
                let _ = parse_value("V", &decl(ty), Some(&input));
            }
        }
    }
}
