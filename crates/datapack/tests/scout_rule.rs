#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use datagear::sql::SqlDialect;
use datagear::{
    AccessMode, ConnectConfig, Credentials, Driver, Endpoint, ExecOpts, ExecRequest, StatementKind,
    TlsMode, Value,
};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::credential::{CredentialKey, MemoryStore, SecretStore, SecretString};
use datapack::guard::{App, ModeError, RunDenied};
use datapack::registry::GearRegistry;
use datapack::script::{
    LibraryKind, LibraryRef, TrustStore, all_effective_approvals, load_library, load_script,
    prepare,
};
use datapack::session::{Session, SessionContext, SessionError};
use gear_postgres::PostgresDriver;
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, ImageExt};
use testcontainers_modules::postgres::Postgres;

async fn start_pg() -> (ContainerAsync<Postgres>, SessionContext, ConnectionProfile) {
    let pg = Postgres::default()
        .with_tag("16-alpine")
        .start()
        .await
        .unwrap();
    let host = pg.get_host().await.unwrap().to_string();
    let port = pg.get_host_port_ipv4(5432).await.unwrap();

    let mut registry = GearRegistry::new();
    registry.register(Arc::new(PostgresDriver));
    let secrets = Arc::new(MemoryStore::new());
    secrets
        .set(
            &CredentialKey::new("pg").unwrap(),
            &SecretString::from("postgres"),
        )
        .unwrap();

    let ctx = SessionContext {
        registry,
        secrets,
        vault: None,
        idle_revert: Duration::from_mins(15),
        runtime_dir: std::env::temp_dir().join("dbc-scout-rule-integ"),
    };
    let profile = ConnectionProfile {
        name: "pg".into(),
        driver: "postgres".into(),
        host: Some(host),
        port: Some(port),
        database: Some("postgres".into()),
        user: Some("postgres".into()),
        environment: None,
        default_mode: AccessMode::View,
        max_mode: AccessMode::Edit,
        db_guard: true,
        tls: TlsMode::Disabled,
        credential: CredentialRef::Keyring { key: "pg".into() },
        mode_credentials: BTreeMap::default(),
        ssh: None,
        history: true,
    };
    (pg, ctx, profile)
}

async fn setup_table(profile: &ConnectionProfile, sql: &str) {
    let Some(host) = profile.host.as_ref() else {
        panic!("missing host");
    };
    let cfg = ConnectConfig {
        endpoint: Endpoint::Tcp {
            host: host.clone(),
            port: profile.port.unwrap(),
        },
        tls: TlsMode::Disabled,
        tls_server_name: None,
        database: profile.database.clone(),
        user: profile.user.clone(),
    };
    let creds = Credentials {
        password: Some(SecretString::from("postgres")),
    };
    let mut conn = PostgresDriver.connect(&cfg, &creds).await.unwrap();
    conn.execute(ExecRequest {
        sql,
        params: &[],
        opts: ExecOpts::default(),
    })
    .await
    .unwrap();
    conn.close().await.unwrap();
}

fn trust_single_approval(
    tmp: &tempfile::TempDir,
    script_name: &str,
    sql: &str,
    fingerprint: &datapack::script::Fingerprint,
) -> Vec<datapack::script::Approval> {
    let dir = tmp.path().join("team");
    fs::create_dir(&dir).unwrap();
    let filename = format!("{script_name}.sql");
    fs::write(dir.join(&filename), sql).unwrap();
    let appr = format!(
        "[[approval]]\nscript = \"{filename}\"\nfingerprint = \"{fingerprint}\"\n\
         modes = [\"view\"]\nconnections = [\"pg\"]\napproved_by = \"Pat\"\n\
         approved_at = 2026-12-10T00:00:00Z\n"
    );
    fs::write(dir.join("approvals.toml"), &appr).unwrap();
    let trust_path = tmp.path().join("trust.toml");
    let mut trust = TrustStore::open(&trust_path, None).unwrap();
    trust.trust(&dir, &appr).unwrap();
    let lib = LibraryRef {
        label: "team".into(),
        dir,
        kind: LibraryKind::Shared,
    };
    all_effective_approvals(&[load_library(&lib, &trust)])
}

#[tokio::test]
async fn approved_write_refused() {
    let (_pg, ctx, profile) = start_pg().await;
    setup_table(
        &profile,
        "CREATE TABLE t (id int); INSERT INTO t VALUES (1);",
    )
    .await;

    let (t0, opts) = (Instant::now(), ExecOpts::default());
    let mut s = Session::open(&ctx, profile, App::Scout, t0).await.unwrap();

    let d = SqlDialect::postgres();
    let sql = "-- dbc:script\n-- name = \"delete-row\"\n-- [vars.ID]\n-- type = \"integer\"\nDELETE FROM t WHERE id = {{ID}}\n";
    let prep = prepare(load_script(sql, &d).unwrap(), &d).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let approvals = trust_single_approval(&tmp, "delete-row", sql, prep.fingerprint());
    let inputs = BTreeMap::from([("ID".into(), SecretString::from("1"))]);

    let err = s
        .run_script(&prep, &inputs, &approvals, opts, t0)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        SessionError::Denied(RunDenied::ScoutWrite {
            index: 0,
            kind: StatementKind::DataWrite,
        })
    ));
    assert_eq!(
        err.to_string(),
        "DataScout is read-only: statement 0 (DataWrite) writes"
    );

    let out = s
        .run_adhoc("SELECT count(*)::text FROM t", opts, t0)
        .await
        .unwrap();
    assert_eq!(out.results[0].rows, vec![vec![Value::Text("1".into())]]);
    s.close().await.unwrap();
}

#[tokio::test]
async fn approved_unknown_runs_unverified() {
    let (_pg, ctx, profile) = start_pg().await;
    let (t0, opts) = (Instant::now(), ExecOpts::default());
    let mut s = Session::open(&ctx, profile, App::Scout, t0).await.unwrap();

    let d = SqlDialect::postgres();
    let sql = "-- dbc:script\n-- name = \"noop-block\"\nDO $$ BEGIN PERFORM 1; END $$\n";
    let prep = prepare(load_script(sql, &d).unwrap(), &d).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let approvals = trust_single_approval(&tmp, "noop-block", sql, prep.fingerprint());

    let outcome = s
        .run_script(&prep, &BTreeMap::new(), &approvals, opts, t0)
        .await
        .unwrap();
    assert!(!outcome.approval.unwrap().verified);
    assert_eq!(outcome.login_mode, AccessMode::View);
    s.close().await.unwrap();
}

#[tokio::test]
async fn scout_cannot_switch_mode() {
    let (_pg, ctx, profile) = start_pg().await;
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile, App::Scout, t0).await.unwrap();

    let err = s.switch_mode(AccessMode::Edit, t0).await.unwrap_err();
    assert!(matches!(
        err,
        SessionError::Mode(ModeError::Locked(AccessMode::View))
    ));
    s.close().await.unwrap();
}
