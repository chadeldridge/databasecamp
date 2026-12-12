use std::sync::Arc;

use datagear::{
    Canceller, ConnectConfig, Connection, Credentials, DriverError, Endpoint, ExecRequest,
    GuardSupport, SchemaTree, StatementResult, TlsMode,
};
use rustls::ClientConfig;
use secrecy::ExposeSecret;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio_postgres::config::SslMode;
use tokio_postgres::tls::{MakeTlsConnect, TlsConnect};
use tokio_postgres::{CancelToken, Client, NoTls};
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::{error, extended, introspect, simple};

/// Live PostgreSQL session backed by `tokio-postgres`.
pub(crate) struct PgConnection {
    client: Client,
    task: JoinHandle<()>,
    canceller: Arc<PgCanceller>,
}

/// Out-of-band query canceller opening a fresh stream with the session's TLS
/// settings to deliver a PostgreSQL cancel request.
pub(crate) struct PgCanceller {
    token: CancelToken,
    endpoint: Endpoint,
    tls: TlsMode,
    tls_server_name: Option<String>,
}

/// Connects to PostgreSQL over TCP or a Unix socket with the requested TLS
/// configuration.
pub(crate) async fn connect(
    cfg: &ConnectConfig,
    creds: &Credentials,
) -> Result<PgConnection, DriverError> {
    let tls_cfg = resolve_tls(cfg.tls, &cfg.endpoint, cfg.tls_server_name.as_deref())?;
    let tls_ref = tls_cfg
        .as_ref()
        .map(|(name, rc)| (name.as_str(), rc.as_ref()));

    let mut pg_cfg = tokio_postgres::Config::new();
    if let Some(user) = &cfg.user {
        pg_cfg.user(user);
    }
    if let Some(db) = &cfg.database {
        pg_cfg.dbname(db);
    }
    if let Some(pw) = &creds.password {
        pg_cfg.password(pw.expose_secret().as_bytes());
    }
    pg_cfg.ssl_mode(if cfg.tls == TlsMode::Disabled {
        SslMode::Disable
    } else {
        // Never use SslMode::Prefer, which would silently downgrade to plaintext.
        SslMode::Require
    });

    let (client, task) = match &cfg.endpoint {
        Endpoint::Tcp { host, port } => {
            let stream = TcpStream::connect((host.as_str(), *port))
                .await
                .map_err(|e| DriverError::Connect(e.to_string()))?;
            connect_stream(&pg_cfg, stream, tls_ref).await?
        }
        #[cfg(unix)]
        Endpoint::Unix { path } => {
            let stream = tokio::net::UnixStream::connect(path)
                .await
                .map_err(|e| DriverError::Connect(e.to_string()))?;
            connect_stream(&pg_cfg, stream, tls_ref).await?
        }
        #[cfg(not(unix))]
        Endpoint::Unix { .. } => unreachable!(),
    };

    let canceller = Arc::new(PgCanceller {
        token: client.cancel_token(),
        endpoint: cfg.endpoint.clone(),
        tls: cfg.tls,
        tls_server_name: cfg.tls_server_name.clone(),
    });

    Ok(PgConnection {
        client,
        task,
        canceller,
    })
}

fn resolve_tls(
    tls: TlsMode,
    endpoint: &Endpoint,
    tls_server_name: Option<&str>,
) -> Result<Option<(String, Arc<ClientConfig>)>, DriverError> {
    #[cfg(not(unix))]
    if matches!(endpoint, Endpoint::Unix { .. }) {
        return Err(DriverError::Unsupported(
            "unix sockets are not supported on this platform".to_owned(),
        ));
    }
    if tls == TlsMode::Disabled {
        return Ok(None);
    }
    let tcp_host = match endpoint {
        Endpoint::Tcp { host, .. } => Some(host.as_str()),
        Endpoint::Unix { .. } => None,
    };
    let server_name = tls_server_name.or(tcp_host).ok_or_else(|| {
        DriverError::Tls("TLS over Unix socket requires tls_server_name".to_owned())
    })?;
    let rustls_cfg = datagear::tls::client_config(tls, server_name)?
        .ok_or_else(|| DriverError::Tls("missing rustls client config".to_owned()))?;
    Ok(Some((server_name.to_owned(), rustls_cfg)))
}

async fn connect_stream<S>(
    pg_cfg: &tokio_postgres::Config,
    stream: S,
    tls: Option<(&str, &ClientConfig)>,
) -> Result<(Client, JoinHandle<()>), DriverError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    match tls {
        None => spawn_connect(pg_cfg, stream, NoTls).await,
        Some((server_name, rustls_cfg)) => {
            let mut make = MakeRustlsConnect::new(rustls_cfg.clone());
            let Ok(tls_connect) = MakeTlsConnect::<S>::make_tls_connect(&mut make, server_name);
            spawn_connect(pg_cfg, stream, tls_connect).await
        }
    }
}

