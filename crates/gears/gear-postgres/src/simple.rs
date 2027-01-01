use std::pin::pin;

use datagear::{Column, DriverError, ResultCollector, StatementResult, Value};
use futures_util::TryStreamExt;
use tokio_postgres::{Client, SimpleQueryMessage};

use crate::error;

/// Plain protocol events fed into [`Collector`], independent of `tokio_postgres`.
pub(crate) enum SimpleEvent {
    RowDescription(Vec<String>),
    Row(Vec<Option<String>>),
    CommandComplete(u64),
}

fn new_row_set(names: Vec<String>, max_rows: usize) -> ResultCollector {
    let columns = names
        .into_iter()
        .map(|name| Column {
            name,
            type_name: None,
        })
        .collect();
    ResultCollector::new(columns, max_rows)
}

/// Accumulates simple-query messages into per-statement [`StatementResult`]s,
/// keeping at most `max_rows` rows per result while counting any remaining rows.
pub(crate) struct Collector {
    max_rows: usize,
    pending: Option<ResultCollector>,
    results: Vec<StatementResult>,
}

impl Collector {
    pub(crate) fn new(max_rows: usize) -> Self {
        Self {
            max_rows,
            pending: None,
            results: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, event: SimpleEvent) {
        match event {
            SimpleEvent::RowDescription(names) => {
                if let Some(prev) = self.pending.take() {
                    self.results.push(prev.finish());
                }
                self.pending = Some(new_row_set(names, self.max_rows));
            }
            SimpleEvent::Row(cells) => {
                let pending = self
                    .pending
                    .get_or_insert_with(|| new_row_set(Vec::new(), self.max_rows));
                pending.push_row_with(|| {
                    cells
                        .into_iter()
                        .map(|c| c.map_or(Value::Null, Value::Text))
                        .collect()
                });
            }
            SimpleEvent::CommandComplete(n) => {
                let result = match self.pending.take() {
                    Some(pending) => pending.finish(),
                    None => StatementResult {
                        columns: Vec::new(),
                        rows: Vec::new(),
                        rows_affected: Some(n),
                        truncated: false,
                        total_rows: None,
                    },
                };
                self.results.push(result);
            }
        }
    }

    pub(crate) fn finish(mut self) -> Vec<StatementResult> {
        if let Some(pending) = self.pending.take() {
            self.results.push(pending.finish());
        }
        self.results
    }
}

/// Executes `sql` using the PostgreSQL simple query protocol and collects up
/// to `max_rows` rows per statement.
pub(crate) async fn run(
    client: &Client,
    sql: &str,
    max_rows: usize,
) -> Result<Vec<StatementResult>, DriverError> {
    let stream = client.simple_query_raw(sql).await.map_err(error::map)?;
    let mut stream = pin!(stream);
    let mut collector = Collector::new(max_rows);

    while let Some(msg) = stream.try_next().await.map_err(error::map)? {
        let event = match msg {
            SimpleQueryMessage::RowDescription(cols) => {
                SimpleEvent::RowDescription(cols.iter().map(|c| c.name().to_owned()).collect())
            }
            SimpleQueryMessage::Row(row) => {
                let mut cells = Vec::with_capacity(row.len());
                for i in 0..row.len() {
                    let val = row.try_get(i).map_err(error::map)?.map(str::to_owned);
                    cells.push(val);
                }
                SimpleEvent::Row(cells)
            }
            SimpleQueryMessage::CommandComplete(n) => SimpleEvent::CommandComplete(n),
            _ => continue,
        };
        collector.push(event);
    }

    Ok(collector.finish())
}

#[cfg(test)]
mod tests {
    use datagear::{Column, Value};

    use super::*;

    #[test]
    fn cap_keeps_first_rows_and_counts_all() {
        let mut c = Collector::new(2);
        c.push(SimpleEvent::RowDescription(vec![
            "id".to_owned(),
            "name".to_owned(),
        ]));
        for i in 1..=5 {
            c.push(SimpleEvent::Row(vec![
                Some(i.to_string()),
                if i == 3 { None } else { Some(format!("r{i}")) },
            ]));
        }
        c.push(SimpleEvent::CommandComplete(5));

        let results = c.finish();
        assert_eq!(results.len(), 1);
        let r = &results[0];
        assert_eq!(
            r.columns,
            vec![
                Column {
                    name: "id".to_owned(),
                    type_name: None,
                },
                Column {
                    name: "name".to_owned(),
                    type_name: None,
                },
            ]
        );
        assert_eq!(
            r.rows,
            vec![
                vec![Value::Text("1".to_owned()), Value::Text("r1".to_owned())],
                vec![Value::Text("2".to_owned()), Value::Text("r2".to_owned())],
            ]
        );
        assert!(r.truncated);
        assert_eq!(r.total_rows, Some(5));
        assert_eq!(r.rows_affected, None);
    }

    #[test]
    fn multi_statement_results() {
        let mut c = Collector::new(10);
        c.push(SimpleEvent::RowDescription(vec!["x".to_owned()]));
        c.push(SimpleEvent::Row(vec![Some("42".to_owned())]));
        c.push(SimpleEvent::CommandComplete(1));
        c.push(SimpleEvent::CommandComplete(3));

        let results = c.finish();
        assert_eq!(results.len(), 2);

        assert_eq!(
            results[0].columns,
            vec![Column {
                name: "x".to_owned(),
                type_name: None,
            }]
        );
        assert_eq!(results[0].rows, vec![vec![Value::Text("42".to_owned())]]);
        assert!(!results[0].truncated);
        assert_eq!(results[0].total_rows, Some(1));
        assert_eq!(results[0].rows_affected, None);

        assert!(results[1].columns.is_empty());
        assert!(results[1].rows.is_empty());
        assert!(!results[1].truncated);
        assert_eq!(results[1].total_rows, None);
        assert_eq!(results[1].rows_affected, Some(3));
    }
}
