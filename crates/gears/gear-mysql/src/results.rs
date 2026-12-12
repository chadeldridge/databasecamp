use datagear::{Column, DriverError, StatementResult, Value, template::ParamValue};
use mysql_async::{
    Conn, Params, QueryResult,
    consts::ColumnType,
    prelude::{Protocol, Queryable},
};

use crate::{error, params};

pub(crate) enum Event {
    Columns(Vec<Column>),
    Row(Vec<Value>),
    Ok(u64),
}

struct ActiveRows {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    total_rows: u64,
    truncated: bool,
}

pub(crate) struct Collector {
    max_rows: usize,
    sets: Vec<StatementResult>,
    active: Option<ActiveRows>,
}

impl Collector {
    pub(crate) fn new(max_rows: usize) -> Self {
        Self {
            max_rows,
            sets: Vec::new(),
            active: None,
        }
    }

    fn flush_active(&mut self) {
        if let Some(active) = self.active.take() {
            self.sets.push(StatementResult {
                columns: active.columns,
                rows: active.rows,
                rows_affected: None,
                truncated: active.truncated,
                total_rows: Some(active.total_rows),
            });
        }
    }

    pub(crate) fn push(&mut self, event: Event) {
        match event {
            Event::Columns(columns) => {
                self.flush_active();
                self.active = Some(ActiveRows {
                    columns,
                    rows: Vec::new(),
                    total_rows: 0,
                    truncated: false,
                });
            }
            Event::Row(row) => {
                if let Some(active) = &mut self.active {
                    active.total_rows += 1;
                    if active.rows.len() < self.max_rows {
                        active.rows.push(row);
                    } else {
                        active.truncated = true;
                    }
                }
            }
            Event::Ok(rows_affected) => {
                self.flush_active();
                self.sets.push(StatementResult {
                    columns: Vec::new(),
                    rows: Vec::new(),
                    rows_affected: Some(rows_affected),
                    truncated: false,
                    total_rows: None,
                });
            }
        }
    }

    pub(crate) fn finish(mut self) -> Vec<StatementResult> {
        self.flush_active();
        self.sets
    }
}

pub(crate) fn cell_from_text(val: mysql_async::Value) -> Value {
    cell_from_binary(val, ColumnType::MYSQL_TYPE_DATETIME)
}

pub(crate) fn cell_from_binary(val: mysql_async::Value, col_ty: ColumnType) -> Value {
    match val {
        mysql_async::Value::NULL => Value::Null,
        mysql_async::Value::Bytes(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Value::Text(text),
            Err(err) => Value::Bytes(err.into_bytes()),
        },
        mysql_async::Value::Int(n) => Value::Int(n),
        mysql_async::Value::UInt(u) => {
            i64::try_from(u).map_or_else(|_| Value::Text(u.to_string()), Value::Int)
        }
        mysql_async::Value::Float(x) => Value::Float(f64::from(x)),
        mysql_async::Value::Double(x) => Value::Float(x),
        mysql_async::Value::Date(year, month, day, hour, min, sec, usec) => {
            if matches!(
                col_ty,
                ColumnType::MYSQL_TYPE_DATE | ColumnType::MYSQL_TYPE_NEWDATE
            ) {
                Value::Text(format!("{year:04}-{month:02}-{day:02}"))
            } else if usec == 0 {
                Value::Text(format!(
                    "{year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02}"
                ))
            } else {
                Value::Text(format!(
                    "{year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02}.{usec:06}"
                ))
            }
        }
        mysql_async::Value::Time(neg, days, hours, mins, secs, usecs) => {
            let sign = if neg { "-" } else { "" };
            let day_part = if days == 0 {
                String::new()
            } else {
                format!("{days} ")
            };
            if usecs == 0 {
                Value::Text(format!("{sign}{day_part}{hours:02}:{mins:02}:{secs:02}"))
            } else {
                Value::Text(format!(
                    "{sign}{day_part}{hours:02}:{mins:02}:{secs:02}.{usecs:06}"
                ))
            }
        }
    }
}

