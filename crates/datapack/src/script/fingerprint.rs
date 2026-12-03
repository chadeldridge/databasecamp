//! Script fingerprints: the SHA-256 an approval binds to.

use std::fmt::{self, Write as _};

use datagear::template::VariableType;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::Script;

const PREFIX: &str = "sha256:";
const HEX_LEN: usize = 64;

/// A script fingerprint, `sha256:` followed by 64 lowercase hex digits.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Fingerprint(String);

/// A fingerprint string was not `sha256:` plus 64 lowercase hex digits.
#[derive(Debug, thiserror::Error)]
#[error(
    "invalid fingerprint: expected `sha256:` and 64 lowercase hex digits, got {len} characters"
)]
pub struct FingerprintError {
    len: usize,
}

impl Fingerprint {
    /// The fingerprint text, `sha256:<hex>`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for Fingerprint {
    type Error = FingerprintError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        let ok = s.strip_prefix(PREFIX).is_some_and(|h| {
            h.len() == HEX_LEN && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        });
        if ok {
            Ok(Self(s))
        } else {
            Err(FingerprintError {
                len: s.chars().count(),
            })
        }
    }
}

impl From<Fingerprint> for String {
    fn from(f: Fingerprint) -> String {
        f.0
    }
}

fn type_name(ty: VariableType) -> &'static str {
    match ty {
        VariableType::Text => "text",
        VariableType::Integer => "integer",
        VariableType::Number => "number",
        VariableType::Boolean => "boolean",
        VariableType::Date => "date",
        VariableType::Timestamp => "timestamp",
        VariableType::Uuid => "uuid",
    }
}

/// Computes the fingerprint of `script` for `dialect_id`.
///
/// The hashed text is, joined by `\n`: `dbc-script-v2`, `dialect=<id>` (Rust
/// debug-escaped), one `var <NAME> <type> nullable=<bool> secret=<bool>
/// default=<none or some("value")>` line per variable in name order,
/// `params=<NAME>,<NAME>,...` (the variable bound to each placeholder, in
/// order), `---`, then the parameterised SQL with CRLF
/// turned into LF and trailing spaces and tabs removed from each line. This
/// also applies inside multi-line string literals, so trailing whitespace
/// changes inside a literal keep the fingerprint (a known limitation). Nothing
/// else is normalised, so any other edit changes the fingerprint. The header's
/// name and description are not part of it.
#[must_use]
pub fn fingerprint(script: &Script, dialect_id: &str) -> Fingerprint {
    let mut text = format!("dbc-script-v2\ndialect={dialect_id:?}\n");
    for (name, v) in &script.file.vars {
        let _ = writeln!(
            text,
            "var {name} {} nullable={} secret={} default={}",
            type_name(v.ty),
            v.nullable,
            v.secret,
            v.default
                .as_ref()
                .map_or_else(|| "none".to_owned(), |d| format!("some({d:?})")),
        );
    }
    let _ = writeln!(text, "params={}", script.parameterized.params.join(","));
    text.push_str("---\n");
    text.push_str(&normalise(&script.parameterized.sql));
    Fingerprint(sha256_text(text.as_bytes()))
}

/// `sha256:` followed by the lowercase hex SHA-256 of `bytes`.
pub(super) fn sha256_text(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::from(PREFIX);
    for b in digest.as_slice() {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn normalise(sql: &str) -> String {
    sql.replace("\r\n", "\n")
        .split('\n')
        .map(|l| l.trim_end_matches([' ', '\t']))
        .collect::<Vec<_>>()
        .join("\n")
}
