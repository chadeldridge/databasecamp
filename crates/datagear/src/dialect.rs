//! The dialect extension point implemented by each gear.

use crate::StatementKind;
use crate::template::{Parameterized, TemplateError};

/// A SQL dialect that can split a script into classified statements.
pub trait Dialect: Send + Sync {
    /// Stable identifier for the dialect, such as `"postgres"`.
    fn id(&self) -> &'static str;

    /// Splits `script` into statements and classifies each one.
    ///
    /// Anything the dialect cannot parse or recognise must be classified as
    /// [`StatementKind::Unknown`].
    fn classify(&self, script: &str) -> Vec<Classified>;

    /// Replaces each `{{name}}` variable in `script` with this dialect's
    /// bound-parameter placeholder, as described in [`crate::template`].
    ///
    /// Values are bound separately and never written into the SQL text. The
    /// returned text is what gets classified and executed.
    ///
    /// # Errors
    ///
    /// Returns a [`TemplateError`] if a variable is malformed, sits inside a
    /// string literal or quoted identifier, or cannot be located.
    fn parameterize(&self, script: &str) -> Result<Parameterized, TemplateError>;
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
