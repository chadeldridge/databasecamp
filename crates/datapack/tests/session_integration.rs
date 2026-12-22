#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use datagear::sql::SqlDialect;
use datagear::{
    AccessMode, ConnectConfig, Credentials, Driver, Endpoint, ExecOpts, ExecRequest, TlsMode, Value,
};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::credential::{CredentialKey, MemoryStore, SecretStore, SecretString};
use datapack::guard::App;
use datapack::registry::GearRegistry;
use datapack::script::{load_script, parse_approvals, prepare};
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
        runtime_dir: std::env::temp_dir().join("dbc-session-integ"),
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

#[tokio::test]
async fn edit_after_view_can_write() {
    let (_pg, ctx, profile) = start_pg().await;
    setup_table(&profile, "CREATE TABLE items (id int)").await;
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile, App::Studio, t0).await.unwrap();

    let denied = s
        .run_adhoc("CREATE TABLE blocked (id int)", ExecOpts::default(), t0)
        .await
        .unwrap_err();
    assert!(matches!(denied, SessionError::Denied(_)));

    s.switch_mode(AccessMode::Edit, t0 + Duration::from_secs(1))
        .await
        .unwrap();
    s.run_adhoc(
        "INSERT INTO items VALUES (1)",
        ExecOpts::default(),
        t0 + Duration::from_secs(2),
    )
    .await
    .unwrap();
    let out = s
        .run_adhoc(
            "SELECT id FROM items",
            ExecOpts::default(),
            t0 + Duration::from_secs(3),
        )
        .await
        .unwrap();
    assert_eq!(out.results[0].rows, vec![vec![Value::Text("1".into())]]);
    s.close().await.unwrap();
}

#[tokio::test]
async fn approved_script_runs_end_to_end() {
    let (_pg, ctx, profile) = start_pg().await;
    setup_table(&profile, "CREATE TABLE events (d date)").await;
    let t0 = Instant::now();
    let mut s = Session::open(&ctx, profile, App::Studio, t0).await.unwrap();

    let d = SqlDialect::postgres();
    let prep = prepare(
        load_script(
            "-- dbc:script\n-- name = \"log-event\"\n-- [vars.DAY]\n-- type = \"date\"\nINSERT INTO events (d) VALUES ({{DAY}}) RETURNING d::text\n",
            &d,
        )
        .unwrap(),
        &d,
    )
    .unwrap();
    let approvals = parse_approvals(&format!(
        "[[approval]]\nscript = \"log-event.sql\"\nfingerprint = \"{}\"\nmodes = [\"view\"]\nconnections = [\"pg\"]\napproved_by = \"Pat\"\napproved_at = 2026-12-03T10:00:00Z\n",
        prep.fingerprint()
    ))
    .unwrap()
    .approvals;
    let inputs = BTreeMap::from([("DAY".into(), SecretString::from("2026-12-10"))]);

    let out = s
        .run_script(&prep, &inputs, &approvals, ExecOpts::default(), t0)
        .await
        .unwrap();
    assert_eq!(s.mode(), AccessMode::View);
    assert_eq!(out.login_mode, AccessMode::Edit);
    assert!(out.approval.as_ref().is_some_and(|a| a.verified));
    assert_eq!(
        out.results[0].rows,
        vec![vec![Value::Text("2026-12-10".into())]]
    );
    s.close().await.unwrap();
}
