//! Fail-closed wrapper around [`Dialect::classify`].

use datagear::sql::sqlparser::dialect::GenericDialect;
use datagear::sql::sqlparser::tokenizer::{Token, Tokenizer};
use datagear::{Classified, Dialect, StatementKind};

/// Classifies `script` with `dialect`, enforcing the dialect contract.
///
/// A dialect that returns no statements for a script with real content (anything
/// beyond whitespace and comments) would otherwise let the guard allow it. In
/// that case a single [`StatementKind::Unknown`] statement holding the whole
/// script is returned instead. A script the tokenizer rejects counts as content.
///
/// Sessions must call this rather than [`Dialect::classify`] directly.
#[must_use]
pub fn classify_checked(dialect: &dyn Dialect, script: &str) -> Vec<Classified> {
    let stmts = dialect.classify(script);
    if stmts.is_empty() && has_content(script) {
        return vec![Classified {
            index: 0,
            kind: StatementKind::Unknown,
            sql: script.to_owned(),
        }];
    }
    stmts
}

/// True unless `script` consists solely of whitespace and comments.
fn has_content(script: &str) -> bool {
    match Tokenizer::new(&GenericDialect {}, script).tokenize() {
        Ok(tokens) => tokens
            .iter()
            .any(|t| !matches!(t, Token::Whitespace(_) | Token::EOF)),
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Silent;

    impl Dialect for Silent {
        fn id(&self) -> &'static str {
            "silent"
        }
        fn classify(&self, _script: &str) -> Vec<Classified> {
            Vec::new()
        }
    }

    #[test]
    fn classify_checked_flags_silent_dialects() {
        let got = classify_checked(&Silent, "DELETE FROM t");
        assert_eq!(
            got,
            vec![Classified {
                index: 0,
                kind: StatementKind::Unknown,
                sql: "DELETE FROM t".into()
            }]
        );
        assert!(classify_checked(&Silent, "  -- note\n/* x */ ").is_empty());
        assert!(classify_checked(&Silent, "").is_empty());
    }

    #[test]
    fn tokenizer_error_counts_as_content() {
        assert_eq!(classify_checked(&Silent, "'unterminated").len(), 1);
    }
}
