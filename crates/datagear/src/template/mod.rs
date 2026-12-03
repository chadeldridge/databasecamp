//! Script variables (`{{name}}`) and their conversion to bound parameters.
//!
//! A saved script may hold variables written `{{name}}`. Before it runs, each
//! variable is replaced by the driver's placeholder (see [`PlaceholderStyle`])
//! and its value is sent as a bound parameter. Values never become part of the
//! SQL text, so the statement that runs is exactly the one that was reviewed.
//!
//! # Syntax
//!
//! A variable is `{{`, a name matching `[A-Za-z_][A-Za-z0-9_]*`, then `}}`,
//! with nothing else between the braces: `{{ NAME }}` is rejected rather than
//! trimmed, so there is only one way to write a variable.
//!
//! - `{{` inside a comment is ignored.
//! - `{{` inside a string literal, quoted identifier or `COPY` data is an
//!   error ([`TemplateError::InString`]). A variable is a value, so it goes
//!   outside the quotes: `LIKE '%' || {{NAME}}`, not `LIKE '%{{NAME}}'`.
//! - Any other `{{` that does not start a well-formed variable is an error
//!   ([`TemplateError::BadName`]).
//! - With MySQL, a script that holds both `{{` and an executable comment
//!   (`/*! ... */`) is rejected with [`TemplateError::Tokenize`], since the
//!   tokenizer does not report reliable positions inside those comments.
//!
//! Everything apart from the variables is copied byte for byte.

#[cfg(feature = "sql")]
mod scan;

mod value;

#[cfg(feature = "sql")]
pub use scan::parameterize;
pub use value::{ParamValue, ValueError, VarDecl, VariableType, bind, parse_value};

use thiserror::Error;

/// How a driver writes bound-parameter placeholders.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PlaceholderStyle {
    /// `$1`, `$2`, ... (PostgreSQL). A variable used twice reuses its number.
    Numbered,
    /// `?` (MySQL). Each use is a separate parameter.
    Positional,
    /// `@name` (BigQuery). A variable used twice reuses its name.
    Named,
}

/// A script with its variables replaced by placeholders.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Parameterized {
    /// The script text with each `{{name}}` replaced by a placeholder.
    pub sql: String,
    /// The variable bound to each placeholder, in order.
    ///
    /// For [`PlaceholderStyle::Positional`] there is one entry per use, so a
    /// name can repeat. For [`PlaceholderStyle::Numbered`] and
    /// [`PlaceholderStyle::Named`] each variable appears once, in order of
    /// first use; `params[i]` is `$i+1` in the numbered style.
    pub params: Vec<String>,
}

/// Why a script's variables could not be turned into parameters.
///
/// Messages name the variable and line, never the surrounding SQL.
#[derive(Clone, PartialEq, Eq, Debug, Error)]
pub enum TemplateError {
    /// A variable sits inside a string literal, quoted identifier or `COPY`
    /// data, where it cannot be a parameter.
    #[error(
        "variable {{{{{name}}}}} on line {line} is inside quotes; values are sent \
         as parameters, so put the variable outside the quotes, for example \
         `'%' || {{{{{name}}}}}` instead of `'%{{{{{name}}}}}'`"
    )]
    InString {
        /// The variable's name.
        name: String,
        /// One-based line of the variable's `{{`.
        line: usize,
    },
    /// A `{{` that does not start a well-formed `{{name}}`.
    #[error(
        "malformed variable on line {line}: write `{{{{name}}}}` with no spaces, \
         where the name has only ASCII letters, digits and underscores and does \
         not start with a digit"
    )]
    BadName {
        /// One-based line of the `{{`.
        line: usize,
    },
    /// A variable touches the text beside it, so its placeholder would merge
    /// with that text (as `{{A}}0` would become `$10`).
    #[error(
        "variable {{{{{name}}}}} on line {line} touches the text beside it; add a \
         space or operator around it"
    )]
    Adjacent {
        /// The variable's name.
        name: String,
        /// One-based line of the variable's `{{`.
        line: usize,
    },
    /// The script mixes `{{name}}` variables with the driver's own
    /// placeholders, which would bind the wrong values.
    #[error(
        "line {line} has a native placeholder such as `$1`, `?` or `@name`; a \
         script with `{{{{name}}}}` variables cannot also use them"
    )]
    NativePlaceholder {
        /// One-based line of the native placeholder.
        line: usize,
    },
    /// The script could not be split into tokens, so its variables could
    /// not be located safely.
    #[error("could not read the script near line {line} to find its variables")]
    Tokenize {
        /// One-based line where reading failed.
        line: usize,
    },
}
