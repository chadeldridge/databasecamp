//! SSH tunnels with `known_hosts` verification and local Unix-socket forwarding.
//!
//! [`Tunnel::open`] connects to an SSH bastion, verifies the remote host key
//! against `known_hosts` (failing closed on unknown or changed keys),
//! authenticates via SSH agent (`SSH_AUTH_SOCK`) or a private key file, and
//! binds a private `0600` Unix domain socket inside a `0700` runtime directory.
//! Dropping the [`Tunnel`] stops the listener and removes the temporary socket
//! and directory.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use russh::client::{self, Handle, Handler};
use russh::keys::{
    PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate, check_known_hosts,
    check_known_hosts_path, load_secret_key, ssh_key,
};
use tempfile::TempDir;
use tokio::task::{JoinHandle, JoinSet};

use crate::config::{CredentialRef, SshAuth, SshConfig};
use crate::credential::{self, ExposeSecret, ResolveError, SecretStore};

/// An active SSH port-forwarding tunnel bound to a local Unix domain socket.
///
/// Connections accepted on [`Tunnel::socket_path`] are forwarded over SSH
/// `direct-tcpip` channels to the configured database host and port. Dropping
/// the tunnel stops the listener task and deletes the socket directory.
#[derive(Debug)]
pub struct Tunnel {
    socket_path: PathBuf,
    _dir: TempDir,
    task: JoinHandle<()>,
}

impl Tunnel {
    /// Opens an SSH tunnel to `cfg`, forwarding connections from a local Unix
    /// domain socket to `target` (`(host, port)`).
    ///
    /// # Errors
    ///
    /// Returns:
    /// - [`TunnelError::HostKeyUnknown`] if the server key is not in `known_hosts`.
    /// - [`TunnelError::HostKeyMismatch`] if the server key differs from `known_hosts`.
    /// - [`TunnelError::Credential`] if resolving a key passphrase fails.
    /// - [`TunnelError::Auth`] if SSH authentication fails or the key cannot be loaded.
    /// - [`TunnelError::Connect`] if establishing the SSH session fails.
    /// - [`TunnelError::Io`] if creating the private runtime directory or Unix
    ///   socket fails.
    pub async fn open(
        cfg: &SshConfig,
        target: (&str, u16),
        runtime_dir: &Path,
        keyring: &dyn SecretStore,
        vault: Option<&dyn SecretStore>,
    ) -> Result<Self, TunnelError> {
        #[cfg(not(unix))]
        {
            let _ = (cfg, target, runtime_dir, keyring, vault);
            return Err(TunnelError::Io(
                "SSH Unix-socket tunnels are only supported on Unix".to_owned(),
            ));
        }

        #[cfg(unix)]
        {
            let client_cfg = client::Config {
                nodelay: true,
                ..Default::default()
            };
            let handler = ClientHandler {
                host: cfg.host.clone(),
                port: cfg.port,
                known_hosts: cfg.known_hosts.clone(),
            };
            let mut handle =
                client::connect(Arc::new(client_cfg), (cfg.host.as_str(), cfg.port), handler)
                    .await
                    .map_err(|ClientError(err)| err)?;

            if let Err(err) = authenticate(&mut handle, cfg, keyring, vault).await {
                let _ = handle
                    .disconnect(russh::Disconnect::ByApplication, "", "")
                    .await;
                return Err(err);
            }

            let tunnels_dir = make_private_dir(&runtime_dir.join("tunnels"))
                .map_err(|e| TunnelError::Io(e.to_string()))?;
            let dir =
                create_socket_dir(&tunnels_dir).map_err(|e| TunnelError::Io(e.to_string()))?;
            let socket_path = dir.path().join("db.sock");
            let listener =
                bind_private_socket(&socket_path).map_err(|e| TunnelError::Io(e.to_string()))?;

            let target_host = target.0.to_owned();
            let target_port = u32::from(target.1);
            let handle = Arc::new(handle);
            let task = tokio::spawn(accept_loop(listener, handle, target_host, target_port));

            Ok(Self {
                socket_path,
                _dir: dir,
                task,
            })
        }
    }

