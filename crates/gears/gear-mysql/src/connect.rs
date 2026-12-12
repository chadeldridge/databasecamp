use std::borrow::Cow;

use datagear::{ConnectConfig, Credentials, DriverError, Endpoint, TlsMode};
use mysql_async::{Conn, Opts, OptsBuilder, SslOpts};
use secrecy::ExposeSecret;

use crate::error;

pub(crate) fn build_opts(cfg: &ConnectConfig, creds: &Credentials) -> Result<Opts, DriverError> {
    let mut builder = OptsBuilder::default().prefer_socket(false);

    match &cfg.endpoint {
        Endpoint::Tcp { host, port } => {
            builder = builder.ip_or_hostname(host).tcp_port(*port);
        }
        Endpoint::Unix { path } => {
            if cfg.tls != TlsMode::Disabled {
                return Err(DriverError::Tls(
                    "TLS over a Unix socket is not supported for MySQL; \
                     set tls = \"disabled\" to rely on the SSH tunnel's encryption"
                        .to_owned(),
                ));
            }
            let socket_path = path.to_str().ok_or_else(|| {
                DriverError::Connect("Unix socket path is not valid UTF-8".to_owned())
            })?;
            builder = builder.socket(Some(socket_path));
        }
    }

    if let Some(user) = &cfg.user {
        builder = builder.user(Some(user));
    }
    if let Some(password) = &creds.password {
        builder = builder.pass(Some(password.expose_secret()));
    }
    if let Some(database) = &cfg.database {
        builder = builder.db_name(Some(database));
    }

    if cfg.tls != TlsMode::Disabled {
        let mut ssl = SslOpts::default();
        if let Some(server_name) = &cfg.tls_server_name {
            ssl = ssl.with_danger_tls_hostname_override(Some(Cow::Owned(server_name.clone())));
        }
        match cfg.tls {
            TlsMode::VerifyFull => {}
            TlsMode::VerifyCa => {
                ssl = ssl.with_danger_skip_domain_validation(true);
            }
            TlsMode::InsecureSkipVerify => {
                ssl = ssl.with_danger_accept_invalid_certs(true);
            }
            TlsMode::Disabled => unreachable!(),
        }
        builder = builder.ssl_opts(Some(ssl));
    }

    Ok(Opts::from(builder))
}

pub(crate) async fn open(
    cfg: &ConnectConfig,
    creds: &Credentials,
) -> Result<(Conn, Opts), DriverError> {
    let opts = build_opts(cfg, creds)?;
    let conn = Conn::new(opts.clone()).await.map_err(error::map_connect)?;
    Ok((conn, opts))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use datagear::{ConnectConfig, Credentials, DriverError, Endpoint, TlsMode};

    use super::build_opts;

    #[test]
    fn unix_with_tls_is_refused() {
        for tls in [
            TlsMode::VerifyFull,
            TlsMode::VerifyCa,
            TlsMode::InsecureSkipVerify,
        ] {
            let cfg = ConnectConfig {
                endpoint: Endpoint::Unix {
                    path: PathBuf::from("/tmp/mysql.sock"),
                },
                tls,
                tls_server_name: None,
                database: None,
                user: None,
            };
            let err = build_opts(&cfg, &Credentials::default()).unwrap_err();
            assert!(matches!(err, DriverError::Tls(_)));
        }

        let cfg = ConnectConfig {
            endpoint: Endpoint::Unix {
                path: PathBuf::from("/tmp/mysql.sock"),
            },
            tls: TlsMode::Disabled,
            tls_server_name: None,
            database: None,
            user: None,
        };
        let opts = build_opts(&cfg, &Credentials::default()).expect("disabled tls on unix");
        assert_eq!(opts.socket(), Some("/tmp/mysql.sock"));
        assert!(opts.ssl_opts().is_none());
        assert!(!opts.prefer_socket());
    }

    #[test]
    fn tcp_tls_modes_configure_ssl_opts() {
        let base = ConnectConfig {
            endpoint: Endpoint::Tcp {
                host: "db.example.com".to_owned(),
                port: 3307,
            },
            tls: TlsMode::VerifyFull,
            tls_server_name: Some("override.example.com".to_owned()),
            database: Some("app".to_owned()),
            user: Some("alice".to_owned()),
        };

        let opts = build_opts(&base, &Credentials::default()).expect("verify-full");
        assert_eq!(opts.ip_or_hostname(), "db.example.com");
        assert_eq!(opts.tcp_port(), 3307);
        assert_eq!(opts.db_name(), Some("app"));
        assert_eq!(opts.user(), Some("alice"));
        assert!(!opts.prefer_socket());
        let ssl = opts.ssl_opts().expect("ssl enabled");
        assert!(!ssl.skip_domain_validation());
        assert!(!ssl.accept_invalid_certs());
        assert_eq!(ssl.tls_hostname_override(), Some("override.example.com"));

        let verify_ca = ConnectConfig {
            tls: TlsMode::VerifyCa,
            ..base.clone()
        };
        let ssl = build_opts(&verify_ca, &Credentials::default())
            .expect("verify-ca")
            .ssl_opts()
            .cloned()
            .expect("ssl enabled");
        assert!(ssl.skip_domain_validation());
        assert!(!ssl.accept_invalid_certs());

        let insecure = ConnectConfig {
            tls: TlsMode::InsecureSkipVerify,
            ..base.clone()
        };
        let ssl = build_opts(&insecure, &Credentials::default())
            .expect("insecure")
            .ssl_opts()
            .cloned()
            .expect("ssl enabled");
        assert!(ssl.accept_invalid_certs());

        let disabled = ConnectConfig {
            tls: TlsMode::Disabled,
            ..base
        };
        let opts = build_opts(&disabled, &Credentials::default()).expect("disabled");
        assert!(opts.ssl_opts().is_none());
    }
}
