//! Typed values for script variables.
//!
//! A saved script declares each variable's type ([`VarDecl`]). At run time the
//! user's text input is checked against that type and becomes a [`ParamValue`],
//! which the driver binds as a parameter. Values are never spliced into SQL.
//!
//! Validation is strict and uses only the standard library:
//!
//! - `integer`: an `i64`, with no surrounding whitespace.
//! - `number`: an `f64`; `NaN` and the infinities are rejected.
//! - `boolean`: exactly `true` or `false`.
//! - `date`: `YYYY-MM-DD`, a real calendar date (leap years honoured).
//! - `timestamp`: RFC 3339, `YYYY-MM-DDTHH:MM:SS[.f](Z|+HH:MM|-HH:MM)` with
//!   1 to 9 fractional digits. Seconds 60 (a leap second) are rejected.
//! - `uuid`: `8-4-4-4-12` hexadecimal digits.
//!
//! Errors name the variable but never carry the input value.

use std::collections::BTreeMap;
use std::fmt;

use secrecy::{ExposeSecret, SecretString};
use thiserror::Error;

use super::Parameterized;

/// The type a script variable's value must have.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "lowercase")
)]
pub enum VariableType {
    /// Any text.
    Text,
    /// A signed 64-bit integer.
    Integer,
    /// A finite 64-bit float.
    Number,
    /// `true` or `false`.
    Boolean,
    /// A calendar date, `YYYY-MM-DD`.
    Date,
    /// An RFC 3339 timestamp.
    Timestamp,
    /// A UUID in `8-4-4-4-12` form.
    Uuid,
}

/// How a script declares one variable.
///
/// `Debug` prints `default` as `<redacted>` when `secret` is set.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(deny_unknown_fields)
)]
pub struct VarDecl {
    /// The variable's type.
    #[cfg_attr(feature = "serde", serde(rename = "type"))]
    pub ty: VariableType,
    /// Whether the variable may be left without a value, which binds SQL
    /// `NULL`. For every type except `text`, an empty input counts as no
    /// value; an empty `text` input is the empty string.
    #[cfg_attr(feature = "serde", serde(default))]
    pub nullable: bool,
    /// Whether the value is sensitive. Only valid with `text` (see
    /// [`VarDecl::validate`]); the value is kept in a [`SecretString`] and
    /// never printed.
    #[cfg_attr(feature = "serde", serde(default))]
    pub secret: bool,
    /// The text used when no input is given.
    #[cfg_attr(feature = "serde", serde(default))]
    pub default: Option<String>,
}

impl VarDecl {
    /// Checks the declaration itself, independent of any input.
    ///
    /// # Errors
    ///
    /// [`ValueError::SecretRequiresText`] if `secret` is set on a type other
    /// than `text`; [`ValueError::SecretDefault`] if a secret has a default.
    pub fn validate(&self, name: &str) -> Result<(), ValueError> {
        if self.secret && self.ty != VariableType::Text {
            return Err(ValueError::SecretRequiresText {
                name: name.to_owned(),
            });
        }
        if self.secret && self.default.is_some() {
            return Err(ValueError::SecretDefault {
                name: name.to_owned(),
            });
        }
        Ok(())
    }
}

impl fmt::Debug for VarDecl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let default = self.default.as_ref().map(|d| {
            if self.secret {
                "<redacted>"
            } else {
                d.as_str()
            }
        });
        f.debug_struct("VarDecl")
            .field("ty", &self.ty)
            .field("nullable", &self.nullable)
            .field("secret", &self.secret)
            .field("default", &default)
            .finish()
    }
}

/// A checked value ready to be bound as a driver parameter.
///
/// `Date`, `Timestamp` and `Uuid` hold the validated input text; the driver
/// converts them to its native type.
#[derive(Clone)]
pub enum ParamValue {
    /// SQL `NULL`.
    Null,
    /// Text.
    Text(String),
    /// Secret text; its contents are redacted from `Debug`.
    SecretText(SecretString),
    /// An integer.
    Integer(i64),
    /// A finite float.
    Number(f64),
    /// A boolean.
    Boolean(bool),
    /// A validated `YYYY-MM-DD` date.
    Date(String),
    /// A validated RFC 3339 timestamp.
    Timestamp(String),
    /// A validated UUID.
    Uuid(String),
}

impl fmt::Debug for ParamValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("Null"),
            Self::Text(v) => f.debug_tuple("Text").field(v).finish(),
            Self::SecretText(_) => f.write_str("SecretText(<redacted>)"),
            Self::Integer(v) => f.debug_tuple("Integer").field(v).finish(),
            Self::Number(v) => f.debug_tuple("Number").field(v).finish(),
            Self::Boolean(v) => f.debug_tuple("Boolean").field(v).finish(),
            Self::Date(v) => f.debug_tuple("Date").field(v).finish(),
            Self::Timestamp(v) => f.debug_tuple("Timestamp").field(v).finish(),
            Self::Uuid(v) => f.debug_tuple("Uuid").field(v).finish(),
        }
    }
}

/// Why a variable's value could not be produced. Never includes the input.
#[derive(Clone, PartialEq, Eq, Debug, Error)]
pub enum ValueError {
    /// No input, no default, and the variable is not nullable (or it was never
    /// declared).
    #[error("no value for variable {name}")]
    Missing {
        /// The variable's name.
        name: String,
    },
    /// The input does not match the declared type.
    #[error("the value for variable {name} is not a valid {expected:?}")]
    Invalid {
        /// The variable's name.
        name: String,
        /// The declared type.
        expected: VariableType,
    },
    /// An empty input was given for a non-`text` variable that is not
    /// nullable. (Empty means no value; an empty `text` is a valid string.)
    #[error("variable {name} cannot be null")]
    NullNotAllowed {
        /// The variable's name.
        name: String,
    },
    /// `secret` was set on a variable whose type is not `text`.
    #[error("variable {name} is secret, which is only allowed for text")]
    SecretRequiresText {
        /// The variable's name.
        name: String,
    },
    /// `secret` was set on a variable that also has a `default`.
    #[error("variable {name} is secret and can't have a default; supply the value at run time")]
    SecretDefault {
        /// The variable's name.
        name: String,
    },
}