pub(crate) fn sql_type_name(ty: ColumnType) -> &'static str {
    match ty {
        ColumnType::MYSQL_TYPE_DECIMAL | ColumnType::MYSQL_TYPE_NEWDECIMAL => "DECIMAL",
        ColumnType::MYSQL_TYPE_TINY => "TINYINT",
        ColumnType::MYSQL_TYPE_SHORT => "SMALLINT",
        ColumnType::MYSQL_TYPE_LONG => "INT",
        ColumnType::MYSQL_TYPE_FLOAT => "FLOAT",
        ColumnType::MYSQL_TYPE_DOUBLE => "DOUBLE",
        ColumnType::MYSQL_TYPE_NULL => "NULL",
        ColumnType::MYSQL_TYPE_TIMESTAMP | ColumnType::MYSQL_TYPE_TIMESTAMP2 => "TIMESTAMP",
        ColumnType::MYSQL_TYPE_LONGLONG => "BIGINT",
        ColumnType::MYSQL_TYPE_INT24 => "MEDIUMINT",
        ColumnType::MYSQL_TYPE_DATE | ColumnType::MYSQL_TYPE_NEWDATE => "DATE",
        ColumnType::MYSQL_TYPE_TIME | ColumnType::MYSQL_TYPE_TIME2 => "TIME",
        ColumnType::MYSQL_TYPE_DATETIME | ColumnType::MYSQL_TYPE_DATETIME2 => "DATETIME",
        ColumnType::MYSQL_TYPE_YEAR => "YEAR",
        ColumnType::MYSQL_TYPE_VARCHAR | ColumnType::MYSQL_TYPE_VAR_STRING => "VARCHAR",
        ColumnType::MYSQL_TYPE_BIT => "BIT",
        ColumnType::MYSQL_TYPE_JSON => "JSON",
        ColumnType::MYSQL_TYPE_ENUM => "ENUM",
        ColumnType::MYSQL_TYPE_SET => "SET",
        ColumnType::MYSQL_TYPE_TINY_BLOB => "TINYBLOB",
        ColumnType::MYSQL_TYPE_MEDIUM_BLOB => "MEDIUMBLOB",
        ColumnType::MYSQL_TYPE_LONG_BLOB => "LONGBLOB",
        ColumnType::MYSQL_TYPE_BLOB => "BLOB",
        ColumnType::MYSQL_TYPE_STRING => "CHAR",
        ColumnType::MYSQL_TYPE_GEOMETRY => "GEOMETRY",
        ColumnType::MYSQL_TYPE_VECTOR => "VECTOR",
        ColumnType::MYSQL_TYPE_TYPED_ARRAY => "ARRAY",
        ColumnType::MYSQL_TYPE_UNKNOWN => "UNKNOWN",
    }
}

pub(crate) async fn run_text(
    conn: &mut Conn,
    sql: &str,
    max_rows: usize,
) -> Result<Vec<StatementResult>, DriverError> {
    let result = conn.query_iter(sql).await.map_err(error::map)?;
    collect_query_result(result, max_rows).await
}

pub(crate) async fn run_exec(
    conn: &mut Conn,
    sql: &str,
    bound: &[ParamValue],
    max_rows: usize,
) -> Result<Vec<StatementResult>, DriverError> {
    let mysql_params: Vec<mysql_async::Value> = bound.iter().map(params::to_mysql).collect();
    let result = conn
        .exec_iter(sql, Params::Positional(mysql_params))
        .await
        .map_err(error::map)?;
    collect_query_result(result, max_rows).await
}

async fn collect_query_result<P>(
    mut result: QueryResult<'_, '_, P>,
    max_rows: usize,
) -> Result<Vec<StatementResult>, DriverError>
where
    P: Protocol,
{
    let mut collector = Collector::new(max_rows);

    while let Some(raw_cols) = result.columns() {
        if raw_cols.is_empty() {
            // Read affected_rows before next() advances to the subsequent statement's packet.
            collector.push(Event::Ok(result.affected_rows()));
            while result.next().await.map_err(error::map)?.is_some() {}
        } else {
            let col_types: Vec<ColumnType> = raw_cols
                .iter()
                .map(mysql_async::Column::column_type)
                .collect();
            let cols = raw_cols
                .iter()
                .map(|c| Column {
                    name: c.name_str().into_owned(),
                    type_name: Some(sql_type_name(c.column_type()).to_owned()),
                })
                .collect();
            collector.push(Event::Columns(cols));
            while let Some(row) = result.next().await.map_err(error::map)? {
                let cells = row
                    .unwrap_raw()
                    .into_iter()
                    .enumerate()
                    .map(|(idx, opt)| {
                        let ty = col_types
                            .get(idx)
                            .copied()
                            .unwrap_or(ColumnType::MYSQL_TYPE_VAR_STRING);
                        opt.map_or(Value::Null, |v| cell_from_binary(v, ty))
                    })
                    .collect();
                collector.push(Event::Row(cells));
            }
        }
    }

    // Surface any deferred ServerError from a 2nd+ statement in a multi-statement batch.
    result.drop_result().await.map_err(error::map)?;
    Ok(collector.finish())
}

#[cfg(test)]
mod tests {
    use datagear::{Column, Value};
    use mysql_async::consts::ColumnType;

    use super::{Collector, Event, cell_from_binary, cell_from_text, sql_type_name};