    /// Path to the local Unix domain socket forwarding to the target database.
    #[must_use]
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Errors from opening or verifying an SSH tunnel.
///
/// Error messages never include secret keys, key material, or passphrases.
#[derive(Debug, thiserror::Error)]
pub enum TunnelError {
    /// The remote host key is not recorded in `known_hosts`.
    #[error(
        "SSH host key for `{host}` is not in known_hosts; connect once with `ssh` to verify and record the key"
    )]
    HostKeyUnknown {
        /// Target SSH host.
        host: String,
    },
    /// The remote host key differs from the entry in `known_hosts`.
    #[error("SSH host key mismatch for `{host}`: server key differs from known_hosts")]
    HostKeyMismatch {
        /// Target SSH host.
        host: String,
    },
    /// SSH authentication failed.
    #[error("SSH authentication failed: {0}")]
    Auth(String),
    /// Connecting to or communicating with the SSH server failed.
    #[error("SSH connection error: {0}")]
    Connect(String),
    /// Local runtime directory or Unix socket I/O failed.
    #[error("tunnel I/O error: {0}")]
    Io(String),
    /// Resolving the SSH key passphrase failed.
    #[error(transparent)]
    Credential(#[from] ResolveError),
}

/// Creates `base` (and any missing parents) with `0700` permissions on Unix.
pub(crate) fn make_private_dir(base: &Path) -> std::io::Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(base)?;
        std::fs::set_permissions(base, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(base)?;
    }
    Ok(base.to_path_buf())
}

#[cfg(unix)]
fn create_socket_dir(tunnels_dir: &Path) -> std::io::Result<TempDir> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .prefix("dbc-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(tunnels_dir)
}

#[cfg(unix)]
fn bind_private_socket(socket_path: &Path) -> std::io::Result<tokio::net::UnixListener> {
    use std::os::unix::fs::PermissionsExt;
    let listener = tokio::net::UnixListener::bind(socket_path)?;
    std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

#[cfg(unix)]
async fn accept_loop(
    listener: tokio::net::UnixListener,
    handle: Arc<Handle<ClientHandler>>,
    target_host: String,
    target_port: u32,
) {
    let mut active = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((mut unix_stream, _)) = accepted else {
                    break;
                };
                let handle = Arc::clone(&handle);
                let host = target_host.clone();
                active.spawn(async move {
                    let Ok(channel) = handle
                        .channel_open_direct_tcpip(host, target_port, "127.0.0.1", 0)
                        .await
                    else {
                        return;
                    };
                    let mut channel_stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut unix_stream, &mut channel_stream).await;
                });
            }
            Some(_) = active.join_next(), if !active.is_empty() => {}
        }
    }
}

struct ClientHandler {
    host: String,
    port: u16,
    known_hosts: Option<PathBuf>,
}

#[derive(Debug)]
struct ClientError(TunnelError);

impl From<russh::Error> for ClientError {
    fn from(err: russh::Error) -> Self {
        Self(TunnelError::Connect(err.to_string()))
    }
}

impl Handler for ClientHandler {
    type Error = ClientError;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = server_public_key else {
            return Err(ClientError(TunnelError::HostKeyUnknown {
                host: self.host.clone(),
            }));
        };
        verify_host_key(&self.host, self.port, key, self.known_hosts.as_deref())
            .map(|()| true)
            .map_err(ClientError)
    }
}

fn verify_host_key(
    host: &str,
    port: u16,
    pubkey: &PublicKey,
    known_hosts: Option<&Path>,
) -> Result<(), TunnelError> {
    let result = match known_hosts {
        Some(path) => check_known_hosts_path(host, port, pubkey, path),
        None => check_known_hosts(host, port, pubkey),
    };
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(TunnelError::HostKeyUnknown {
            host: host.to_owned(),
        }),
        Err(russh::keys::Error::KeyChanged { .. }) => Err(TunnelError::HostKeyMismatch {
            host: host.to_owned(),
        }),
        Err(russh::keys::Error::NoHomeDir) => Err(TunnelError::Io(
            "cannot locate ~/.ssh/known_hosts: home directory is unknown".to_owned(),
        )),
        Err(err) => Err(TunnelError::Connect(format!(
            "failed to verify known_hosts for `{host}`: {err}"
        ))),
    }
}