/// Turns one input into a [`ParamValue`] according to `decl`.
///
/// With `input` of `None` the declared default is used; failing that, a
/// nullable variable becomes [`ParamValue::Null`]. Defaults apply only to
/// `None`, not to `Some("")`. For every type except `text`, `Some("")` means
/// no value: [`ParamValue::Null`] if nullable, else an error. An empty `text`
/// is the empty string. Integers use `str::parse`, so forms such as `+5` are
/// accepted.
///
/// # Errors
///
/// - [`ValueError::SecretRequiresText`] if the declaration is invalid.
/// - [`ValueError::NullNotAllowed`] for an empty non-`text` input when not
///   nullable.
/// - [`ValueError::Missing`] with no input, no default and not nullable.
/// - [`ValueError::Invalid`] if the text does not match the type.
pub fn parse_value(
    name: &str,
    decl: &VarDecl,
    input: Option<&str>,
) -> Result<ParamValue, ValueError> {
    decl.validate(name)?;
    let Some(text) = input.or(decl.default.as_deref()) else {
        return if decl.nullable {
            Ok(ParamValue::Null)
        } else {
            Err(ValueError::Missing {
                name: name.to_owned(),
            })
        };
    };
    if text.is_empty() && decl.ty != VariableType::Text {
        return if decl.nullable {
            Ok(ParamValue::Null)
        } else {
            Err(ValueError::NullNotAllowed {
                name: name.to_owned(),
            })
        };
    }
    let bad = || ValueError::Invalid {
        name: name.to_owned(),
        expected: decl.ty,
    };
    let own = || text.to_owned();
    Ok(match decl.ty {
        VariableType::Text if decl.secret => ParamValue::SecretText(SecretString::from(text)),
        VariableType::Text => ParamValue::Text(own()),
        VariableType::Integer => ParamValue::Integer(text.parse().map_err(|_| bad())?),
        VariableType::Number => match text.parse::<f64>() {
            Ok(n) if n.is_finite() => ParamValue::Number(n),
            _ => return Err(bad()),
        },
        VariableType::Boolean => match text {
            "true" => ParamValue::Boolean(true),
            "false" => ParamValue::Boolean(false),
            _ => return Err(bad()),
        },
        VariableType::Date if is_date(text) => ParamValue::Date(own()),
        VariableType::Timestamp if is_timestamp(text) => ParamValue::Timestamp(own()),
        VariableType::Uuid if is_uuid(text) => ParamValue::Uuid(own()),
        _ => return Err(bad()),
    })
}

/// Produces one value per placeholder in `p`, in `p.params` order.
///
/// Each input is exposed only while it is parsed.
///
/// # Errors
///
/// - [`ValueError::Missing`] if a parameter has no declaration, or has no input
///   and no default and is not nullable.
/// - [`ValueError::Invalid`] if an input does not match its declared type.
pub fn bind(
    p: &Parameterized,
    decls: &BTreeMap<String, VarDecl>,
    inputs: &BTreeMap<String, SecretString>,
) -> Result<Vec<ParamValue>, ValueError> {
    p.params
        .iter()
        .map(|name| {
            let decl = decls
                .get(name)
                .ok_or_else(|| ValueError::Missing { name: name.clone() })?;
            let input = inputs.get(name).map(ExposeSecret::expose_secret);
            parse_value(name, decl, input)
        })
        .collect()
}

/// Parses `s` as exactly `n` ASCII digits.
fn digits(s: &str, n: usize) -> Option<u32> {
    if s.len() == n && s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

fn is_leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn is_date(s: &str) -> bool {
    let sep = s.as_bytes();
    if s.len() != 10 || sep[4] != b'-' || sep[7] != b'-' {
        return false;
    }
    let (Some(year), Some(month), Some(day)) =
        (digits(&s[..4], 4), digits(&s[5..7], 2), digits(&s[8..], 2))
    else {
        return false;
    };
    let max = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => return false,
    };
    (1..=max).contains(&day)
}

fn is_timestamp(s: &str) -> bool {
    // The first 11 bytes must be ASCII for the slicing below to be safe.
    if !s.is_ascii() || s.len() < 20 {
        return false;
    }
    let (date, rest) = s.split_at(10);
    let Some(rest) = rest.strip_prefix('T').or_else(|| rest.strip_prefix('t')) else {
        return false;
    };
    let b = rest.as_bytes();
    let clock = (
        digits(&rest[..2], 2),
        digits(&rest[3..5], 2),
        digits(&rest[6..8], 2),
    );
    let (Some(h), Some(mi), Some(sec)) = clock else {
        return false;
    };
    if !is_date(date) || b[2] != b':' || b[5] != b':' || h > 23 || mi > 59 || sec > 59 {
        return false;
    }
    let mut tail = &rest[8..];
    if let Some(frac) = tail.strip_prefix('.') {
        let n = frac.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=9).contains(&n) {
            return false;
        }
        tail = &frac[n..];
    }
    match tail {
        "Z" | "z" => true,
        _ => {
            let Some(off) = tail.strip_prefix(['+', '-']) else {
                return false;
            };
            off.len() == 5
                && off.as_bytes()[2] == b':'
                && digits(&off[..2], 2).is_some_and(|h| h <= 23)
                && digits(&off[3..], 2).is_some_and(|m| m <= 59)
        }
    }
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}
