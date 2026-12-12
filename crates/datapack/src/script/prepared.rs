//! Prepared scripts: classification, fingerprint and executed SQL bound
//! together.
//!
//! A saved script must be classified and fingerprinted from the same
//! parameterised text that runs. Classifying the raw template body instead
//! (`{{name}}` does not parse) yields a single `Unknown` statement, which hides
//! known writes from the ceiling and DataScout checks. [`prepare`] is the only
//! way to build a [`PreparedScript`], so the three cannot drift apart.

use datagear::{Classified, Dialect};

use super::{Fingerprint, Script, ScriptError, fingerprint};
use crate::guard::classify_checked;

/// A loaded script, classified and fingerprinted for one dialect.
///
/// Phase 2 executes [`PreparedScript::sql`] with [`PreparedScript::params`]
/// bound, and nothing else.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PreparedScript {
    script: Script,
    stmts: Vec<Classified>,
    fingerprint: Fingerprint,
    dialect_id: String,
}

/// Classifies `script`'s parameterised SQL with [`classify_checked`] and
/// computes its [`fingerprint()`] for `dialect`.
///
/// `script` must have been loaded for the same dialect.
///
/// A script with variables must be a single statement, for every dialect:
/// PostgreSQL's extended protocol and MySQL's prepared statements bind
/// parameters to one statement only. Phase 2 may relax this for BigQuery.
///
/// # Errors
///
/// [`ScriptError::DialectMismatch`] when `script` was loaded for a different
/// dialect, or [`ScriptError::MultiStatementVariables`] when the script has at
/// least one variable and more than one statement.
pub fn prepare(script: Script, dialect: &dyn Dialect) -> Result<PreparedScript, ScriptError> {
    if script.dialect_id != dialect.id() {
        return Err(ScriptError::DialectMismatch {
            expected: dialect.id().to_owned(),
            found: script.dialect_id,
        });
    }
    let stmts = classify_checked(dialect, &script.parameterized.sql);
    if !script.parameterized.params.is_empty() && stmts.len() > 1 {
        return Err(ScriptError::MultiStatementVariables {
            statements: stmts.len(),
        });
    }
    let fingerprint = fingerprint(&script, dialect.id());
    Ok(PreparedScript {
        script,
        stmts,
        fingerprint,
        dialect_id: dialect.id().to_owned(),
    })
}

impl PreparedScript {
    /// The parameterised SQL: the exact text to execute.
    #[must_use]
    pub fn sql(&self) -> &str {
        &self.script.parameterized.sql
    }

    /// The variable bound to each placeholder of [`Self::sql`], in order.
    #[must_use]
    pub fn params(&self) -> &[String] {
        &self.script.parameterized.params
    }

    /// The statements of [`Self::sql`], classified.
    #[must_use]
    pub fn statements(&self) -> &[Classified] {
        &self.stmts
    }

    /// The fingerprint approvals are matched against.
    #[must_use]
    pub fn fingerprint(&self) -> &Fingerprint {
        &self.fingerprint
    }

    /// The loaded script.
    #[must_use]
    pub fn script(&self) -> &Script {
        &self.script
    }

    /// The dialect id the script was prepared for.
    #[must_use]
    pub fn dialect_id(&self) -> &str {
        &self.dialect_id
    }
}