async fn rsa_hash_if_needed(
    handle: &Handle<ClientHandler>,
    algorithm: ssh_key::Algorithm,
) -> Option<ssh_key::HashAlg> {
    if algorithm.is_rsa() {
        handle
            .best_supported_rsa_hash()
            .await
            .ok()
            .flatten()
            .flatten()
    } else {
        None
    }
}

fn load_key_from_file(
    path: &Path,
    passphrase: Option<&CredentialRef>,
    keyring: &dyn SecretStore,
    vault: Option<&dyn SecretStore>,
) -> Result<PrivateKey, TunnelError> {
    let resolved = match passphrase {
        Some(r) => Some(credential::resolve(r, keyring, vault)?),
        None => None,
    };
    let pass_str = resolved
        .as_ref()
        .and_then(|c| c.password.as_ref().map(ExposeSecret::expose_secret));
    load_secret_key(path, pass_str).map_err(|err| {
        TunnelError::Auth(format!(
            "failed to load SSH private key `{}`: {err}",
            path.display()
        ))
    })
}

async fn authenticate(
    handle: &mut Handle<ClientHandler>,
    cfg: &SshConfig,
    keyring: &dyn SecretStore,
    vault: Option<&dyn SecretStore>,
) -> Result<(), TunnelError> {
    match &cfg.auth {
        SshAuth::Agent => authenticate_agent(handle, &cfg.user).await,
        SshAuth::KeyFile { path, passphrase } => {
            let key = load_key_from_file(path, passphrase.as_ref(), keyring, vault)?;
            let hash_alg = rsa_hash_if_needed(handle, key.algorithm()).await;
            let key_with_alg = PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg);
            let res = handle
                .authenticate_publickey(&cfg.user, key_with_alg)
                .await
                .map_err(|e| TunnelError::Auth(format!("public key authentication failed: {e}")))?;
            if res.success() {
                Ok(())
            } else {
                Err(TunnelError::Auth(format!(
                    "SSH server rejected public key for user `{}`",
                    cfg.user
                )))
            }
        }
    }
}

#[cfg(unix)]
async fn authenticate_agent(
    handle: &mut Handle<ClientHandler>,
    user: &str,
) -> Result<(), TunnelError> {
    use russh::keys::agent::AgentIdentity;
    use russh::keys::agent::client::AgentClient;

    let mut agent = AgentClient::connect_env()
        .await
        .map_err(|e| TunnelError::Auth(format!("cannot connect to SSH agent: {e}")))?;
    let identities = agent
        .request_identities()
        .await
        .map_err(|e| TunnelError::Auth(format!("failed to list SSH agent identities: {e}")))?;
    if identities.is_empty() {
        return Err(TunnelError::Auth("SSH agent has no identities".to_owned()));
    }

    for identity in identities {
        let result = match identity {
            AgentIdentity::PublicKey { key, .. } => {
                let hash_alg = rsa_hash_if_needed(handle, key.algorithm()).await;
                handle
                    .authenticate_publickey_with(user, key, hash_alg, &mut agent)
                    .await
            }
            AgentIdentity::Certificate { certificate, .. } => {
                let hash_alg =
                    rsa_hash_if_needed(handle, certificate.public_key().algorithm()).await;
                handle
                    .authenticate_certificate_with(user, certificate, hash_alg, &mut agent)
                    .await
            }
        };
        if let Ok(res) = result
            && res.success()
        {
            return Ok(());
        }
    }

    Err(TunnelError::Auth(format!(
        "SSH agent authentication failed for user `{user}`"
    )))
}

