//! The dialect extension point implemented by each gear.

use crate::StatementKind;

/// A SQL dialect that can split a script into classified statements.
pub trait Dialect: Send + Sync {
    /// Stable identifier for the dialect, such as `"postgres"`.
    fn id(&self) -> &'static str;

    /// Splits `script` into statements and classifies each one.
    ///
    /// Anything the dialect cannot parse or recognise must be classified as
    /// [`StatementKind::Unknown`].
    fn classify(&self, script: &str) -> Vec<Classified>;
}

/// One statement of a script and what it does.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Classified {
    /// Zero-based position of the statement in the script.
    pub index: usize,
    /// What the statement does.
    pub kind: StatementKind,
    /// The statement text. Classifiers may normalise it; see
    /// `sql::classify_sql`.
    pub sql: String,
}
