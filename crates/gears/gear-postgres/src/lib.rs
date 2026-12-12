//! DataGear PostgreSQL support for DataBaseCamp.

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
