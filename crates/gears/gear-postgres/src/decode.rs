//! Binary and text cell decoding for PostgreSQL extended-query results.

use std::error::Error;
use std::fmt::Write as _;

use datagear::Value;
use tokio_postgres::types::{Format, FromSql, Type};

/// `FromSql` wrapper that accepts any PostgreSQL column type and decodes it
/// into a [`Value`].
pub(crate) struct RawCell(pub(crate) Value);

impl<'a> FromSql<'a> for RawCell {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Self(cell_with_format(ty, Format::Binary, Some(raw))))
    }

    fn from_sql_null(_ty: &Type) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Self(Value::Null))
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }
}

/// Decodes a cell with an explicit wire [`Format`].
pub(crate) fn cell_with_format(ty: &Type, format: Format, raw: Option<&[u8]>) -> Value {
    let Some(bytes) = raw else {
        return Value::Null;
    };
    match format {
        Format::Text => match std::str::from_utf8(bytes) {
            Ok(text) => Value::Other {
                type_name: ty.name().to_owned(),
                text: Some(text.to_owned()),
            },
            Err(_) => Value::Bytes(bytes.to_vec()),
        },
        Format::Binary => cell(ty, Some(bytes)),
    }
}

/// Decodes a binary-format PostgreSQL cell into a [`Value`].
pub(crate) fn cell(ty: &Type, raw: Option<&[u8]>) -> Value {
    let Some(raw) = raw else {
        return Value::Null;
    };

    let decoded = match *ty {
        Type::BOOL => (raw.len() == 1).then(|| Value::Bool(raw[0] != 0)),
        Type::INT2 => raw
            .try_into()
            .ok()
            .map(|b| Value::Int(i64::from(i16::from_be_bytes(b)))),
        Type::INT4 => raw
            .try_into()
            .ok()
            .map(|b| Value::Int(i64::from(i32::from_be_bytes(b)))),
        Type::INT8 => raw
            .try_into()
            .ok()
            .map(|b| Value::Int(i64::from_be_bytes(b))),
        Type::OID => raw
            .try_into()
            .ok()
            .map(|b| Value::Int(i64::from(u32::from_be_bytes(b)))),
        Type::FLOAT4 => raw
            .try_into()
            .ok()
            .map(|b| Value::Float(f64::from(f32::from_be_bytes(b)))),
        Type::FLOAT8 => raw
            .try_into()
            .ok()
            .map(|b| Value::Float(f64::from_be_bytes(b))),
        Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::JSON => {
            Some(decode_utf8(raw))
        }
        Type::JSONB => (raw.first() == Some(&1)).then(|| decode_utf8(&raw[1..])),
        Type::BYTEA => Some(Value::Bytes(raw.to_vec())),
        Type::UUID => decode_uuid(raw),
        Type::DATE => decode_date(raw),
        Type::TIMESTAMP => decode_timestamp(raw, false),
        Type::TIMESTAMPTZ => decode_timestamp(raw, true),
        Type::NUMERIC => decode_numeric(raw),
        _ => None,
    };

    decoded.unwrap_or_else(|| unknown(ty))
}

fn unknown(ty: &Type) -> Value {
    Value::Other {
        type_name: ty.name().to_owned(),
        text: None,
    }
}

fn decode_utf8(bytes: &[u8]) -> Value {
    match std::str::from_utf8(bytes) {
        Ok(s) => Value::Text(s.to_owned()),
        Err(_) => Value::Bytes(bytes.to_vec()),
    }
}

