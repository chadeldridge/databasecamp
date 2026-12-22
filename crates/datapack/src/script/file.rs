//! Parsing and loading of saved script files.
//!
//! A script is a `.sql` file. An optional header, a block of `--` comment
//! lines at the very start, declares the script's name and variables:
//!
//! ```text
//! -- dbc:script
//! -- name = "Find person"
//! -- [vars.NAME]
//! -- type = "text"
//! SELECT first FROM people WHERE name = {{NAME}};
//! ```
//!
//! The first line must be `-- dbc:script`. Each following line that starts
//! with `--` belongs to the header, with a leading `-- ` (or a bare `--`)
//! removed; the remaining text is TOML. The header ends at the first line that
//! does not start with `--`, and the rest of the file is the body, kept
//! byte for byte. Header errors give a line number and at most a key name,
//! never a value.

use std::collections::{BTreeMap, BTreeSet};

use datagear::Dialect;
use datagear::template::{Parameterized, TemplateError, ValueError, VarDecl};
use serde::Deserialize;

use crate::config::locate_error;

const MARKER: &str = "-- dbc:script";

/// A parsed script file: header fields and the unchanged body.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScriptFile {
    /// Display name; empty when the file has no header.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Dialect id the script targets; empty means any.
    pub dialect: String,
    /// Declared variables by name.
    pub vars: BTreeMap<String, VarDecl>,
    /// The SQL after the header, with original line endings.
    pub body: String,
}

/// A script checked against a dialect, with its variables turned into
/// placeholders.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Script {
    /// The parsed file.
    pub file: ScriptFile,
    /// The body with placeholders and the variable bound to each.
    pub parameterized: Parameterized,
    /// The dialect id the script was loaded for.
    pub dialect_id: String,
}

/// Why a script could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum ScriptError {
    /// The header is malformed. `line` is a line of the file; `message` never
    /// contains a value from it.
    #[error("invalid script header: {message} (line {line})")]
    Header {
        /// One-based line in the file.
        line: usize,
        /// What is wrong, without values.
        message: String,
    },
    /// An approvals file is malformed. `line` is a line of the file; `message`
    /// never contains a value from it.
    #[error("invalid approvals file: {message} (line {line})")]
    Approvals {
        /// One-based line in the file.
        line: usize,
        /// What is wrong, without values.
        message: String,
    },
    /// A library trust file is malformed. `line` is a line of the file;
    /// `message` never contains a value from it.
    #[error("invalid trust file: {message} (line {line})")]
    Trust {
        /// One-based line in the file.
        line: usize,
        /// What is wrong, without values.
        message: String,
    },
    /// A variable declaration is invalid.
    #[error(transparent)]
    Variable(#[from] ValueError),
    /// The body's variables could not be turned into parameters.
    #[error(transparent)]
    Template(#[from] TemplateError),
    /// The body uses a variable the header does not declare.
    #[error("variable {name} is used but not declared in the header")]
    Undeclared {
        /// The variable's name.
        name: String,
    },
    /// The header declares a variable the body does not use.
    #[error("variable {name} is declared but never used")]
    Unused {
        /// The variable's name.
        name: String,
    },
    /// The script is for a different dialect.
    #[error("script is for dialect `{found}`, not `{expected}`")]
    DialectMismatch {
        /// The dialect it was loaded for.
        expected: String,
        /// The dialect the header names.
        found: String,
    },
    /// The script has variables and more than one statement. A bound call
    /// carries a single statement on PostgreSQL and MySQL, so such a script
    /// cannot run as one. Phase 2 may relax this for BigQuery.
    #[error("scripts with variables must contain a single statement (found {statements})")]
    MultiStatementVariables {
        /// How many statements the script has.
        statements: usize,
    },
    /// A script path is invalid for saving into a library.
    #[error("invalid script path: {reason}")]
    InvalidPath {
        /// Why the path was rejected.
        reason: &'static str,
    },
    /// The file could not be read.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    name: String,
    description: Option<String>,
    dialect: Option<String>,
    #[serde(default)]
    vars: BTreeMap<String, VarDecl>,
}

fn header_err(line: usize, message: impl Into<String>) -> ScriptError {
    ScriptError::Header {
        line,
        message: message.into(),
    }
}

fn valid_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Parses a script file's header and splits off its body.
///
/// Without a `-- dbc:script` first line the whole text is the body, with an
/// empty name and dialect and no variables.
///
/// # Errors
///
/// [`ScriptError::Header`] for invalid TOML, unknown or missing keys, or a bad
/// variable name; [`ScriptError::Variable`] for an invalid declaration.
pub fn parse_script(src: &str) -> Result<ScriptFile, ScriptError> {
    let mut lines = src.split_inclusive('\n');
    let first = lines.next().unwrap_or("");
    if first.trim_end() != MARKER {
        return Ok(ScriptFile {
            name: String::new(),
            description: None,
            dialect: String::new(),
            vars: BTreeMap::new(),
            body: src.to_owned(),
        });
    }
    let mut toml = String::new();
    let mut consumed = first.len();
    for line in lines {
        let Some(rest) = line.strip_prefix("--") else {
            break;
        };
        toml.push_str(
            rest.strip_prefix(' ')
                .unwrap_or(rest)
                .trim_end_matches(['\r', '\n']),
        );
        toml.push('\n');
        consumed += line.len();
    }
    // TOML line n is file line n + 1 (the marker is line 1).
    let header: Header = toml::from_str(&toml).map_err(|e| {
        let (line, what) = locate_error(&toml, &e);
        header_err(line + 1, what)
    })?;
    for (name, decl) in &header.vars {
        if !valid_var_name(name) {
            let at = toml
                .lines()
                .position(|l| l.contains(name.as_str()))
                .map_or(1, |i| i + 1);
            return Err(header_err(
                at + 1,
                "variable names must match [A-Za-z_][A-Za-z0-9_]*",
            ));
        }
        decl.validate(name)?;
    }
    Ok(ScriptFile {
        name: header.name,
        description: header.description,
        dialect: header.dialect.unwrap_or_default(),
        vars: header.vars,
        body: src[consumed..].to_owned(),
    })
}

/// Parses a script and checks it against `dialect`.
///
/// The header's dialect must be empty or equal to `dialect.id()`, every
/// `{{name}}` in the body must be declared, and every declaration must be used.
///
/// # Errors
///
/// Any [`parse_script`] error, [`ScriptError::DialectMismatch`],
/// [`ScriptError::Template`], [`ScriptError::Undeclared`] or
/// [`ScriptError::Unused`].
pub fn load_script(src: &str, dialect: &dyn Dialect) -> Result<Script, ScriptError> {
    let file = parse_script(src)?;
    if !file.dialect.is_empty() && file.dialect != dialect.id() {
        return Err(ScriptError::DialectMismatch {
            expected: dialect.id().to_owned(),
            found: file.dialect,
        });
    }
    let parameterized = dialect.parameterize(&file.body)?;
    let used: BTreeSet<&str> = parameterized.params.iter().map(String::as_str).collect();
    if let Some(name) = used.iter().find(|n| !file.vars.contains_key(**n)) {
        return Err(ScriptError::Undeclared {
            name: (*name).to_owned(),
        });
    }
    if let Some(name) = file.vars.keys().find(|n| !used.contains(n.as_str())) {
        return Err(ScriptError::Unused { name: name.clone() });
    }
    Ok(Script {
        file,
        parameterized,
        dialect_id: dialect.id().to_owned(),
    })
}
