use datagear::template::ParamValue;
use mysql_async::Value;
use secrecy::ExposeSecret;

pub(crate) fn to_mysql(v: &ParamValue) -> Value {
    match v {
        ParamValue::Null => Value::NULL,
        ParamValue::Text(s) | ParamValue::Date(s) | ParamValue::Uuid(s) => {
            Value::Bytes(s.as_bytes().to_vec())
        }
        ParamValue::SecretText(s) => Value::Bytes(s.expose_secret().as_bytes().to_vec()),
        ParamValue::Timestamp(s) => Value::Bytes(normalize_rfc3339_utc(s).into_bytes()),
        ParamValue::Integer(i) => Value::Int(*i),
        ParamValue::Number(f) => Value::Double(*f),
        ParamValue::Boolean(b) => Value::Int(i64::from(*b)),
    }
}

fn normalize_rfc3339_utc(s: &str) -> String {
    parse_and_normalize_rfc3339(s).unwrap_or_else(|| s.to_owned())
}

fn parse_and_normalize_rfc3339(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.len() < 20
        || !s.is_ascii()
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }

    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let hour: i64 = s[11..13].parse().ok()?;
    let min: i64 = s[14..16].parse().ok()?;
    let sec: i64 = s[17..19].parse().ok()?;

    if !(1..=12).contains(&month)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
        || !(0..=59).contains(&sec)
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    if civil_from_days(days)? != (year, month, day) {
        return None;
    }

    let rest = &s[19..];
    let (frac, tz) = if let Some(after_dot) = rest.strip_prefix('.') {
        let digits = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let frac = &after_dot[..digits.min(6)];
        (frac, &after_dot[digits..])
    } else {
        ("", rest)
    };

    let offset_secs = parse_tz_offset_secs(tz)?;
    let local_secs = days.checked_mul(86_400)? + hour * 3_600 + min * 60 + sec;
    let utc_secs = local_secs.checked_sub(offset_secs)?;
    let utc_days = utc_secs.div_euclid(86_400);
    let rem_secs = utc_secs.rem_euclid(86_400);

    let (uy, um, ud) = civil_from_days(utc_days)?;
    if !(0..=9999).contains(&uy) {
        return None;
    }
    let uh = rem_secs / 3_600;
    let umin = (rem_secs % 3_600) / 60;
    let us = rem_secs % 60;

    if frac.is_empty() {
        Some(format!("{uy:04}-{um:02}-{ud:02} {uh:02}:{umin:02}:{us:02}"))
    } else {
        Some(format!(
            "{uy:04}-{um:02}-{ud:02} {uh:02}:{umin:02}:{us:02}.{frac}"
        ))
    }
}

fn parse_tz_offset_secs(tz: &str) -> Option<i64> {
    if tz.eq_ignore_ascii_case("z") {
        return Some(0);
    }
    let bytes = tz.as_bytes();
    if bytes.len() != 6 || bytes[3] != b':' {
        return None;
    }
    let sign = match bytes[0] {
        b'+' => 1_i64,
        b'-' => -1_i64,
        _ => return None,
    };
    let hours: i64 = tz[1..3].parse().ok()?;
    let mins: i64 = tz[4..6].parse().ok()?;
    if !(0..=23).contains(&hours) || !(0..=59).contains(&mins) {
        return None;
    }
    Some(sign * (hours * 3_600 + mins * 60))
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> Option<(i64, u32, u32)> {
    let z = z.checked_add(719_468)?;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).ok()?;
    let m = u32::try_from(mp + if mp < 10 { 3 } else { -9 }).ok()?;
    let y = y + i64::from(m <= 2);
    Some((y, m, d))
}

#[cfg(test)]
mod tests {
    use datagear::template::ParamValue;
    use mysql_async::Value;
    use secrecy::SecretString;

    use super::to_mysql;

    #[test]
    fn params_map_types() {
        assert_eq!(to_mysql(&ParamValue::Null), Value::NULL);
        assert_eq!(
            to_mysql(&ParamValue::Text("abc".to_owned())),
            Value::Bytes(b"abc".to_vec())
        );
        assert_eq!(
            to_mysql(&ParamValue::SecretText(SecretString::from("pw"))),
            Value::Bytes(b"pw".to_vec())
        );
        assert_eq!(
            to_mysql(&ParamValue::Date("2026-03-14".to_owned())),
            Value::Bytes(b"2026-03-14".to_vec())
        );
        assert_eq!(
            to_mysql(&ParamValue::Uuid(
                "550e8400-e29b-41d4-a716-446655440000".to_owned()
            )),
            Value::Bytes(b"550e8400-e29b-41d4-a716-446655440000".to_vec())
        );
        assert_eq!(to_mysql(&ParamValue::Integer(-42)), Value::Int(-42));
        assert_eq!(to_mysql(&ParamValue::Number(3.5)), Value::Double(3.5));
        assert_eq!(to_mysql(&ParamValue::Boolean(true)), Value::Int(1));
        assert_eq!(to_mysql(&ParamValue::Boolean(false)), Value::Int(0));
        assert_eq!(
            to_mysql(&ParamValue::Timestamp(
                "2026-01-01T01:30:00+02:00".to_owned()
            )),
            Value::Bytes(b"2025-12-31 23:30:00".to_vec())
        );
        assert_eq!(
            to_mysql(&ParamValue::Timestamp(
                "2025-12-31T23:30:00.123456-02:00".to_owned()
            )),
            Value::Bytes(b"2026-01-01 01:30:00.123456".to_vec())
        );
    }

    #[test]
    fn timestamp_leap_year_and_fallback() {
        assert_eq!(
            to_mysql(&ParamValue::Timestamp(
                "2024-03-01T01:00:00+02:00".to_owned()
            )),
            Value::Bytes(b"2024-02-29 23:00:00".to_vec())
        );
        assert_eq!(
            to_mysql(&ParamValue::Timestamp(
                "2025-03-01T01:00:00+02:00".to_owned()
            )),
            Value::Bytes(b"2025-02-28 23:00:00".to_vec())
        );
        assert_eq!(
            to_mysql(&ParamValue::Timestamp(
                "2026-06-15t12:00:00.123456789z".to_owned()
            )),
            Value::Bytes(b"2026-06-15 12:00:00.123456".to_vec())
        );
        assert_eq!(
            to_mysql(&ParamValue::Timestamp("not-a-timestamp".to_owned())),
            Value::Bytes(b"not-a-timestamp".to_vec())
        );
    }
}