async fn spawn_connect<S, T>(
    pg_cfg: &tokio_postgres::Config,
    stream: S,
    tls: T,
) -> Result<(Client, JoinHandle<()>), DriverError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    T: TlsConnect<S>,
    T::Stream: Send + 'static,
{
    let (client, conn) = pg_cfg.connect_raw(stream, tls).await.map_err(error::map)?;
    let task = tokio::spawn(async move {
        let _ = conn.await;
    });
    Ok((client, task))
}

async fn cancel_stream<S>(
    token: &CancelToken,
    stream: S,
    tls: Option<(&str, &ClientConfig)>,
) -> Result<(), DriverError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    match tls {
        None => token
            .cancel_query_raw(stream, NoTls)
            .await
            .map_err(error::map),
        Some((server_name, rustls_cfg)) => {
            let mut make = MakeRustlsConnect::new(rustls_cfg.clone());
            let Ok(tls_connect) = MakeTlsConnect::<S>::make_tls_connect(&mut make, server_name);
            token
                .cancel_query_raw(stream, tls_connect)
                .await
                .map_err(error::map)
        }
    }
}

#[async_trait::async_trait]
impl Connection for PgConnection {
    async fn execute(&mut self, req: ExecRequest<'_>) -> Result<Vec<StatementResult>, DriverError> {
        if req.params.is_empty() {
            simple::run(&self.client, req.sql, req.opts.max_rows).await
        } else {
            extended::run(&self.client, req.sql, req.params, req.opts.max_rows).await
        }
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::clone(&self.canceller) as Arc<dyn Canceller>
    }

    async fn apply_guard(&mut self, read_only: bool) -> Result<GuardSupport, DriverError> {
        let sql = if read_only {
            "SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY"
        } else {
            "SET SESSION CHARACTERISTICS AS TRANSACTION READ WRITE"
        };
        self.client.batch_execute(sql).await.map_err(error::map)?;
        Ok(GuardSupport::Enforced)
    }

    async fn introspect(&mut self) -> Result<SchemaTree, DriverError> {
        introspect::run(&self.client).await
    }

    async fn close(self: Box<Self>) -> Result<(), DriverError> {
        let Self { client, task, .. } = *self;
        drop(client);
        let _ = task.await;
        Ok(())
    }
}

#[async_trait::async_trait]
impl Canceller for PgCanceller {
    async fn cancel(&self) -> Result<(), DriverError> {
        let tls_cfg = resolve_tls(self.tls, &self.endpoint, self.tls_server_name.as_deref())?;
        let tls_ref = tls_cfg
            .as_ref()
            .map(|(name, rc)| (name.as_str(), rc.as_ref()));

        match &self.endpoint {
            Endpoint::Tcp { host, port } => {
                let stream = TcpStream::connect((host.as_str(), *port))
                    .await
                    .map_err(|e| DriverError::Connect(e.to_string()))?;
                cancel_stream(&self.token, stream, tls_ref).await
            }
            #[cfg(unix)]
            Endpoint::Unix { path } => {
                let stream = tokio::net::UnixStream::connect(path)
                    .await
                    .map_err(|e| DriverError::Connect(e.to_string()))?;
                cancel_stream(&self.token, stream, tls_ref).await
            }
            #[cfg(not(unix))]
            Endpoint::Unix { .. } => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn unix_socket_with_tls_requires_server_name() {
        let err = resolve_tls(
            TlsMode::VerifyFull,
            &Endpoint::Unix {
                path: PathBuf::from("/tmp/pg.sock"),
            },
            None,
        )
        .unwrap_err();
        assert!(matches!(err, DriverError::Tls(_)), "{err:?}");
    }

    #[test]
    fn unix_socket_with_tls_accepts_explicit_server_name() {
        let res = resolve_tls(
            TlsMode::VerifyFull,
            &Endpoint::Unix {
                path: PathBuf::from("/tmp/pg.sock"),
            },
            Some("db.example.com"),
        );
        assert!(matches!(res, Ok(Some((name, _))) if name == "db.example.com"));
    }

    #[test]
    fn invalid_server_name_is_tls_error() {
        let err = resolve_tls(
            TlsMode::VerifyFull,
            &Endpoint::Tcp {
                host: "bad name!".to_owned(),
                port: 5432,
            },
            None,
        )
        .unwrap_err();
        assert!(matches!(err, DriverError::Tls(_)), "{err:?}");
    }
}
