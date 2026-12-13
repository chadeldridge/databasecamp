//! Dialect-aware splitting of SQL scripts into trimmed statement byte spans.
#![cfg(feature = "sql")]

use datagear::sql::{StatementSpan, split_spans};
use proptest::prelude::*;

fn slices<'a>(dialect_id: Option<&str>, script: &'a str) -> Vec<&'a str> {
    split_spans(dialect_id, script)
        .into_iter()
        .map(|s| &script[s.start..s.end])
        .collect()
}

#[test]
fn split_spans_ignores_semicolons_in_strings_and_comments() {
    let script = "SELECT ';'; -- ;\nSELECT 2";
    let spans = split_spans(Some("postgres"), script);
    assert_eq!(
        spans,
        vec![
            StatementSpan { start: 0, end: 10 },
            StatementSpan { start: 17, end: 25 },
        ]
    );
    assert_eq!(
        spans
            .iter()
            .map(|s| &script[s.start..s.end])
            .collect::<Vec<_>>(),
        vec!["SELECT ';'", "SELECT 2"]
    );
}

#[test]
fn handles_postgres_dollar_quoted_strings() {
    let script = "SELECT $$SELECT 1; SELECT 2;$$;\nCREATE FUNCTION f() RETURNS int LANGUAGE sql AS $body$SELECT 1; SELECT 2;$body$;";
    assert_eq!(
        slices(Some("postgres"), script),
        vec![
            "SELECT $$SELECT 1; SELECT 2;$$",
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS $body$SELECT 1; SELECT 2;$body$",
        ]
    );
}

#[test]
fn handles_block_comments_and_trailing_semicolons() {
    let script = "/* leading ; */ SELECT /* inline ; */ 1 /* trailing ; */ ; ; /* between ; */ SELECT 2; -- end ;\n";
    assert_eq!(
        slices(None, script),
        vec!["SELECT /* inline ; */ 1", "SELECT 2"]
    );
    assert_eq!(slices(None, "SELECT 1;"), vec!["SELECT 1"]);
}

#[test]
fn handles_nested_parentheses() {
    let script = "CREATE TABLE t (a int, b text CHECK (b <> ';')); SELECT (1 + (2; 3)); SELECT 4";
    assert_eq!(
        slices(Some("postgres"), script),
        vec![
            "CREATE TABLE t (a int, b text CHECK (b <> ';'))",
            "SELECT (1 + (2; 3))",
            "SELECT 4",
        ]
    );
}

#[test]
fn skips_whitespace_and_comment_only_scripts() {
    for empty in [
        "",
        "   \t\r\n  ",
        "  -- only comment\n",
        "/* block ; comment */ -- line ; comment",
        "; ; -- ;\n /* ; */ ;",
    ] {
        assert_eq!(
            split_spans(Some("postgres"), empty),
            Vec::new(),
            "expected no spans for {empty:?}"
        );
    }
}

#[test]
fn preserves_exact_byte_offsets_across_multibyte_utf8_and_crlf() {
    let first = "SELECT 'é表👨‍👩‍👧'";
    let second = "SELECT '☃ café'";
    let script = format!("  {first}; -- コメント;\r\n  {second};\r\n");

    let spans = split_spans(Some("postgres"), &script);
    assert_eq!(spans.len(), 2);

    let first_start = 2;
    let first_end = first_start + first.len();
    assert_eq!(
        spans[0],
        StatementSpan {
            start: first_start,
            end: first_end,
        }
    );
    assert_eq!(&script[spans[0].start..spans[0].end], first);
    assert!(spans[0].end > first.chars().count() + 2);

    assert_eq!(&script[spans[1].start..spans[1].end], second);
    assert_eq!(spans[1].end - spans[1].start, second.len());
}

#[test]
fn respects_mysql_and_bigquery_dialect_quoting_and_comments() {
    let mysql_script = "SELECT `a;b` FROM `t;1`; # comment ;\nSELECT 'it\\';s'; SELECT 3";
    assert_eq!(
        slices(Some("mysql"), mysql_script),
        vec!["SELECT `a;b` FROM `t;1`", "SELECT 'it\\';s'", "SELECT 3"]
    );

    let bq_script = "SELECT '''a;b''' FROM `p.d.t;1`; SELECT r'x;y'";
    assert_eq!(
        slices(Some("bigquery"), bq_script),
        vec!["SELECT '''a;b''' FROM `p.d.t;1`", "SELECT r'x;y'"]
    );

    assert_eq!(
        slices(Some("unknown"), "SELECT 1; SELECT 2"),
        vec!["SELECT 1", "SELECT 2"]
    );
}

#[test]
fn falls_back_to_full_script_on_tokenization_error() {
    for bad in [
        "SELECT 'abc",
        "SELECT 1; /* unterminated",
        "/*!50000 SELECT 1; */ SELECT 2",
    ] {
        assert_eq!(
            split_spans(Some("mysql"), bad),
            vec![StatementSpan {
                start: 0,
                end: bad.len(),
            }],
            "expected full-script fallback for {bad:?}"
        );
    }
}

proptest! {
    #[test]
    fn arbitrary_scripts_yield_valid_ordered_char_boundaries(
        script in ".*",
        dialect_idx in 0..4usize,
    ) {
        let dialect = [None, Some("postgres"), Some("mysql"), Some("bigquery")][dialect_idx];
        let spans = split_spans(dialect, &script);
        let mut prev_end = 0usize;
        for (idx, span) in spans.iter().enumerate() {
            prop_assert!(span.start < span.end);
            prop_assert!(span.end <= script.len());
            prop_assert!(script.is_char_boundary(span.start));
            prop_assert!(script.is_char_boundary(span.end));
            if idx > 0 {
                prop_assert!(prev_end < span.start);
            }
            prev_end = span.end;
        }
    }
}
