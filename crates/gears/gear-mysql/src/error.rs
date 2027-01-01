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
    map_error(err, false)
}

pub(crate) fn map_connect(err: Error) -> DriverError {
    map_error(err, true)
}

fn map_error(err: Error, connecting: bool) -> DriverError {
    match err {
        Error::Server(s) => map_server(s.code, &s.state, s.message),
        Error::Io(IoError::Tls(t)) => DriverError::Tls(t.to_string()),
        Error::Io(IoError::Io(io)) => transport_error(io.to_string(), connecting),
        Error::Driver(d) => map_driver(&d, connecting),
        Error::Other(e) => transport_error(e.to_string(), connecting),
        Error::Url(u) => DriverError::Connect(u.to_string()),
    }
}

fn map_driver(err: &MysqlDriverError, connecting: bool) -> DriverError {
    if matches!(err, MysqlDriverError::NoClientSslFlagFromServer) {
        return DriverError::Tls(err.to_string());
    }
    transport_error(err.to_string(), connecting)
}

const fn transport_error(msg: String, connecting: bool) -> DriverError {
    if connecting {
        DriverError::Connect(msg)
    } else {
        DriverError::Io(msg)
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