    #[test]
    fn cap_keeps_first_rows_and_counts_all() {
        let mut c = Collector::new(2);
        c.push(Event::Columns(vec![Column {
            name: "id".to_owned(),
            type_name: Some("INT".to_owned()),
        }]));
        for i in 1..=5_i64 {
            c.push(Event::Row(vec![Value::Text(i.to_string())]));
        }
        let out = c.finish();
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].rows,
            vec![
                vec![Value::Text("1".to_owned())],
                vec![Value::Text("2".to_owned())],
            ]
        );
        assert!(out[0].truncated);
        assert_eq!(out[0].total_rows, Some(5));
        assert_eq!(out[0].rows_affected, None);
    }

    #[test]
    fn ok_packet_rows_affected() {
        let mut c = Collector::new(100);
        c.push(Event::Ok(3));
        c.push(Event::Columns(vec![Column {
            name: "n".to_owned(),
            type_name: Some("BIGINT".to_owned()),
        }]));
        c.push(Event::Row(vec![Value::Text("42".to_owned())]));
        let out = c.finish();
        assert_eq!(out.len(), 2);
        assert!(out[0].columns.is_empty());
        assert_eq!(out[0].rows_affected, Some(3));
        assert_eq!(out[0].total_rows, None);
        assert_eq!(out[1].rows_affected, None);
        assert_eq!(out[1].total_rows, Some(1));
        assert!(!out[1].truncated);
    }

    #[test]
    fn zero_row_select_before_ok_is_preserved() {
        let mut c = Collector::new(10);
        c.push(Event::Columns(vec![Column {
            name: "id".to_owned(),
            type_name: Some("INT".to_owned()),
        }]));
        c.push(Event::Ok(1));
        let out = c.finish();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].columns.len(), 1);
        assert!(out[0].rows.is_empty());
        assert_eq!(out[0].total_rows, Some(0));
        assert_eq!(out[0].rows_affected, None);
        assert_eq!(out[1].rows_affected, Some(1));
        assert_eq!(out[1].total_rows, None);
    }

    #[test]
    fn cell_utf8_and_binary() {
        assert_eq!(cell_from_text(mysql_async::Value::NULL), Value::Null);
        assert_eq!(
            cell_from_text(mysql_async::Value::Bytes(b"hello".to_vec())),
            Value::Text("hello".to_owned())
        );
        assert_eq!(
            cell_from_text(mysql_async::Value::Bytes(vec![0xff, 0x00, 0xfe])),
            Value::Bytes(vec![0xff, 0x00, 0xfe])
        );
        assert_eq!(cell_from_text(mysql_async::Value::Int(-7)), Value::Int(-7));
    }

    #[test]
    fn sql_type_names() {
        assert_eq!(sql_type_name(ColumnType::MYSQL_TYPE_VAR_STRING), "VARCHAR");
        assert_eq!(sql_type_name(ColumnType::MYSQL_TYPE_LONG), "INT");
        assert_eq!(sql_type_name(ColumnType::MYSQL_TYPE_LONGLONG), "BIGINT");
        assert_eq!(sql_type_name(ColumnType::MYSQL_TYPE_DATETIME), "DATETIME");
    }

    #[test]
    fn uint_overflow_is_text() {
        assert_eq!(
            cell_from_binary(
                mysql_async::Value::UInt(42),
                ColumnType::MYSQL_TYPE_LONGLONG
            ),
            Value::Int(42)
        );
        assert_eq!(
            cell_from_binary(
                mysql_async::Value::UInt(u64::MAX),
                ColumnType::MYSQL_TYPE_LONGLONG
            ),
            Value::Text(u64::MAX.to_string())
        );
    }

    #[test]
    fn date_and_time_formatting() {
        assert_eq!(
            cell_from_binary(
                mysql_async::Value::Date(2026, 3, 14, 0, 0, 0, 0),
                ColumnType::MYSQL_TYPE_DATE
            ),
            Value::Text("2026-03-14".to_owned())
        );
        assert_eq!(
            cell_from_binary(
                mysql_async::Value::Date(2026, 3, 14, 0, 0, 0, 0),
                ColumnType::MYSQL_TYPE_DATETIME
            ),
            Value::Text("2026-03-14 00:00:00".to_owned())
        );
        assert_eq!(
            cell_from_binary(
                mysql_async::Value::Date(2026, 3, 14, 9, 8, 7, 50),
                ColumnType::MYSQL_TYPE_TIMESTAMP
            ),
            Value::Text("2026-03-14 09:08:07.000050".to_owned())
        );
        assert_eq!(
            cell_from_binary(
                mysql_async::Value::Time(false, 0, 2, 3, 4, 0),
                ColumnType::MYSQL_TYPE_TIME
            ),
            Value::Text("02:03:04".to_owned())
        );
        assert_eq!(
            cell_from_binary(
                mysql_async::Value::Time(true, 1, 2, 3, 4, 5),
                ColumnType::MYSQL_TYPE_TIME
            ),
            Value::Text("-1 02:03:04.000005".to_owned())
        );
    }
}
