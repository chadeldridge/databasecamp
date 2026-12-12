//! Extended-protocol parameterized query execution for PostgreSQL.

use std::error::Error;
use std::fmt;
use std::pin::pin;

use bytes::BytesMut;
use datagear::template::ParamValue;
use datagear::{Column, DriverError, StatementResult};
use futures_util::TryStreamExt;
use secrecy::ExposeSecret;
use tokio_postgres::Client;
use tokio_postgres::types::{Format, IsNull, ToSql, Type, to_sql_checked};

use crate::decode::RawCell;
use crate::error;

/// Parameter bound as PostgreSQL text format (`None` binds `NULL`).
///
/// `Debug` is redacted so secret parameters never appear in logs.
struct TextParam(Option<String>);

impl fmt::Debug for TextParam {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(_) => f.write_str("TextParam(<redacted>)"),
            None => f.write_str("TextParam(Null)"),
        }
    }
}

impl ToSql for TextParam {
    fn to_sql(
        &self,
        _ty: &Type,
        out: &mut BytesMut,
    ) -> Result<IsNull, Box<dyn Error + Sync + Send>> {
        match &self.0 {
            None => Ok(IsNull::Yes),
            Some(s) => {
                out.extend_from_slice(s.as_bytes());
                Ok(IsNull::No)
            }
        }
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }

    fn encode_format(&self, _ty: &Type) -> Format {
        Format::Text
    }

    to_sql_checked!();
}

/// Extracts the PostgreSQL text representation of a [`ParamValue`].
pub(crate) fn text_of(v: &ParamValue) -> Option<String> {
    match v {
        ParamValue::Null => None,
        ParamValue::Text(s)
        | ParamValue::Date(s)
        | ParamValue::Timestamp(s)
        | ParamValue::Uuid(s) => Some(s.clone()),
        ParamValue::SecretText(s) => Some(s.expose_secret().to_owned()),
        ParamValue::Integer(n) => Some(n.to_string()),
        ParamValue::Number(x) => Some(x.to_string()),
        ParamValue::Boolean(b) => Some(if *b { "true" } else { "false" }.to_owned()),
    }
}

/// Prepares and executes `sql` with bound `params` over the extended protocol.
pub(crate) async fn run(
    client: &Client,
    sql: &str,
    params: &[ParamValue],
    max_rows: usize,
) -> Result<Vec<StatementResult>, DriverError> {
    let stmt = client.prepare(sql).await.map_err(error::map)?;
    let bound: Vec<TextParam> = params.iter().map(|p| TextParam(text_of(p))).collect();
    let stream = client.query_raw(&stmt, bound).await.map_err(error::map)?;
    let mut stream = pin!(stream);

    if stmt.columns().is_empty() {
        while stream.try_next().await.map_err(error::map)?.is_some() {}
        return Ok(vec![StatementResult {
            columns: Vec::new(),
            rows: Vec::new(),
            rows_affected: stream.rows_affected(),
            truncated: false,
            total_rows: None,
        }]);
    }

    let columns: Vec<Column> = stmt
        .columns()
        .iter()
        .map(|c| Column {
            name: c.name().to_owned(),
            type_name: Some(c.type_().name().to_owned()),
        })
        .collect();

    let mut rows = Vec::new();
    let mut total_rows: u64 = 0;
    let mut truncated = false;

    while let Some(row) = stream.try_next().await.map_err(error::map)? {
        total_rows += 1;
        if rows.len() < max_rows {
            let mut vals = Vec::with_capacity(row.len());
            for i in 0..row.len() {
                let cell = row.try_get::<_, RawCell>(i).map_err(error::map)?.0;
                vals.push(cell);
            }
            rows.push(vals);
        } else {
            truncated = true;
        }
    }

    Ok(vec![StatementResult {
        columns,
        rows,
        rows_affected: None,
        truncated,
        total_rows: Some(total_rows),
    }])
}

#[cfg(test)]
mod tests {
    use secrecy::SecretString;

    use super::*;

    #[test]
    fn text_of_secret_and_bool() {
        assert_eq!(text_of(&ParamValue::Null), None);
        assert_eq!(
            text_of(&ParamValue::SecretText(SecretString::from("s3cr3t"))),
            Some("s3cr3t".to_owned()),
        );
        assert_eq!(text_of(&ParamValue::Boolean(true)), Some("true".to_owned()));
        assert_eq!(
            text_of(&ParamValue::Boolean(false)),
            Some("false".to_owned()),
        );
        assert_eq!(text_of(&ParamValue::Integer(42)), Some("42".to_owned()));
        assert_eq!(text_of(&ParamValue::Number(1.5)), Some("1.5".to_owned()));
    }

    #[test]
    fn text_param_debug_redacts_secret() {
        let param = TextParam(text_of(&ParamValue::SecretText(SecretString::from(
            "hunter2",
        ))));
        let dbg = format!("{param:?}");
        assert!(!dbg.contains("hunter2"), "{dbg}");
    }
}
