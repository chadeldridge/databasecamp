#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

use std::os::unix::fs::PermissionsExt;

use datagear::{
    ConnectConfig, Credentials, Driver, Endpoint, ExecOpts, ExecRequest, TlsMode, Value,
};
use datapack::config::{CredentialRef, SshAuth, SshConfig};
use datapack::credential::{CredentialKey, MemoryStore, SecretStore, SecretString};
use datapack::tunnel::{Tunnel, TunnelError};
use gear_postgres::PostgresDriver;
use russh::keys::known_hosts::learn_known_hosts_path;
use russh::keys::ssh_key::{Cipher, Kdf, LineEnding, private::Ed25519Keypair};
use russh::keys::{PrivateKey, PublicKey};
use testcontainers::core::{ExecCommand, IntoContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{GenericImage, ImageExt};
use testcontainers_modules::postgres::Postgres;

const OPENSSH_TAG: &str =
    "latest@sha256:ae9a29b4d2cc60991396f770ada9b63bff70dbbdc270975db8abf0d319109dcf";

fn setup_ssh_creds(
    dir: &std::path::Path,
    keypair: &PrivateKey,
    ssh_host: String,
    ssh_port: u16,
    kh_path: std::path::PathBuf,
) -> (SshConfig, MemoryStore) {
    let key_path = dir.join("id_ed25519");
    let passphrase = "tunnel-test-passphrase";
    let encrypted = keypair
        .encrypt_with(
            Cipher::Aes256Ctr,
            Kdf::Bcrypt {
                salt: vec![7; 16],
                rounds: 1,
            },
            42,
            passphrase,
        )
        .unwrap();
    std::fs::write(&key_path, encrypted.to_openssh(LineEnding::LF).unwrap()).unwrap();
    std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();

    let keyring = MemoryStore::new();
    keyring
        .set(
            &CredentialKey::new("ssh/test").unwrap(),
            &SecretString::from(passphrase),
        )
        .unwrap();

    let ssh_cfg = SshConfig {
        host: ssh_host,
        port: ssh_port,
        user: "tunnel".to_owned(),
        auth: SshAuth::KeyFile {
            path: key_path,
            passphrase: Some(CredentialRef::Keyring {
                key: "ssh/test".to_owned(),
            }),
        },
        known_hosts: Some(kh_path),
    };
    (ssh_cfg, keyring)
}

#[tokio::test]
async fn ssh_tunnel_for_postgres_verifies_host_key_and_queries() {
    let suffix = std::process::id();
    let net = format!("dbc-tunnel-{suffix}");
    let pg_name = format!("dbc-pg-{suffix}");

    let _pg = Postgres::default()
        .with_tag("16-alpine")
        .with_container_name(&pg_name)
        .with_network(&net)
        .start()
        .await
        .unwrap();

    let keypair = PrivateKey::from(Ed25519Keypair::from_seed(&[9_u8; 32]));
    let pubkey_line = keypair.public_key().to_openssh().unwrap();

    let sshd = GenericImage::new("linuxserver/openssh-server", OPENSSH_TAG)
        .with_exposed_port(2222.tcp())
        .with_wait_for(WaitFor::message_on_stdout("[ls.io-init] done."))
        .with_env_var("USER_NAME", "tunnel")
        .with_env_var("PUBLIC_KEY", pubkey_line)
        .with_copy_to(
            "/config/sshd/sshd_config.d/forwarding.conf",
            b"AllowTcpForwarding yes\n".to_vec(),
        )
        .with_network(&net)
        .start()
        .await
        .unwrap();

    let ssh_host = sshd.get_host().await.unwrap().to_string();
    let ssh_port = sshd.get_host_port_ipv4(2222).await.unwrap();
    for _ in 0..100 {
        if tokio::net::TcpStream::connect((ssh_host.as_str(), ssh_port))
            .await
            .is_ok()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let tmp = tempfile::tempdir().unwrap();
    let kh_path = tmp.path().join("known_hosts");
    let (ssh_cfg, keyring) = setup_ssh_creds(
        tmp.path(),
        &keypair,
        ssh_host.clone(),
        ssh_port,
        kh_path.clone(),
    );

    let err = Tunnel::open(&ssh_cfg, (&pg_name, 5432), tmp.path(), &keyring, None)
        .await
        .unwrap_err();
    assert!(matches!(err, TunnelError::HostKeyUnknown { .. }), "{err:?}");

    let raw_pubkey = sshd
        .exec(ExecCommand::new([
            "cat",
            "/config/ssh_host_keys/ssh_host_ed25519_key.pub",
        ]))
        .await
        .unwrap()
        .stdout_to_vec()
        .await
        .unwrap();
    let host_key =
        PublicKey::from_openssh(std::str::from_utf8(&raw_pubkey).unwrap().trim()).unwrap();
    learn_known_hosts_path(&ssh_host, ssh_port, &host_key, &kh_path).unwrap();

    let tunnel = Tunnel::open(&ssh_cfg, (&pg_name, 5432), tmp.path(), &keyring, None)
        .await
        .unwrap();

    let mut conn = PostgresDriver
        .connect(
            &ConnectConfig {
                endpoint: Endpoint::Unix {
                    path: tunnel.socket_path().to_path_buf(),
                },
                tls: TlsMode::Disabled,
                tls_server_name: None,
                database: Some("postgres".to_owned()),
                user: Some("postgres".to_owned()),
            },
            &Credentials {
                password: Some(SecretString::from("postgres")),
            },
        )
        .await
        .unwrap();
    let res = conn
        .execute(ExecRequest {
            sql: "SELECT 1 AS one",
            params: &[],
            opts: ExecOpts::default(),
        })
        .await
        .unwrap();
    assert_eq!(res[0].rows, vec![vec![Value::Text("1".to_owned())]]);
    conn.close().await.unwrap();
}
