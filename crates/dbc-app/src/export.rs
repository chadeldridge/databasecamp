//! RFC 4180 CSV export for query result sets.

use std::fmt::Write as _;

use datagear::{StatementResult, Value};

/// Serializes `result` to RFC 4180 CSV with `\n` line endings.
///
/// Fields containing `,`, `"`, `\r`, `\n`, or leading/trailing whitespace are
/// quoted with doubled double quotes. `NULL` and `Value::Other { text: None, .. }`
/// serialize as empty unquoted fields, empty strings as `""`, and binary values as
/// `\x` followed by lowercase hex.
#[must_use]
pub fn to_csv(result: &StatementResult) -> String {
    let mut out = String::new();
    if !result.columns.is_empty() {
        for (idx, col) in result.columns.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            write_field(&mut out, &col.name, false);
        }
        out.push('\n');
    }
    for row in &result.rows {
        for (idx, val) in row.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            write_value(&mut out, val);
        }
        out.push('\n');
    }
    out
}

/// Counts data rows in CSV output produced by [`to_csv`] (excluding the header row).
#[must_use]
pub(crate) fn count_csv_rows(csv: &str) -> usize {
    let mut in_quotes = false;
    let mut records: usize = 0;
    for byte in csv.bytes() {
        match byte {
            b'"' => in_quotes = !in_quotes,
            b'\n' if !in_quotes => records += 1,
            _ => {}
        }
    }
    records.saturating_sub(1)
}

fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Null | Value::Other { text: None, .. } => {}
        Value::Bool(b) => {
            let _ = write!(out, "{b}");
        }
        Value::Int(n) => {
            let _ = write!(out, "{n}");
        }
        Value::Float(x) => {
            let _ = write!(out, "{x}");
        }
        Value::Text(s) | Value::Other { text: Some(s), .. } => write_field(out, s, true),
        Value::Bytes(bytes) => {
            out.push_str("\\x");
            for byte in bytes {
                let _ = write!(out, "{byte:02x}");
            }
        }
    }
}

fn write_field(out: &mut String, field: &str, quote_empty: bool) {
    if (quote_empty && field.is_empty()) || needs_quoting(field) {
        out.push('"');
        for ch in field.chars() {
            if ch == '"' {
                out.push_str("\"\"");
            } else {
                out.push(ch);
            }
        }
        out.push('"');
    } else {
        out.push_str(field);
    }
}

fn needs_quoting(s: &str) -> bool {
    s.bytes().any(|b| matches!(b, b',' | b'"' | b'\r' | b'\n'))
        || s.starts_with(char::is_whitespace)
        || s.ends_with(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use datagear::{Column, StatementResult, Value};

    use super::{count_csv_rows, to_csv};

    fn result(cols: &[&str], rows: Vec<Vec<Value>>) -> StatementResult {
        StatementResult {
            columns: cols
                .iter()
                .map(|name| Column {
                    name: (*name).to_owned(),
                    type_name: None,
                })
                .collect(),
            rows,
            rows_affected: None,
            truncated: false,
            total_rows: None,
        }
    }

    #[test]
    fn quoting_rules() {
        let r = result(
            &["a", "b,c", "d"],
            vec![
                vec![
                    Value::Text("x".into()),
                    Value::Text("1,2".into()),
                    Value::Text("say \"hi\"".into()),
                ],
                vec![
                    Value::Null,
                    Value::Text(String::new()),
                    Value::Text(" pad".into()),
                ],
                vec![
                    Value::Int(5),
                    Value::Text("l1\nl2".into()),
                    Value::Bytes(vec![0xde, 0xad]),
                ],
            ],
        );
        let csv = to_csv(&r);
        assert_eq!(
            csv,
            "a,\"b,c\",d\nx,\"1,2\",\"say \"\"hi\"\"\"\n,\"\",\" pad\"\n5,\"l1\nl2\",\\xdead\n"
        );
        assert_eq!(count_csv_rows(&csv), 3);
    }

    #[test]
    fn other_values_use_text_or_type_name() {
        let r = result(
            &["v"],
            vec![
                vec![Value::Other {
                    type_name: "interval".into(),
                    text: Some("1 day".into()),
                }],
                vec![Value::Other {
                    type_name: "geom".into(),
                    text: None,
                }],
            ],
        );
        let csv = to_csv(&r);
        assert_eq!(csv, "v\n1 day\n\n");
        assert_eq!(count_csv_rows(&csv), 2);
    }

    #[test]
    fn quotes_trailing_whitespace_and_cr() {
        let r = result(
            &["a", "b", "c"],
            vec![vec![
                Value::Text("end ".into()),
                Value::Text("a\rb".into()),
                Value::Bool(true),
            ]],
        );
        let csv = to_csv(&r);
        assert_eq!(csv, "a,b,c\n\"end \",\"a\rb\",true\n");
        assert_eq!(count_csv_rows(&csv), 1);
    }

    #[test]
    fn empty_result_outputs_header_only_or_empty() {
        let empty = result(&[], vec![]);
        assert_eq!(to_csv(&empty), "");
        assert_eq!(count_csv_rows(""), 0);

        let header_only = result(&["id", "name"], vec![]);
        let csv = to_csv(&header_only);
        assert_eq!(csv, "id,name\n");
        assert_eq!(count_csv_rows(&csv), 0);
    }
}
