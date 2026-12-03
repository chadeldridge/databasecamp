//! Reading profiles from text and disk.

use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use toml::{Table, Value};

use super::profile::{ConfigError, ProfilesFile};

/// Key names (compared case-insensitively) that must never appear in a profile.
const SECRET_KEYS: [&str; 5] = ["password", "passwd", "secret", "token", "private_key"];

/// Parses and validates profiles from TOML text.
///
/// Secret-looking fields are rejected before deserializing. No error produced
/// here includes a configuration value.
///
/// # Errors
/// [`ConfigError::Parse`] for invalid TOML, unknown fields or secret fields;
/// [`ConfigError::Invalid`] and [`ConfigError::Duplicate`] from validation.
pub fn parse_profiles(toml: &str) -> Result<ProfilesFile, ConfigError> {
    let table: Table = toml
        .parse()
        .map_err(|e: toml::de::Error| ConfigError::Parse {
            message: format!("invalid TOML at line {}", line_of(toml, e.span())),
        })?;
    reject_secrets(&table)?;
    let file: ProfilesFile = toml::from_str(toml).map_err(|e| ConfigError::Parse {
        message: describe_error(toml, &e),
    })?;
    file.validate()?;
    Ok(file)
}

/// Reads, parses and validates a profiles file.
///
/// # Errors
/// [`ConfigError::Io`] if the file cannot be read, otherwise as [`parse_profiles`].
pub fn load_profiles(path: &Path) -> Result<ProfilesFile, ConfigError> {
    parse_profiles(&std::fs::read_to_string(path)?)
}

/// The default location of `connections.toml` in the user's config directory.
#[must_use]
pub fn default_profiles_path() -> Option<PathBuf> {
    Some(
        ProjectDirs::from("", "", "dbc")?
            .config_dir()
            .join("connections.toml"),
    )
}

fn line_of(src: &str, span: Option<std::ops::Range<usize>>) -> usize {
    span.map_or(1, |s| {
        let end = (0..=s.start.min(src.len()))
            .rev()
            .find(|i| src.is_char_boundary(*i))
            .unwrap_or(0);
        src[..end].matches('\n').count() + 1
    })
}

fn reject_secrets(root: &Table) -> Result<(), ConfigError> {
    for (key, value) in root {
        if key == "connection" {
            match value {
                Value::Array(items) => {
                    for (i, item) in items.iter().enumerate() {
                        walk(item, item.as_table(), i)?;
                    }
                }
                other => walk(other, other.as_table(), 0)?,
            }
        } else {
            check_key(key, "<top level>")?;
            walk_label(value, "<top level>")?;
        }
    }
    Ok(())
}

fn walk(value: &Value, table: Option<&Table>, index: usize) -> Result<(), ConfigError> {
    let label = table
        .and_then(|t| t.get("name"))
        .and_then(Value::as_str)
        .map_or_else(|| format!("#{index}"), str::to_owned);
    if let Some(t) = table {
        for key in t.keys() {
            check_key(key, &label)?;
        }
    }
    walk_label(value, &label)
}

fn walk_label(value: &Value, label: &str) -> Result<(), ConfigError> {
    match value {
        Value::Table(t) => {
            for (key, v) in t {
                check_key(key, label)?;
                walk_label(v, label)?;
            }
        }
        Value::Array(items) => {
            for v in items {
                walk_label(v, label)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn check_key(key: &str, connection: &str) -> Result<(), ConfigError> {
    let lower = key.to_ascii_lowercase();
    if SECRET_KEYS.contains(&lower.as_str()) {
        return Err(ConfigError::Parse {
            message: format!(
                "field `{lower}` in connection `{connection}` is not allowed: store secrets in the OS keychain (credential.kind = \"keyring\")"
            ),
        });
    }
    Ok(())
}

/// Builds a message from the error's location only. Serde and toml error text
/// quotes offending values, so it is never forwarded.
fn describe_error(src: &str, err: &toml::de::Error) -> String {
    let (line, what) = locate_error(src, err);
    format!("{what} (line {line})")
}

/// The one-based line of `err` in `src` and a value-free description of it
/// (a field or key name at most). Shared with the script header parser.
pub(crate) fn locate_error(src: &str, err: &toml::de::Error) -> (usize, String) {
    let line = line_of(src, err.span());
    if let Some(field) = unknown_field(err.message()) {
        return (line, format!("unknown field `{field}`"));
    }
    match err.span().and_then(|s| key_before(src, s.start)) {
        Some(key) => (line, format!("invalid value for `{key}`")),
        None => (line, "invalid value".to_owned()),
    }
}

/// The field name from an "unknown field" message (a key, not a value).
fn unknown_field(message: &str) -> Option<&str> {
    let rest = message.strip_prefix("unknown field `")?;
    let name = &rest[..rest.find('`')?];
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        .then_some(name)
}

/// The bare key assigned on the same line, just before byte offset `at`.
fn key_before(src: &str, at: usize) -> Option<&str> {
    let at = (0..=at.min(src.len()))
        .rev()
        .find(|i| src.is_char_boundary(*i))?;
    let line_start = src[..at].rfind('\n').map_or(0, |n| n + 1);
    let head = &src[line_start..at];
    let head = head[..head.rfind('=')?].trim_end();
    let start = head
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .map_or(0, |n| n + 1);
    let key = &head[start..];
    (!key.is_empty()).then_some(key)
}