fn decode_uuid(raw: &[u8]) -> Option<Value> {
    if raw.len() != 16 {
        return None;
    }
    let mut out = String::with_capacity(36);
    for (idx, b) in raw.iter().enumerate() {
        if matches!(idx, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{b:02x}");
    }
    Some(Value::Text(out))
}

fn decode_date(raw: &[u8]) -> Option<Value> {
    let days = i32::from_be_bytes(raw.try_into().ok()?);
    let text = match days {
        i32::MAX => "infinity".to_owned(),
        i32::MIN => "-infinity".to_owned(),
        _ => {
            let (y, m, d) = civil_from_pg_days(i64::from(days));
            format!("{y:04}-{m:02}-{d:02}")
        }
    };
    Some(Value::Text(text))
}

fn decode_timestamp(raw: &[u8], tz: bool) -> Option<Value> {
    const US_PER_DAY: i64 = 86_400 * 1_000_000;
    const US_PER_SEC: i64 = 1_000_000;

    let us = i64::from_be_bytes(raw.try_into().ok()?);
    let text = match us {
        i64::MAX => "infinity".to_owned(),
        i64::MIN => "-infinity".to_owned(),
        _ => {
            let days = us.div_euclid(US_PER_DAY);
            let rem_us = us.rem_euclid(US_PER_DAY);
            let secs = rem_us / US_PER_SEC;
            let micros = rem_us % US_PER_SEC;
            let hour = secs / 3600;
            let min = (secs % 3600) / 60;
            let sec = secs % 60;
            let (y, m, d) = civil_from_pg_days(days);
            let mut s = format!("{y:04}-{m:02}-{d:02} {hour:02}:{min:02}:{sec:02}");
            if micros != 0 {
                let _ = write!(s, ".{micros:06}");
            }
            if tz {
                s.push_str("+00");
            }
            s
        }
    };
    Some(Value::Text(text))
}

/// Converts days since PostgreSQL epoch `2000-01-01` into proleptic Gregorian `(year, month, day)`.
fn civil_from_pg_days(pg_days: i64) -> (i64, i64, i64) {
    // Days between 1970-01-01 and 2000-01-01, then Howard Hinnant's civil-from-days shift.
    let z = pg_days + 10_957 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m, d)
}

fn decode_numeric(raw: &[u8]) -> Option<Value> {
    if raw.len() < 8 {
        return None;
    }
    let ndigits = u16::from_be_bytes([raw[0], raw[1]]);
    let weight = i16::from_be_bytes([raw[2], raw[3]]);
    let sign = u16::from_be_bytes([raw[4], raw[5]]);
    let dscale = u16::from_be_bytes([raw[6], raw[7]]);

    if raw.len() != 8 + usize::from(ndigits) * 2 {
        return None;
    }

    match sign {
        0xC000 => return Some(Value::Text("NaN".to_owned())),
        0xD000 => return Some(Value::Text("Infinity".to_owned())),
        0xF000 => return Some(Value::Text("-Infinity".to_owned())),
        0x0000 | 0x4000 => {}
        _ => return None,
    }

    let mut digits = Vec::with_capacity(usize::from(ndigits));
    for chunk in raw[8..].chunks_exact(2) {
        let d = u16::from_be_bytes([chunk[0], chunk[1]]);
        if d >= 10_000 {
            return None;
        }
        digits.push(d);
    }

    let mut out = String::new();
    if sign == 0x4000 {
        out.push('-');
    }

    if digits.is_empty() || weight < 0 {
        out.push('0');
    } else {
        let int_groups = usize::try_from(weight).ok()? + 1;
        for i in 0..int_groups {
            let d = digits.get(i).copied().unwrap_or(0);
            if i == 0 {
                let _ = write!(out, "{d}");
            } else {
                let _ = write!(out, "{d:04}");
            }
        }
    }

    if dscale > 0 {
        out.push('.');
        let mut remaining = usize::from(dscale);
        let mut k: i32 = 1;
        while remaining > 0 {
            let idx = i32::from(weight) + k;
            let d = usize::try_from(idx)
                .ok()
                .and_then(|u| digits.get(u).copied())
                .unwrap_or(0);
            let group = format!("{d:04}");
            let take = remaining.min(4);
            out.push_str(&group[..take]);
            remaining -= take;
            k += 1;
        }
    }

    Some(Value::Text(out))
}

#[cfg(test)]
mod tests {
    use tokio_postgres::types::{Format, Kind, Type};

    use super::*;

