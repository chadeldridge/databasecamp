use datagear::DriverError;
use mysql_async::{DriverError as MysqlDriverError, Error, IoError};

pub(crate) fn map_server(code: u16, state: &str, message: String) -> DriverError {
    match code {
        1045 => DriverError::Auth(message),
        1317 => DriverError::Cancelled,
        _ => DriverError::Database {
            code: Some(state.to_owned()),
            message,
        },
    }
}

pub(crate) fn map(err: Error) -> DriverError {
    match err {
        Error::Server(s) => map_server(s.code, &s.state, s.message),
        Error::Io(IoError::Tls(t)) => DriverError::Tls(t.to_string()),
        Error::Io(IoError::Io(io)) => DriverError::Io(io.to_string()),
        Error::Driver(d) => map_driver(&d, false),
        Error::Other(e) => DriverError::Io(e.to_string()),
        Error::Url(u) => DriverError::Connect(u.to_string()),
    }
}

pub(crate) fn map_connect(err: Error) -> DriverError {
    match err {
        Error::Server(s) => map_server(s.code, &s.state, s.message),
        Error::Io(IoError::Tls(t)) => DriverError::Tls(t.to_string()),
        Error::Io(IoError::Io(io)) => DriverError::Connect(io.to_string()),
        Error::Driver(d) => map_driver(&d, true),
        Error::Other(e) => DriverError::Connect(e.to_string()),
        Error::Url(u) => DriverError::Connect(u.to_string()),
    }
}

fn map_driver(err: &MysqlDriverError, connecting: bool) -> DriverError {
    if matches!(err, MysqlDriverError::NoClientSslFlagFromServer) {
        return DriverError::Tls(err.to_string());
    }
    if connecting {
        DriverError::Connect(err.to_string())
    } else {
        DriverError::Io(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use datagear::DriverError;

    use super::{map, map_connect, map_server};

    #[test]
    fn error_map_codes() {
        assert_eq!(
            map_server(1045, "28000", "Access denied".to_owned()),
            DriverError::Auth("Access denied".to_owned())
        );
        assert_eq!(
            map_server(1317, "70100", "Query execution was interrupted".to_owned()),
            DriverError::Cancelled
        );
        assert_eq!(
            map_server(1064, "42000", "syntax error".to_owned()),
            DriverError::Database {
                code: Some("42000".to_owned()),
                message: "syntax error".to_owned(),
            }
        );
    }

    #[test]
    fn driver_no_ssl_maps_to_tls() {
        let err = mysql_async::Error::Driver(mysql_async::DriverError::NoClientSslFlagFromServer);
        assert!(matches!(map(err), DriverError::Tls(_)));

        let err = mysql_async::Error::Driver(mysql_async::DriverError::NoClientSslFlagFromServer);
        assert!(matches!(map_connect(err), DriverError::Tls(_)));
    }
}
