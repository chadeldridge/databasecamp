//! Classification of SQL statements by access requirement.
#![cfg(feature = "sql")]

use datagear::StatementKind::{self, *};
use datagear::sql::classify_sql;
use datagear::sql::sqlparser::dialect::{
    BigQueryDialect, Dialect, MySqlDialect, PostgreSqlDialect,
};
use proptest::prelude::*;

const PG: &dyn Dialect = &PostgreSqlDialect {};
const MY: &dyn Dialect = &MySqlDialect {};
const BQ: &dyn Dialect = &BigQueryDialect {};

fn kinds(d: &dyn Dialect, sql: &str) -> Vec<StatementKind> {
    classify_sql(d, sql).into_iter().map(|c| c.kind).collect()
}

fn check(cases: &[(&dyn Dialect, &str, &[StatementKind])]) {
    for (d, sql, want) in cases {
        assert_eq!(kinds(*d, sql), *want, "{sql}");
    }
}

#[test]
fn reads() {
    check(&[
        (PG, "SELECT 1", &[Read]),
        (PG, "SELECT * FROM t FOR UPDATE", &[Read]),
        (PG, "EXPLAIN SELECT 1", &[Read]),
        (PG, "EXPLAIN DELETE FROM t", &[Read]),
        (PG, "COPY t TO STDOUT", &[Read]),
        (MY, "SHOW TABLES", &[Read]),
        (MY, "DESCRIBE t", &[Read]),
        (MY, "USE d", &[Read]),
        (BQ, "SELECT * FROM `p.d.t`", &[Read]),
        (PG, "SELECT 1 UNION SELECT 2", &[Read]),
    ]);
}

#[test]
fn data_writes() {
    check(&[
        (PG, "INSERT INTO t VALUES (1)", &[DataWrite]),
        (PG, "UPDATE t SET a=1", &[DataWrite]),
        (PG, "DELETE FROM t", &[DataWrite]),
        (PG, "COPY t FROM STDIN", &[DataWrite]),
        (PG, "EXPLAIN ANALYZE DELETE FROM t", &[DataWrite]),
        (PG, "EXPLAIN (ANALYZE) DELETE FROM t", &[DataWrite]),
        // sqlparser 0.64 parses `LOAD DATA` only for Hive, so MySQL fails closed.
        (MY, "LOAD DATA INFILE 'f' INTO TABLE t", &[Unknown]),
        (
            BQ,
            "MERGE d.t USING d.s ON t.id = s.id WHEN MATCHED THEN DELETE",
            &[DataWrite],
        ),
    ]);
}

#[test]
fn cte_with_delete_is_data_write() {
    check(&[
        (
            PG,
            "WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d",
            &[DataWrite],
        ),
        (
            PG,
            "WITH a AS (SELECT 1), b AS (WITH c AS (UPDATE t SET a=1 RETURNING a) SELECT * FROM c) \
             SELECT * FROM a UNION ALL SELECT * FROM b",
            &[DataWrite],
        ),
        (
            PG,
            "WITH d AS (INSERT INTO t VALUES (1) RETURNING *) SELECT 1",
            &[DataWrite],
        ),
        (
            PG,
            "COPY (WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d) TO STDOUT",
            &[DataWrite],
        ),
    ]);
}

#[test]
fn select_into_is_schema_change() {
    check(&[
        (PG, "SELECT * INTO t2 FROM t", &[SchemaChange]),
        (
            PG,
            "SELECT 1 UNION SELECT * INTO t2 FROM t",
            &[SchemaChange],
        ),
    ]);
}

#[test]
fn write_cte_with_select_into_is_unknown() {
    // DataWrite and SchemaChange are incomparable, so only Admin may run both.
    let sql = "WITH d AS (DELETE FROM t RETURNING *) SELECT * INTO t2 FROM d";
    check(&[(PG, sql, &[Unknown])]);
}

#[test]
fn schema_changes() {
    check(&[
        (PG, "CREATE TABLE t (a int)", &[SchemaChange]),
        (PG, "ALTER TABLE t ADD b int", &[SchemaChange]),
        (PG, "CREATE INDEX i ON t(a)", &[SchemaChange]),
        (PG, "GRANT SELECT ON t TO u", &[SchemaChange]),
        (PG, "REVOKE SELECT ON t FROM u", &[SchemaChange]),
        (PG, "COMMENT ON TABLE t IS 'x'", &[SchemaChange]),
        (PG, "CREATE ROLE r", &[SchemaChange]),
    ]);
}

#[test]
fn set_is_schema_change() {
    check(&[
        (
            PG,
            "SET default_transaction_read_only = off",
            &[SchemaChange],
        ),
        (
            PG,
            "SET SESSION CHARACTERISTICS AS TRANSACTION READ WRITE",
            &[SchemaChange],
        ),
        (PG, "RESET ALL", &[SchemaChange]),
        (MY, "SET GLOBAL max_connections = 10", &[SchemaChange]),
    ]);
}

#[test]
fn destructive() {
    check(&[
        (PG, "DROP TABLE t", &[Destructive]),
        (PG, "TRUNCATE t", &[Destructive]),
        (MY, "DROP DATABASE d", &[Destructive]),
    ]);
}

#[test]
fn transactions() {
    check(&[
        (
            PG,
            "BEGIN; UPDATE t SET a=1; COMMIT",
            &[TransactionControl, DataWrite, TransactionControl],
        ),
        (
            PG,
            "SAVEPOINT s; RELEASE SAVEPOINT s; ROLLBACK",
            &[TransactionControl; 3],
        ),
        (
            PG,
            "BEGIN ISOLATION LEVEL SERIALIZABLE",
            &[TransactionControl],
        ),
        (PG, "BEGIN READ ONLY", &[TransactionControl]),
        // READ WRITE lifts a read-only session default, like SET TRANSACTION.
        (PG, "BEGIN READ WRITE", &[SchemaChange]),
        (PG, "START TRANSACTION READ WRITE", &[SchemaChange]),
        (MY, "START TRANSACTION READ WRITE", &[SchemaChange]),
    ]);
}

