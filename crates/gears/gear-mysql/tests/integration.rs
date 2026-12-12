#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use datagear::template::ParamValue;
use datagear::{
    ConnectConfig, Connection, Credentials, Driver, DriverError, Endpoint, ExecOpts, ExecRequest,
    GuardSupport, TableKind, TlsMode, Value,
};
use gear_mysql::MySqlDriver;
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, ImageExt};
use testcontainers_modules::mysql::Mysql;

async fn start_mysql() -> ContainerAsync<Mysql> {
    Mysql::default().with_tag("8.4").start().await.unwrap()
}

async fn mysql_cfg(db: &ContainerAsync<Mysql>, tls: TlsMode) -> ConnectConfig {
    ConnectConfig {
        endpoint: Endpoint::Tcp {
            host: db.get_host().await.unwrap().to_string(),
            port: db.get_host_port_ipv4(3306).await.unwrap(),
        },
        tls,
        tls_server_name: None,
        database: Some("test".to_owned()),
        user: Some("root".to_owned()),
    }
}

fn req(sql: &str) -> ExecRequest<'_> {
    ExecRequest {
        sql,
        params: &[],
        opts: ExecOpts::default(),
    }
}

async fn connect_mysql(db: &ContainerAsync<Mysql>) -> Box<dyn Connection> {
    MySqlDriver
        .connect(
            &mysql_cfg(db, TlsMode::Disabled).await,
            &Credentials::default(),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn connect_and_select() {
    let db = start_mysql().await;
    let mut conn = connect_mysql(&db).await;
    let res = conn.execute(req("SELECT 1 AS one")).await.unwrap();
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].columns[0].name, "one");
    assert_eq!(res[0].rows, vec![vec![Value::Text("1".to_owned())]]);
    conn.close().await.unwrap();
}

#[tokio::test]
async fn multi_result_sets() {
    let db = start_mysql().await;
    let mut conn = connect_mysql(&db).await;
    let res = conn.execute(req("SELECT 1; SELECT 2")).await.unwrap();
    assert_eq!(res.len(), 2);
    assert_eq!(res[0].rows, vec![vec![Value::Text("1".to_owned())]]);
    assert_eq!(res[1].rows, vec![vec![Value::Text("2".to_owned())]]);
    conn.close().await.unwrap();
}

#[tokio::test]
async fn params_bind() {
    let db = start_mysql().await;
    let mut conn = connect_mysql(&db).await;
    conn.execute(req(
        "CREATE TABLE ptest (ts DATETIME NOT NULL, n INT NOT NULL, s VARCHAR(32) NOT NULL)",
    ))
    .await
    .unwrap();
    let insert_params = [
        ParamValue::Timestamp("2026-12-10T12:34:56+02:00".to_owned()),
        ParamValue::Integer(21),
        ParamValue::Text("hello".to_owned()),
    ];
    conn.execute(ExecRequest {
        sql: "INSERT INTO ptest VALUES (?, ?, ?)",
        params: &insert_params,
        opts: ExecOpts::default(),
    })
    .await
    .unwrap();
    let res = conn
        .execute(ExecRequest {
            sql: "SELECT ts, n * 2, s FROM ptest WHERE n = ?",
            params: &[ParamValue::Integer(21)],
            opts: ExecOpts::default(),
        })
        .await
        .unwrap();
    assert_eq!(
        res[0].rows,
        vec![vec![
            Value::Text("2026-12-10 10:34:56".to_owned()),
            Value::Int(42),
            Value::Text("hello".to_owned()),
        ]]
    );
    conn.close().await.unwrap();
}

#[tokio::test]
async fn row_cap_truncates_and_counts() {
    let db = start_mysql().await;
    let mut conn = connect_mysql(&db).await;
    let sql = "WITH d AS (SELECT 0 n UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 \
               UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 \
               UNION ALL SELECT 8 UNION ALL SELECT 9) \
               SELECT a.n FROM d a, d b, d c, d e, d f LIMIT 25000";
    let res = conn
        .execute(ExecRequest {
            sql,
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
    let db = start_mysql().await;
    let mut conn = connect_mysql(&db).await;
    let cancel = conn.canceller();
    let task = tokio::spawn(async move {
        let out = conn
            .execute(req(
                "SELECT a FROM (SELECT 1 AS a UNION ALL SELECT 2) t WHERE SLEEP(30) = 0",
            ))
            .await;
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
    let db = start_mysql().await;
    let mut conn = connect_mysql(&db).await;
    conn.execute(req("CREATE TABLE items (id INT NOT NULL)"))
        .await
        .unwrap();
    assert_eq!(
        conn.apply_guard(true).await.unwrap(),
        GuardSupport::Enforced
    );
    let err = conn
        .execute(req("INSERT INTO items VALUES (1)"))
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
    conn.execute(req("INSERT INTO items VALUES (1)"))
        .await
        .unwrap();
    conn.close().await.unwrap();
}

#[tokio::test]
async fn mysql_self_signed_needs_explicit_insecure() {
    let db = start_mysql().await;
    let err = MySqlDriver
        .connect(
            &mysql_cfg(&db, TlsMode::VerifyFull).await,
            &Credentials::default(),
        )
        .await
        .err()
        .unwrap();
    assert!(
        matches!(err, DriverError::Tls(_))
            || matches!(&err, DriverError::Connect(m) if m.contains("certificate")),
        "{err:?}"
    );

    let mut conn = MySqlDriver
        .connect(
            &mysql_cfg(&db, TlsMode::InsecureSkipVerify).await,
            &Credentials::default(),
        )
        .await
        .unwrap();
    let res = conn.execute(req("SELECT 1")).await.unwrap();
    assert_eq!(res[0].rows, vec![vec![Value::Text("1".to_owned())]]);
    conn.close().await.unwrap();
}

#[tokio::test]
async fn introspect_lists_table() {
    let db = start_mysql().await;
    let mut conn = connect_mysql(&db).await;
    conn.execute(req(
        "CREATE TABLE widgets (id INT NOT NULL, label VARCHAR(64))",
    ))
    .await
    .unwrap();
    let tree = conn.introspect().await.unwrap();
    let schema = tree.schemas.iter().find(|s| s.name == "test").unwrap();
    let tbl = schema.tables.iter().find(|t| t.name == "widgets").unwrap();
    assert_eq!(tbl.kind, TableKind::Table);
    assert_eq!(tbl.columns.len(), 2);
    assert_eq!(tbl.columns[0].name, "id");
    assert!(!tbl.columns[0].nullable);
    assert_eq!(tbl.columns[1].name, "label");
    assert!(tbl.columns[1].nullable);
    conn.close().await.unwrap();
}