#[cfg(not(unix))]
async fn authenticate_agent(
    _handle: &mut Handle<ClientHandler>,
    _user: &str,
) -> Result<(), TunnelError> {
    Err(TunnelError::Auth(
        "SSH agent authentication via SSH_AUTH_SOCK is only supported on Unix".to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credential::{CredentialKey, MemoryStore, SecretString};
    use russh::keys::known_hosts::learn_known_hosts_path;
    use russh::keys::ssh_key::{Cipher, Kdf, LineEnding, private::Ed25519Keypair};

    fn test_keypair(seed: u8) -> PrivateKey {
        PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
    }

    #[cfg(unix)]
    #[test]
    fn runtime_dir_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let fresh = tmp.path().join("tunnels");
        let created = make_private_dir(&fresh).unwrap();
        assert_eq!(created, fresh);
        let mode = std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);

        let existing = tmp.path().join("existing");
        std::fs::create_dir(&existing).unwrap();
        std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o755)).unwrap();
        make_private_dir(&existing).unwrap();
        let mode = std::fs::metadata(&existing).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn known_hosts_unknown_and_mismatch() {
        let tmp = tempfile::tempdir().unwrap();
        let kh_path = tmp.path().join("known_hosts");
        let key1 = test_keypair(1).public_key().clone();
        let key2 = test_keypair(2).public_key().clone();

        let err = verify_host_key("bastion.example.com", 22, &key1, Some(&kh_path)).unwrap_err();
        assert!(
            matches!(err, TunnelError::HostKeyUnknown { ref host } if host == "bastion.example.com"),
            "expected HostKeyUnknown, got {err:?}"
        );
        let msg = err.to_string();
        assert!(msg.contains("ssh"), "{msg}");

        learn_known_hosts_path("bastion.example.com", 22, &key1, &kh_path).unwrap();
        verify_host_key("bastion.example.com", 22, &key1, Some(&kh_path)).unwrap();

        let err = verify_host_key("bastion.example.com", 22, &key2, Some(&kh_path)).unwrap_err();
        assert!(
            matches!(err, TunnelError::HostKeyMismatch { ref host } if host == "bastion.example.com"),
            "expected HostKeyMismatch, got {err:?}"
        );
    }

    #[test]
    fn tunnel_errors_never_leak() {
        let passphrase = "s3cr3t-ssh-passphrase";
        let keyring = MemoryStore::new();
        let key = CredentialKey::new("ssh/test").unwrap();

        let missing_ref = CredentialRef::Keyring {
            key: "ssh/test".to_owned(),
        };
        let err: TunnelError = credential::resolve(&missing_ref, &keyring, None)
            .unwrap_err()
            .into();
        let missing_dbg = format!("{err:?}");
        let missing_disp = err.to_string();
        assert!(!missing_dbg.contains(passphrase), "{missing_dbg}");
        assert!(!missing_disp.contains(passphrase), "{missing_disp}");

        keyring.set(&key, &SecretString::from(passphrase)).unwrap();

        let tmp = tempfile::tempdir().unwrap();
        let key_path = tmp.path().join("id_ed25519");
        let encrypted = test_keypair(3)
            .encrypt_with(
                Cipher::Aes256Ctr,
                Kdf::Bcrypt {
                    salt: vec![7; 16],
                    rounds: 1,
                },
                42,
                "different-passphrase",
            )
            .unwrap();
        std::fs::write(&key_path, encrypted.to_openssh(LineEnding::LF).unwrap()).unwrap();

        let err = load_key_from_file(&key_path, Some(&missing_ref), &keyring, None).unwrap_err();
        assert!(matches!(err, TunnelError::Auth(_)), "{err:?}");
        for out in [format!("{err:?}"), err.to_string()] {
            assert!(!out.contains(passphrase), "{out}");
            assert!(!out.contains("different-passphrase"), "{out}");
        }

        let variants = [
            TunnelError::HostKeyUnknown {
                host: "h".to_owned(),
            },
            TunnelError::HostKeyMismatch {
                host: "h".to_owned(),
            },
            TunnelError::Auth("bad key".to_owned()),
            TunnelError::Connect("refused".to_owned()),
            TunnelError::Io("permission denied".to_owned()),
            TunnelError::Credential(ResolveError::Unsupported("gcp-adc")),
        ];
        for v in variants {
            let dbg = format!("{v:?}");
            let disp = v.to_string();
            assert!(!dbg.contains(passphrase), "{dbg}");
            assert!(!disp.contains(passphrase), "{disp}");
        }
    }
}
