#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use datagear::template::ParamValue;
use datagear::{
    ConnectConfig, Connection, Credentials, Driver, DriverError, Endpoint, ExecOpts, ExecRequest,
    GuardSupport, TableKind, TlsMode, Value,
};
use gear_postgres::PostgresDriver;
use secrecy::SecretString;
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, ImageExt};
use testcontainers_modules::postgres::Postgres;

async fn start_pg() -> ContainerAsync<Postgres> {
    Postgres::default()
        .with_tag("16-alpine")
        .start()
        .await
        .unwrap()
}

async fn pg_cfg(pg: &ContainerAsync<Postgres>, tls: TlsMode) -> ConnectConfig {
    ConnectConfig {
        endpoint: Endpoint::Tcp {
            host: pg.get_host().await.unwrap().to_string(),
            port: pg.get_host_port_ipv4(5432).await.unwrap(),
        },
        tls,
        tls_server_name: None,
        database: Some("postgres".to_owned()),
        user: Some("postgres".to_owned()),
    }
}

fn creds(pw: &str) -> Credentials {
    Credentials {
        password: Some(SecretString::from(pw)),
    }
}

fn req(sql: &str) -> ExecRequest<'_> {
    ExecRequest {
        sql,
        params: &[],
        opts: ExecOpts::default(),
    }
}

async fn connect_pg(pg: &ContainerAsync<Postgres>) -> Box<dyn Connection> {
    PostgresDriver
        .connect(&pg_cfg(pg, TlsMode::Disabled).await, &creds("postgres"))
        .await
        .unwrap()
}

#[tokio::test]
async fn connect_and_select() {
    let pg = start_pg().await;
    let mut conn = connect_pg(&pg).await;
    let res = conn.execute(req("SELECT 1 AS one")).await.unwrap();
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].columns[0].name, "one");
    assert_eq!(res[0].rows, vec![vec![Value::Text("1".to_owned())]]);
    conn.close().await.unwrap();
}

#[tokio::test]
async fn params_bind_as_text() {
    let pg = start_pg().await;
    let mut conn = connect_pg(&pg).await;
    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    let params = [
        ParamValue::Date("2026-12-10".to_owned()),
        ParamValue::Integer(21),
        ParamValue::Uuid(uuid.to_owned()),
    ];
    let res = conn
        .execute(ExecRequest {
            sql: "SELECT $1::date + 1, $2::int * 2, $3::uuid",
            params: &params,
            opts: ExecOpts::default(),
        })
        .await
        .unwrap();
    assert_eq!(
        res[0].rows,
        vec![vec![
            Value::Text("2026-12-11".to_owned()),
            Value::Int(42),
            Value::Text(uuid.to_owned()),
        ]]
    );
    conn.close().await.unwrap();
}

#[tokio::test]
async fn row_cap_truncates_and_counts() {
    let pg = start_pg().await;
    let mut conn = connect_pg(&pg).await;
    let res = conn
        .execute(ExecRequest {
            sql: "SELECT g FROM generate_series(1, 25000) g",
            params: &[],
            opts: ExecOpts { max_rows: 10_000 },
        })
        .await
        .unwrap();
    assert_eq!(res[0].rows.len(), 10_000);
    assert!(res[0].truncated);
    assert_eq!(res[0].total_rows, Some(25_000));
    conn.close().await.unwrap();
}

#[tokio::test]
async fn cancel_stops_sleep() {
    let pg = start_pg().await;
    let mut conn = connect_pg(&pg).await;
    let cancel = conn.canceller();
    let task = tokio::spawn(async move {
        let out = conn.execute(req("SELECT pg_sleep(30)")).await;
        let _ = conn.close().await;
        out
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    cancel.cancel().await.unwrap();
    let res = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(res, Err(DriverError::Cancelled));
}

#[tokio::test]
async fn db_guard_blocks_write() {
    let pg = start_pg().await;
    let mut conn = connect_pg(&pg).await;
    assert_eq!(
        conn.apply_guard(true).await.unwrap(),
        GuardSupport::Enforced
    );
    let err = conn
        .execute(req("CREATE TABLE x(i int)"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, DriverError::Database { code: Some(ref c), .. } if c == "25006"),
        "{err:?}"
    );
    assert_eq!(
        conn.apply_guard(false).await.unwrap(),
        GuardSupport::Enforced
    );
    conn.execute(req("CREATE TABLE x(i int)")).await.unwrap();
    conn.close().await.unwrap();
}

#[tokio::test]
async fn verify_full_without_server_tls_fails() {
    let pg = start_pg().await;
    let err = PostgresDriver
        .connect(&pg_cfg(&pg, TlsMode::VerifyFull).await, &creds("postgres"))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(err, DriverError::Tls(_) | DriverError::Connect(_)),
        "{err:?}"
    );
    let mut conn = connect_pg(&pg).await;
    let res = conn
        .execute(req("SELECT count(*) FROM pg_stat_activity \
             WHERE pid <> pg_backend_pid() AND backend_type = 'client backend'"))
        .await
        .unwrap();
    assert_eq!(res[0].rows, vec![vec![Value::Text("0".to_owned())]]);
    conn.close().await.unwrap();
}

#[tokio::test]
async fn wrong_password_is_auth_and_redacted() {
    let pg = start_pg().await;
    let wrong_pw = "secret-wrong-pg-pw-991";
    let err = PostgresDriver
        .connect(&pg_cfg(&pg, TlsMode::Disabled).await, &creds(wrong_pw))
        .await
        .err()
        .unwrap();
    assert!(matches!(err, DriverError::Auth(_)), "{err:?}");
    assert!(!err.to_string().contains(wrong_pw), "{err}");
    assert!(!format!("{err:?}").contains(wrong_pw), "{err:?}");
}

#[tokio::test]
async fn introspect_lists_table() {
    let pg = start_pg().await;
    let mut conn = connect_pg(&pg).await;
    conn.execute(req("CREATE TABLE widgets (id int NOT NULL, label text)"))
        .await
        .unwrap();
    let tree = conn.introspect().await.unwrap();
    let public = tree.schemas.iter().find(|s| s.name == "public").unwrap();
    let tbl = public.tables.iter().find(|t| t.name == "widgets").unwrap();
    assert_eq!(tbl.kind, TableKind::Table);
    assert_eq!(tbl.columns.len(), 2);
    assert_eq!(tbl.columns[0].name, "id");
    assert!(!tbl.columns[0].nullable);
    assert_eq!(tbl.columns[1].name, "label");
    assert!(tbl.columns[1].nullable);
    conn.close().await.unwrap();
}
