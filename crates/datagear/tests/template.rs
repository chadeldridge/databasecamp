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
