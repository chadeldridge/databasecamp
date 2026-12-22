use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use assert_cmd::cargo::cargo_bin_cmd;
use datagear::sql::SqlDialect;
use datagear::{
    AccessMode, Canceller, ConnectConfig, Connection, Credentials, Dialect, Driver, DriverError,
    ExecRequest, GuardSupport, SchemaTree, StatementResult, TlsMode,
};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::credential::{CredentialKey, MemoryStore, SecretStore, SecretString};
use datapack::guard::{App, DEFAULT_IDLE_REVERT};
use datapack::registry::GearRegistry;
use datapack::session::{Session, SessionContext};
use predicates::prelude::*;

#[test]
fn help_matches_fixture() {
    let output = cargo_bin_cmd!("dbc")
        .arg("--help")
        .output()
        .expect("run dbc --help");
    assert!(output.status.success(), "dbc --help should succeed");

    let stdout = String::from_utf8(output.stdout)
        .expect("utf-8 help output")
        .replace("\r\n", "\n")
        .replace("Usage: dbc.exe", "Usage: dbc");
    let expected = include_str!("fixtures/help.txt").replace("\r\n", "\n");

    assert_eq!(stdout, expected);
    assert!(
        stdout.ends_with("Access modes are an application safeguard, not a database permission.\n")
    );
}

#[test]
fn version_prints_package_version() {
    cargo_bin_cmd!("dbc")
        .arg("--version")
        .assert()
        .success()
        .stdout(format!("dbc {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn bogus_flag_exits_with_clap_usage_error() {
    cargo_bin_cmd!("dbc")
        .args(["--profiles", "/nonexistent", "--bogus"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--bogus"));
}

struct FakeDriver {
    fail_auth: bool,
}

#[async_trait::async_trait]
impl Driver for FakeDriver {
    fn id(&self) -> &'static str {
        "fake"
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
        tracing::info!(?cfg, ?creds, "opening fake driver connection");
        if self.fail_auth {
            return Err(DriverError::Auth(
                "password authentication failed".to_owned(),
            ));
        }
        Ok(Box::new(FakeConnection))
    }
}

struct FakeConnection;

struct NoopCanceller;

#[async_trait::async_trait]
impl Canceller for NoopCanceller {
    async fn cancel(&self) -> Result<(), DriverError> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl Connection for FakeConnection {
    async fn execute(
        &mut self,
        _req: ExecRequest<'_>,
    ) -> Result<Vec<StatementResult>, DriverError> {
        Ok(Vec::new())
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::new(NoopCanceller)
    }

    async fn apply_guard(&mut self, _read_only: bool) -> Result<GuardSupport, DriverError> {
        Ok(GuardSupport::Enforced)
    }

    async fn introspect(&mut self) -> Result<SchemaTree, DriverError> {
        Ok(SchemaTree {
            schemas: Vec::new(),
        })
    }

    async fn close(self: Box<Self>) -> Result<(), DriverError> {
        Ok(())
    }
}

fn secret_profile(driver: &str) -> ConnectionProfile {
    ConnectionProfile {
        name: "prod".to_owned(),
        driver: driver.to_owned(),
        environment: Some("production".to_owned()),
        host: Some("db.internal".to_owned()),
        port: Some(5432),
        database: Some("app".to_owned()),
        user: Some("app_ro".to_owned()),
        credential: CredentialRef::Vault {
            key: "prod-vault-pw".to_owned(),
        },
        mode_credentials: BTreeMap::new(),
        default_mode: AccessMode::View,
        max_mode: AccessMode::Edit,
        db_guard: true,
        tls: TlsMode::VerifyFull,
        ssh: None,
        history: true,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn logging_redacts_secret_during_session_connect() {
    const SECRET: &str = "s3cr3t-pw";

    let tmp = tempfile::tempdir().expect("tempdir");
    let log_dir = tmp.path().join("logs");
    let runtime_dir = tmp.path().join("run");
    let guard = dbc_tui::init_logging(&log_dir).expect("init_logging");

    let vault = MemoryStore::new();
    let key = CredentialKey::new("prod-vault-pw").expect("valid credential key");
    vault
        .set(&key, &SecretString::from(SECRET))
        .expect("store secret in memory vault");

    let mut registry = GearRegistry::new();
    registry.register(Arc::new(FakeDriver { fail_auth: false }));

    let ctx = SessionContext {
        registry,
        secrets: Arc::new(MemoryStore::new()),
        vault: Some(Arc::new(vault)),
        idle_revert: DEFAULT_IDLE_REVERT,
        runtime_dir: runtime_dir.clone(),
    };

    let profile = secret_profile("fake");
    tracing::info!(?ctx, ?profile, "starting session connect");
    let session = Session::open(&ctx, profile, App::Studio, Instant::now())
        .await
        .expect("session open should succeed");
    tracing::info!(?session, "session opened");
    session.close().await.expect("session close");

    let mut fail_registry = GearRegistry::new();
    fail_registry.register(Arc::new(FakeDriver { fail_auth: true }));
    let fail_vault = MemoryStore::new();
    fail_vault
        .set(&key, &SecretString::from(SECRET))
        .expect("store secret in failing vault");
    let fail_ctx = SessionContext {
        registry: fail_registry,
        secrets: Arc::new(MemoryStore::new()),
        vault: Some(Arc::new(fail_vault)),
        idle_revert: DEFAULT_IDLE_REVERT,
        runtime_dir,
    };
    let err = Session::open(
        &fail_ctx,
        secret_profile("fake"),
        App::Studio,
        Instant::now(),
    )
    .await
    .expect_err("auth failure expected");
    tracing::warn!(error = %err, ?err, "session connect failed");

    drop(guard);

    let log_path = log_dir.join("dbc.log");
    assert!(log_path.is_file(), "dbc.log should be created");
    let contents = std::fs::read_to_string(&log_path).expect("read dbc.log");
    assert!(
        contents.contains("opening fake driver connection")
            && contents.contains("session opened")
            && contents.contains("session connect failed"),
        "expected tracing events in dbc.log, got: {contents}"
    );
    assert!(
        !contents.contains(SECRET),
        "secret leaked into dbc.log: {contents}"
    );
}
