//! DataGear PostgreSQL support for DataBaseCamp.
//!
//! [`PostgresDriver`] implements [`datagear::Driver`] on top of
//! `tokio-postgres` and `rustls`.
//!
//! # Connection and TLS
//!
//! - Verifies certificates against the OS trust store via `datagear::tls`
//!   (`rustls-platform-verifier`), using `SslMode::Require` (never `Prefer`).
//! - Supports TLS over Unix domain sockets (passing `tls_server_name` for SNI).
//!
//! # Execution, Guards, Cancellation, and Introspection
//!
//! - Ad-hoc SQL uses the simple query protocol; parameterized scripts use the
//!   text-format extended query protocol.
//! - Read-only guard toggles `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY`.
//! - Cancellation opens a fresh connection with the `CancelToken`.
//! - Schema introspection queries `pg_catalog`.

mod connect;
mod decode;
mod error;
mod extended;
mod introspect;
mod simple;

use std::sync::Arc;

use datagear::sql::SqlDialect;
use datagear::{ConnectConfig, Connection, Credentials, Dialect, Driver, DriverError};

/// PostgreSQL driver implementing [`datagear::Driver`].
#[derive(Clone, Copy, Default, Debug)]
pub struct PostgresDriver;

#[async_trait::async_trait]
impl Driver for PostgresDriver {
    fn id(&self) -> &'static str {
        "postgres"
    }

    fn dialect(&self) -> Arc<dyn Dialect> {
        Arc::new(SqlDialect::postgres())
    }

    fn default_port(&self) -> u16 {
        5432
    }

    async fn connect(
        &self,
        cfg: &ConnectConfig,
        creds: &Credentials,
    ) -> Result<Box<dyn Connection>, DriverError> {
        let conn = connect::connect(cfg, creds).await?;
        Ok(Box::new(conn))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_metadata() {
        let d = PostgresDriver;
        assert_eq!(d.id(), "postgres");
        assert_eq!(d.default_port(), 5432);
        assert_eq!(d.dialect().id(), "postgres");
    }
}
