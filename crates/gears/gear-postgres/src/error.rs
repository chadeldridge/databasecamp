use std::error::Error as _;

use datagear::DriverError;

/// Maps a PostgreSQL SQLSTATE code and primary message into a [`DriverError`].
pub(crate) fn map_sqlstate(code: &str, message: String) -> DriverError {
    match code {
        "28P01" | "28000" => DriverError::Auth(message),
        "57014" => DriverError::Cancelled,
        _ => DriverError::Database {
            code: Some(code.to_owned()),
            message,
        },
    }
}

/// Converts a `tokio_postgres::Error` into a [`DriverError`] without exposing
/// secondary server details or credentials.
#[allow(clippy::needless_pass_by_value)]
pub(crate) fn map(err: tokio_postgres::Error) -> DriverError {
    if let Some(db) = err.as_db_error() {
        return map_sqlstate(db.code().code(), db.message().to_owned());
    }
    if err.is_closed() {
        return DriverError::Io("connection closed".to_owned());
    }
    let top = err.to_string();
    let cause = err.source().map(ToString::to_string);
    match top.as_str() {
        "error performing TLS handshake" => DriverError::Tls(cause.unwrap_or(top)),
        "authentication error" => DriverError::Auth(cause.unwrap_or(top)),
        "error connecting to server" => DriverError::Connect(cause.unwrap_or(top)),
        "invalid configuration" if cause.as_deref() == Some("password missing") => {
            DriverError::Auth("password missing".to_owned())
        }
        _ => {
            if err
                .source()
                .and_then(|s| s.downcast_ref::<std::io::Error>())
                .is_some()
            {
                DriverError::Io(cause.unwrap_or(top))
            } else {
                DriverError::Database {
                    code: None,
                    message: cause.map_or(top.clone(), |d| format!("{top}: {d}")),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_map_auth_and_cancel() {
        assert_eq!(
            map_sqlstate("28P01", "password authentication failed".to_owned()),
            DriverError::Auth("password authentication failed".to_owned()),
        );
        assert_eq!(
            map_sqlstate("28000", "invalid authorization specification".to_owned()),
            DriverError::Auth("invalid authorization specification".to_owned()),
        );
        assert_eq!(
            map_sqlstate(
                "57014",
                "canceling statement due to user request".to_owned()
            ),
            DriverError::Cancelled,
        );
        assert_eq!(
            map_sqlstate("42P01", "relation \"t\" does not exist".to_owned()),
            DriverError::Database {
                code: Some("42P01".to_owned()),
                message: "relation \"t\" does not exist".to_owned(),
            },
        );
    }
}
