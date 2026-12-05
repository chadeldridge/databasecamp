//! Whole-script authorization.

use datagear::{AccessMode, Classified, StatementKind};
use thiserror::Error;

/// One statement the mode does not permit.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Denial {
    /// Zero-based position of the statement in the script.
    pub index: usize,
    /// What the statement does.
    pub kind: StatementKind,
}

/// A script rejected as a whole because at least one statement is not permitted.
#[derive(Clone, PartialEq, Eq, Debug, Error)]
#[error("{mode} mode does not permit {} statement(s)", denials.len())]
pub struct Denied {
    /// The mode the script was checked against.
    pub mode: AccessMode,
    /// Every statement that is not permitted, in script order.
    pub denials: Vec<Denial>,
}

/// Checks every statement of a script against `mode`.
///
/// # Errors
///
/// Returns [`Denied`] listing all offending statements if any statement is
/// not permitted; nothing in the script may then run.
pub fn authorize(mode: AccessMode, stmts: &[Classified]) -> Result<(), Denied> {
    let denials: Vec<Denial> = stmts
        .iter()
        .filter(|s| !mode.permits(s.kind))
        .map(|s| Denial {
            index: s.index,
            kind: s.kind,
        })
        .collect();
    if denials.is_empty() {
        Ok(())
    } else {
        Err(Denied { mode, denials })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use datagear::sql::{classify_sql, sqlparser::dialect::PostgreSqlDialect};

    fn classify(sql: &str) -> Vec<Classified> {
        classify_sql(&PostgreSqlDialect {}, sql)
    }

    #[test]
    fn mixed_script_denied_entirely() {
        let err = authorize(AccessMode::View, &classify("SELECT 1; DELETE FROM t")).unwrap_err();
        assert_eq!(
            err,
            Denied {
                mode: AccessMode::View,
                denials: vec![Denial {
                    index: 1,
                    kind: StatementKind::DataWrite
                }],
            }
        );
        assert_eq!(err.to_string(), "VIEW mode does not permit 1 statement(s)");
    }

    #[test]
    fn all_denials_reported() {
        let err = authorize(
            AccessMode::View,
            &classify("UPDATE t SET a=1; DROP TABLE t"),
        )
        .unwrap_err();
        let idx: Vec<_> = err.denials.iter().map(|d| d.index).collect();
        assert_eq!(idx, [0, 1]);
    }

    #[test]
    fn empty_script_is_allowed() {
        assert!(authorize(AccessMode::View, &[]).is_ok());
    }

    #[test]
    fn unknown_requires_admin() {
        let stmts = [Classified {
            index: 0,
            kind: StatementKind::Unknown,
            sql: "???".into(),
        }];
        for m in [AccessMode::View, AccessMode::Edit, AccessMode::Manage] {
            assert!(authorize(m, &stmts).is_err());
        }
        assert!(authorize(AccessMode::Admin, &stmts).is_ok());
    }
}
