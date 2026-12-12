//! Connection configuration, SSH tunnel wiring, and credentialed connection opening.

use std::path::{Path, PathBuf};

use datagear::{ConnectConfig, Connection, Credentials, Driver, Endpoint};

use super::SessionError;
use crate::config::{ConnectionProfile, CredentialRef};
use crate::credential::{SecretStore, resolve};
use crate::tunnel::Tunnel;

/// Validates `profile.host` and rejects SSH + Unix socket combinations.
pub(crate) fn validate_host(profile: &ConnectionProfile) -> Result<&str, SessionError> {
    let host = profile
        .host
        .as_deref()
        .filter(|h| !h.trim().is_empty())
        .ok_or_else(|| SessionError::Config("profile has no host".to_owned()))?;
    if host.starts_with('/') && profile.ssh.is_some() {
        return Err(SessionError::Config(
            "ssh requires a non-empty TCP `host` (not a Unix socket path)".to_owned(),
        ));
    }
    Ok(host)
}

/// Builds a [`ConnectConfig`] from `profile` and opens an SSH [`Tunnel`] if configured.
pub(crate) async fn build_connect_config(
    profile: &ConnectionProfile,
    host: &str,
    default_port: u16,
    runtime_dir: &Path,
    secrets: &dyn SecretStore,
    vault: Option<&dyn SecretStore>,
) -> Result<(ConnectConfig, Option<Tunnel>), SessionError> {
    let (endpoint, tls_server_name, tunnel) = if host.starts_with('/') {
        (
            Endpoint::Unix {
                path: PathBuf::from(host),
            },
            None,
            None,
        )
    } else {
        let port = profile.port.unwrap_or(default_port);
        let (endpoint, tunnel) = if let Some(ssh) = &profile.ssh {
            let tunnel = Tunnel::open(ssh, (host, port), runtime_dir, secrets, vault).await?;
            let endpoint = Endpoint::Unix {
                path: tunnel.socket_path().to_path_buf(),
            };
            (endpoint, Some(tunnel))
        } else {
            (
                Endpoint::Tcp {
                    host: host.to_owned(),
                    port,
                },
                None,
            )
        };
        (endpoint, Some(host.to_owned()), tunnel)
    };

    let cfg = ConnectConfig {
        endpoint,
        tls: profile.tls,
        tls_server_name,
        database: profile.database.clone(),
        user: profile.user.clone(),
    };
    Ok((cfg, tunnel))
}

/// Opens a connection using resolved `creds` and optionally enables the read-only guard.
pub(crate) async fn connect_guarded(
    driver: &dyn Driver,
    cfg: &ConnectConfig,
    creds: &Credentials,
    apply_db_guard: bool,
) -> Result<Box<dyn Connection>, SessionError> {
    let mut conn = driver.connect(cfg, creds).await?;
    if apply_db_guard && let Err(err) = conn.apply_guard(true).await {
        let _ = conn.close().await;
        return Err(err.into());
    }
    Ok(conn)
}

/// Resolves `cred_ref`, opens a connection, and optionally enables the read-only guard.
pub(crate) async fn open_connection(
    driver: &dyn Driver,
    cfg: &ConnectConfig,
    cred_ref: &CredentialRef,
    secrets: &dyn SecretStore,
    vault: Option<&dyn SecretStore>,
    apply_db_guard: bool,
) -> Result<Box<dyn Connection>, SessionError> {
    let creds = resolve(cred_ref, secrets, vault)?;
    connect_guarded(driver, cfg, &creds, apply_db_guard).await
}