#[test]
fn scripting_blocks_are_unknown() {
    check(&[
        (BQ, "BEGIN DELETE FROM t WHERE true; END", &[Unknown]),
        (BQ, "BEGIN DROP TABLE t; END;", &[Unknown]),
        (
            BQ,
            "BEGIN SELECT 1; EXCEPTION WHEN ERROR THEN DROP TABLE t; END",
            &[Unknown],
        ),
        // EXPLAIN does not run a block, but an unclassifiable inner statement
        // still fails closed.
        (BQ, "EXPLAIN BEGIN DROP TABLE t; END", &[Unknown]),
        (
            BQ,
            "BEGIN; SELECT 1; COMMIT",
            &[TransactionControl, Read, TransactionControl],
        ),
    ]);
}

#[test]
fn unknown_and_empty() {
    check(&[
        (PG, "SELEC 1", &[Unknown]),
        (PG, "SELECT 1; SELEC 2", &[Unknown]),
        (PG, "VACUUM t", &[Unknown]),
        (PG, "COPY t TO PROGRAM 'rm -rf /'", &[Unknown]),
        (PG, "COPY t FROM PROGRAM 'curl x'", &[Unknown]),
        (PG, "-- just a comment", &[]),
        (PG, "", &[]),
    ]);
    let bad = classify_sql(PG, "SELEC 1");
    assert_eq!((bad[0].index, bad[0].sql.as_str()), (0, "SELEC 1"));
}

#[test]
fn indices_follow_position() {
    let got = classify_sql(PG, "SELECT 1; SELECT 2");
    assert_eq!(got.iter().map(|c| c.index).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(got[1].sql, "SELECT 2");
}

proptest! {
    #[test]
    fn writes_in_scripting_blocks_never_pass_as_reads(
        stmt in prop::sample::select(vec![
            "DROP TABLE t",
            "DELETE FROM t WHERE true",
            "UPDATE t SET a = 1 WHERE true",
            "INSERT INTO t VALUES (1)",
            "TRUNCATE TABLE t",
        ]),
    ) {
        for c in classify_sql(BQ, &format!("BEGIN {stmt}; END")) {
            prop_assert!(!matches!(c.kind, Read | TransactionControl), "{:?}", c);
        }
    }

    #[test]
    fn never_panics(s in any::<String>()) {
        for (i, c) in classify_sql(PG, &s).into_iter().enumerate() {
            prop_assert_eq!(c.index, i);
        }
    }
}

#[test]
fn side_effecting_functions_are_unknown() {
    check(&[
        (
            PG,
            "SELECT set_config('default_transaction_read_only','off',false)",
            &[Unknown],
        ),
        (PG, "SELECT nextval('s')", &[Unknown]),
        (PG, "SELECT pg_terminate_backend(1)", &[Unknown]),
        (PG, "SELECT lo_import('/etc/passwd')", &[Unknown]),
        (PG, "SELECT * FROM dblink('x','y') AS t(a int)", &[Unknown]),
        (PG, "SELECT pg_advisory_lock(1)", &[Unknown]),
        (
            PG,
            "SELECT pg_catalog.set_config('a','b',false)",
            &[Unknown],
        ),
        (PG, "SELECT SET_CONFIG('a','b',false)", &[Unknown]),
        (PG, "SELECT pg_file_write('f','x',false)", &[Unknown]),
        (
            PG,
            "SELECT 1 FROM t WHERE a IN (SELECT setval('s', 1))",
            &[Unknown],
        ),
        (PG, "INSERT INTO t VALUES (nextval('s'))", &[Unknown]),
        (MY, "SELECT GET_LOCK('x', 1)", &[Unknown]),
        (MY, "SELECT release_all_locks()", &[Unknown]),
        // No false positives on ordinary functions and subqueries.
        (PG, "SELECT count(*) FROM t WHERE a IN (SELECT 1)", &[Read]),
        (PG, "SELECT * FROM generate_series(1, 3)", &[Read]),
        (PG, "SELECT * FROM nextval", &[Read]),
    ]);
}

#[test]
fn nested_writes_are_data_write() {
    let cte = "(WITH d AS (DELETE FROM t RETURNING *) SELECT * FROM d)";
    check(&[
        (PG, &format!("SELECT * FROM {cte} x"), &[DataWrite]),
        (PG, &format!("SELECT {cte}"), &[DataWrite]),
        (
            PG,
            &format!("SELECT 1 FROM t WHERE a IN {cte}"),
            &[DataWrite],
        ),
        (PG, &format!("SELECT 1 WHERE EXISTS {cte}"), &[DataWrite]),
        (
            PG,
            &format!("SELECT 1 UNION SELECT * FROM {cte} x"),
            &[DataWrite],
        ),
        (
            PG,
            &format!("UPDATE t SET a = 1 WHERE a IN {cte}"),
            &[DataWrite],
        ),
        (
            PG,
            &format!("CREATE TABLE t2 AS SELECT * FROM {cte} x"),
            &[Unknown],
        ),
    ]);
}

#[test]
fn copy_to_file_is_unknown() {
    check(&[
        (PG, "COPY t TO '/tmp/x'", &[Unknown]),
        (PG, "COPY (SELECT 1) TO '/tmp/x'", &[Unknown]),
        (PG, "COPY t TO STDOUT", &[Read]),
    ]);
}
