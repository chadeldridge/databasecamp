use std::fmt;

/// A single cell value returned from executing a statement.
#[derive(Clone, PartialEq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    Other {
        type_name: String,
        text: Option<String>,
    },
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("NULL"),
            Self::Bool(b) => b.fmt(f),
            Self::Int(n) => n.fmt(f),
            Self::Float(x) => x.fmt(f),
            Self::Text(s) => f.write_str(s),
            Self::Bytes(bs) => {
                f.write_str("\\x")?;
                for b in bs {
                    write!(f, "{b:02x}")?;
                }
                Ok(())
            }
            Self::Other { text: Some(t), .. } => f.write_str(t),
            Self::Other {
                type_name,
                text: None,
            } => write!(f, "<{type_name}>"),
        }
    }
}

/// Metadata for a result-set column.
#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Column {
    pub name: String,
    pub type_name: Option<String>,
}

/// Output of a single executed SQL statement.
#[derive(Clone, PartialEq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StatementResult {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
    pub rows_affected: Option<u64>,
    pub truncated: bool,
    pub total_rows: Option<u64>,
}

/// Accumulates rows for a single result set while capping stored rows at `max_rows`.
///
/// Every row pushed increments `total_rows`; rows beyond `max_rows` set `truncated`
/// without being retained.
#[derive(Clone, Debug)]
pub struct ResultCollector {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    max_rows: usize,
    total_rows: u64,
    truncated: bool,
}

impl ResultCollector {
    /// Creates a collector for a result set with `columns`, keeping at most `max_rows` rows.
    #[must_use]
    pub const fn new(columns: Vec<Column>, max_rows: usize) -> Self {
        Self {
            columns,
            rows: Vec::new(),
            max_rows,
            total_rows: 0,
            truncated: false,
        }
    }

    /// Records a row, retaining it only while fewer than `max_rows` have been stored.
    pub fn push_row(&mut self, row: Vec<Value>) {
        self.push_row_with(|| row);
    }

    /// Records a row built lazily via `f` only when fewer than `max_rows` have been stored.
    pub fn push_row_with(&mut self, f: impl FnOnce() -> Vec<Value>) {
        self.total_rows += 1;
        if self.rows.len() < self.max_rows {
            self.rows.push(f());
        } else {
            self.truncated = true;
        }
    }

    /// Records a row built fallibly via `f` only when fewer than `max_rows` have been stored.
    ///
    /// # Errors
    /// Returns the error produced by `f` when decoding a retained row.
    pub fn try_push_row_with<E>(
        &mut self,
        f: impl FnOnce() -> Result<Vec<Value>, E>,
    ) -> Result<(), E> {
        if self.rows.len() < self.max_rows {
            self.rows.push(f()?);
        } else {
            self.truncated = true;
        }
        self.total_rows += 1;
        Ok(())
    }

    /// Total number of rows observed so far, including truncated rows.
    #[must_use]
    pub const fn total_rows(&self) -> u64 {
        self.total_rows
    }

    /// Returns `true` if at least one row was dropped due to `max_rows`.
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Finalizes this collector into a [`StatementResult`].
    #[must_use]
    pub fn finish(self) -> StatementResult {
        StatementResult {
            columns: self.columns,
            rows: self.rows,
            rows_affected: None,
            truncated: self.truncated,
            total_rows: Some(self.total_rows),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id_col() -> Vec<Column> {
        vec![Column {
            name: "id".to_owned(),
            type_name: Some("INT".to_owned()),
        }]
    }

    #[test]
    fn collector_under_and_at_cap_is_not_truncated() {
        let mut c = ResultCollector::new(id_col(), 2);
        c.push_row(vec![Value::Int(1)]);
        c.push_row(vec![Value::Int(2)]);

        assert_eq!(c.total_rows(), 2);
        assert!(!c.is_truncated());

        let result = c.finish();
        assert_eq!(result.columns, id_col());
        assert_eq!(result.rows, vec![vec![Value::Int(1)], vec![Value::Int(2)]]);
        assert!(!result.truncated);
        assert_eq!(result.total_rows, Some(2));
        assert_eq!(result.rows_affected, None);
    }

    #[test]
    fn collector_over_cap_retains_first_rows_and_counts_all() {
        let mut c = ResultCollector::new(id_col(), 2);
        let mut built = 0;
        for i in 1..=5 {
            c.push_row_with(|| {
                built += 1;
                vec![Value::Int(i)]
            });
        }

        assert_eq!(built, 2);
        assert_eq!(c.total_rows(), 5);
        assert!(c.is_truncated());

        let result = c.finish();
        assert_eq!(result.rows, vec![vec![Value::Int(1)], vec![Value::Int(2)]]);
        assert!(result.truncated);
        assert_eq!(result.total_rows, Some(5));
        assert_eq!(result.rows_affected, None);
    }

    #[test]
    fn collector_zero_cap_truncates_first_row() {
        let mut c = ResultCollector::new(id_col(), 0);
        c.push_row(vec![Value::Int(1)]);

        let result = c.finish();
        assert!(result.rows.is_empty());
        assert!(result.truncated);
        assert_eq!(result.total_rows, Some(1));
    }

    #[test]
    fn collector_try_push_skips_decoding_past_cap_and_propagates_error() {
        let mut c = ResultCollector::new(id_col(), 1);
        c.try_push_row_with::<&str>(|| Ok(vec![Value::Int(10)]))
            .expect("first row");
        assert_eq!(
            c.try_push_row_with(|| Err("should not run")),
            Ok(()),
            "closure must not be called past cap"
        );
        assert_eq!(c.total_rows(), 2);
        assert!(c.is_truncated());

        let mut failing = ResultCollector::new(id_col(), 1);
        assert_eq!(failing.try_push_row_with(|| Err("boom")), Err("boom"));
        assert_eq!(failing.total_rows(), 0);
    }
}
