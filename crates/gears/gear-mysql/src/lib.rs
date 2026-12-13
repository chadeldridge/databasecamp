//! DataGear MySQL driver for DataBaseCamp.
//!
//! [`MySqlDriver`] implements [`datagear::Driver`] on top of `mysql_async`
//! with `rustls` (backed by `aws-lc-rs`) and `CLIENT_MULTI_STATEMENTS` enabled.
//!
//! # TLS Notes
//!
//! - Trust roots come from `webpki-roots` (Mozilla's CA root bundle via
//!   `mysql_async`), because `mysql_async::SslOpts` does not accept a custom
//!   `rustls::ClientConfig` or `ServerCertVerifier`.
//! - TLS over a Unix domain socket or SSH tunnel is refused (`DriverError::Tls`)
//!   without silent downgrade, because `mysql_async` skips TLS negotiation on
//!   Unix sockets; use `TlsMode::Disabled` explicitly when relying on SSH
//!   tunnel encryption.
//!
//! # Execution, Guards, Cancellation, and Introspection
//!
//! - Ad-hoc SQL uses `query_iter`; parameterized scripts use `exec_iter`.
//! - Read-only guard toggles `SET SESSION TRANSACTION READ ONLY`.
//! - Cancellation issues `KILL QUERY` on a separate connection.
//! - Schema introspection queries `information_schema`.

mod connect;
mod error;
mod introspect;
mod params;
mod results;

use std::fmt;
use std::sync::Arc;

use datagear::{
    Canceller, ConnectConfig, Connection, Credentials, Dialect, Driver, DriverError, ExecRequest,
    GuardSupport, SchemaTree, StatementResult, sql::SqlDialect,
};
use mysql_async::{Conn, Opts, prelude::Queryable};

/// MySQL driver backed by `mysql_async`.
#[derive(Clone, Copy, Default, Debug)]
pub struct MySqlDriver;

#[async_trait::async_trait]
impl Driver for MySqlDriver {
    fn id(&self) -> &'static str {
        "mysql"
    }

    fn dialect(&self) -> Arc<dyn Dialect> {
        Arc::new(SqlDialect::mysql())
    }

    fn default_port(&self) -> u16 {
        3306
    }

    async fn connect(
        &self,
        cfg: &ConnectConfig,
        creds: &Credentials,
    ) -> Result<Box<dyn Connection>, DriverError> {
        let (conn, opts) = connect::open(cfg, creds).await?;
        Ok(Box::new(MySqlConnection { conn, opts }))
    }
}

struct MySqlConnection {
    conn: Conn,
    opts: Opts,
}

#[async_trait::async_trait]
impl Connection for MySqlConnection {
    async fn execute(&mut self, req: ExecRequest<'_>) -> Result<Vec<StatementResult>, DriverError> {
        if req.params.is_empty() {
            results::run_text(&mut self.conn, req.sql, req.opts.max_rows).await
        } else {
            results::run_exec(&mut self.conn, req.sql, req.params, req.opts.max_rows).await
        }
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::new(MySqlCanceller {
            opts: self.opts.clone(),
            id: self.conn.id(),
        })
    }

    async fn apply_guard(&mut self, read_only: bool) -> Result<GuardSupport, DriverError> {
        let sql = if read_only {
            "SET SESSION TRANSACTION READ ONLY"
        } else {
            "SET SESSION TRANSACTION READ WRITE"
        };
        self.conn.query_drop(sql).await.map_err(error::map)?;
        Ok(GuardSupport::Enforced)
    }

    async fn introspect(&mut self) -> Result<SchemaTree, DriverError> {
        introspect::run(&mut self.conn).await
    }

    async fn close(self: Box<Self>) -> Result<(), DriverError> {
        self.conn.disconnect().await.map_err(error::map)
    }
}

struct MySqlCanceller {
    opts: Opts,
    id: u32,
}

impl fmt::Debug for MySqlCanceller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MySqlCanceller")
            .field("id", &self.id)
            .field("opts", &"<redacted>")
            .finish()
    }
}

#[async_trait::async_trait]
impl Canceller for MySqlCanceller {
    async fn cancel(&self) -> Result<(), DriverError> {
        let mut conn = Conn::new(self.opts.clone())
            .await
            .map_err(error::map_connect)?;
        let res = conn.query_drop(format!("KILL QUERY {}", self.id)).await;
        let _ = conn.disconnect().await;
        res.map_err(error::map)
    }
}

#[cfg(test)]
mod tests {
    use datagear::{ConnectConfig, Credentials, Driver, Endpoint, TlsMode};
    use secrecy::SecretString;

    use super::*;

    #[test]
    fn driver_metadata() {
        let driver = MySqlDriver;
        assert_eq!(driver.id(), "mysql");
        assert_eq!(driver.dialect().id(), "mysql");
        assert_eq!(driver.default_port(), 3306);
    }

    #[test]
    fn canceller_debug_has_no_password() {
        let cfg = ConnectConfig {
            endpoint: Endpoint::Tcp {
                host: "db.example.com".to_owned(),
                port: 3306,
            },
            tls: TlsMode::Disabled,
            tls_server_name: None,
            database: Some("app".to_owned()),
            user: Some("alice".to_owned()),
        };
        let creds = Credentials {
            password: Some(SecretString::from("super-secret-pw")),
        };
        let opts = connect::build_opts(&cfg, &creds).expect("opts");
        assert_eq!(opts.pass(), Some("super-secret-pw"));

        let canceller = MySqlCanceller { opts, id: 42 };
        let debug = format!("{canceller:?}");
        assert!(!debug.contains("super-secret-pw"));
        assert!(debug.contains("42"));
    }
}
