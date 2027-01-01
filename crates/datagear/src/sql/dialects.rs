//! Ready-made [`crate::Dialect`] implementations backed by [`sqlparser`].

use sqlparser::dialect::{BigQueryDialect, Dialect, MySqlDialect, PostgreSqlDialect};

use super::classify_sql;
use crate::Classified;
use crate::template::{Parameterized, PlaceholderStyle, TemplateError, parameterize};

/// A [`crate::Dialect`] that classifies with [`classify_sql`] and
/// parameterises with [`crate::template::parameterize`].
#[derive(Debug)]
pub struct SqlDialect {
    id: &'static str,
    parser: Box<dyn Dialect + Send + Sync>,
    style: PlaceholderStyle,
}

impl SqlDialect {
    /// PostgreSQL: id `"postgres"`, placeholders `$1`, `$2`, ...
    #[must_use]
    pub fn postgres() -> Self {
        Self::new("postgres", PostgreSqlDialect {}, PlaceholderStyle::Numbered)
    }

    /// MySQL: id `"mysql"`, placeholders `?`.
    #[must_use]
    pub fn mysql() -> Self {
        Self::new("mysql", MySqlDialect {}, PlaceholderStyle::Positional)
    }

    /// BigQuery: id `"bigquery"`, placeholders `@name`.
    #[must_use]
    pub fn bigquery() -> Self {
        Self::new("bigquery", BigQueryDialect {}, PlaceholderStyle::Named)
    }

    /// Returns the built-in dialect matching `id`, or `None` if unknown.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "postgres" => Some(Self::postgres()),
            "mysql" => Some(Self::mysql()),
            "bigquery" => Some(Self::bigquery()),
            _ => None,
        }
    }

    fn new(id: &'static str, parser: impl Dialect + Send + Sync, style: PlaceholderStyle) -> Self {
        Self {
            id,
            parser: Box::new(parser),
            style,
        }
    }

    /// The placeholder style this dialect's driver expects.
    #[must_use]
    pub fn style(&self) -> PlaceholderStyle {
        self.style
    }
}

impl crate::Dialect for SqlDialect {
    fn id(&self) -> &'static str {
        self.id
    }

    fn classify(&self, script: &str) -> Vec<Classified> {
        classify_sql(&*self.parser, script)
    }

    fn parameterize(&self, script: &str) -> Result<Parameterized, TemplateError> {
        parameterize(&*self.parser, self.style, script)
    }
}

#[cfg(test)]
mod tests {
    use crate::Dialect as _;

    use super::SqlDialect;

    #[test]
    fn from_id_matches_built_in_dialects() {
        for id in ["postgres", "mysql", "bigquery"] {
            let dialect = SqlDialect::from_id(id).expect("known dialect");
            assert_eq!(dialect.id(), id);
        }
        assert!(SqlDialect::from_id("sqlite").is_none());
        assert!(SqlDialect::from_id("").is_none());
        assert!(SqlDialect::from_id("POSTGRES").is_none());
    }
}