    fn numeric_bytes(ndigits: u16, weight: i16, sign: u16, dscale: u16, digits: &[u16]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + digits.len() * 2);
        out.extend_from_slice(&ndigits.to_be_bytes());
        out.extend_from_slice(&weight.to_be_bytes());
        out.extend_from_slice(&sign.to_be_bytes());
        out.extend_from_slice(&dscale.to_be_bytes());
        for d in digits {
            out.extend_from_slice(&d.to_be_bytes());
        }
        out
    }

    #[test]
    fn date_epoch() {
        assert_eq!(
            cell(&Type::DATE, Some(&0i32.to_be_bytes())),
            Value::Text("2000-01-01".to_owned()),
        );
    }

    #[test]
    fn date_before_epoch() {
        assert_eq!(
            cell(&Type::DATE, Some(&(-1i32).to_be_bytes())),
            Value::Text("1999-12-31".to_owned()),
        );
    }

    #[test]
    fn timestamp_micros() {
        assert_eq!(
            cell(&Type::TIMESTAMP, Some(&1_000_001i64.to_be_bytes())),
            Value::Text("2000-01-01 00:00:01.000001".to_owned()),
        );
        assert_eq!(
            cell(&Type::TIMESTAMP, Some(&0i64.to_be_bytes())),
            Value::Text("2000-01-01 00:00:00".to_owned()),
        );
        assert_eq!(
            cell(&Type::TIMESTAMPTZ, Some(&0i64.to_be_bytes())),
            Value::Text("2000-01-01 00:00:00+00".to_owned()),
        );
        assert_eq!(
            cell(&Type::TIMESTAMPTZ, Some(&i64::MAX.to_be_bytes())),
            Value::Text("infinity".to_owned()),
        );
    }

    #[test]
    fn numeric_samples() {
        assert_eq!(
            cell(
                &Type::NUMERIC,
                Some(&numeric_bytes(3, 1, 0x0000, 3, &[1, 2345, 6780])),
            ),
            Value::Text("12345.678".to_owned()),
        );
        assert_eq!(
            cell(
                &Type::NUMERIC,
                Some(&numeric_bytes(1, -1, 0x4000, 1, &[5000])),
            ),
            Value::Text("-0.5".to_owned()),
        );
        assert_eq!(
            cell(&Type::NUMERIC, Some(&numeric_bytes(0, 0, 0x0000, 0, &[]))),
            Value::Text("0".to_owned()),
        );
        assert_eq!(
            cell(&Type::NUMERIC, Some(&numeric_bytes(0, 0, 0xC000, 0, &[]))),
            Value::Text("NaN".to_owned()),
        );
        assert_eq!(
            cell(&Type::NUMERIC, Some(&numeric_bytes(0, 0, 0xD000, 0, &[]))),
            Value::Text("Infinity".to_owned()),
        );
        assert_eq!(
            cell(&Type::NUMERIC, Some(&numeric_bytes(0, 0, 0xF000, 0, &[]))),
            Value::Text("-Infinity".to_owned()),
        );
        assert_eq!(
            cell(
                &Type::NUMERIC,
                Some(&numeric_bytes(1, -2, 0x0000, 5, &[5000])),
            ),
            Value::Text("0.00005".to_owned()),
        );
    }

    #[test]
    fn uuid_format() {
        let raw = [
            0x55, 0x0e, 0x84, 0x00, 0xe2, 0x9b, 0x41, 0xd4, 0xa7, 0x16, 0x44, 0x66, 0x55, 0x44,
            0x00, 0x00,
        ];
        assert_eq!(
            cell(&Type::UUID, Some(&raw)),
            Value::Text("550e8400-e29b-41d4-a716-446655440000".to_owned()),
        );
    }

    #[test]
    fn jsonb_strips_version() {
        let mut raw = vec![1u8];
        raw.extend_from_slice(br#"{"a":1}"#);
        assert_eq!(
            cell(&Type::JSONB, Some(&raw)),
            Value::Text(r#"{"a":1}"#.to_owned()),
        );
    }

    #[test]
    fn text_format_custom_type_preserves_text() {
        let ty = Type::new("mood".to_owned(), 16384, Kind::Simple, "public".to_owned());
        assert_eq!(
            cell_with_format(&ty, Format::Text, Some(b"happy")),
            Value::Other {
                type_name: "mood".to_owned(),
                text: Some("happy".to_owned()),
            },
        );
    }

    #[test]
    fn unknown_type_is_other() {
        let ty = Type::new(
            "custom_geo".to_owned(),
            16385,
            Kind::Simple,
            "public".to_owned(),
        );
        assert_eq!(
            cell(&ty, Some(&[1, 2, 3])),
            Value::Other {
                type_name: "custom_geo".to_owned(),
                text: None,
            },
        );
    }
}
