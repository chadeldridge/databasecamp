//! Classification of SQL statements by access requirement.
#![cfg(feature = "sql")]

use datagear::StatementKind::{self, *};
use datagear::sql::classify_sql;
use datagear::sql::sqlparser::dialect::{
    BigQueryDialect, Dialect, MsSqlDialect, MySqlDialect, PostgreSqlDialect,
};
use proptest::prelude::*;

const PG: &(dyn Dialect + Sync) = &PostgreSqlDialect {};
const MY: &(dyn Dialect + Sync) = &MySqlDialect {};
const BQ: &(dyn Dialect + Sync) = &BigQueryDialect {};
const MS: &(dyn Dialect + Sync) = &MsSqlDialect {};

fn kinds(d: &(dyn Dialect + Sync), sql: &str) -> Vec<StatementKind> {
    classify_sql(d, sql).into_iter().map(|c| c.kind).collect()
}

fn check(cases: &[(&(dyn Dialect + Sync), &str, &[StatementKind])]) {
    for (d, sql, want) in cases {
        assert_eq!(kinds(*d, sql), *want, "{sql}");
    }
}

#[test]
fn reads() {
    check(&[
        (PG, "SELECT 1", &[Read]),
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

#[test]
fn routines() {
    check(&[
        // A trigger runs code the classifier cannot see.
        (
            PG,
            "CREATE TRIGGER tr AFTER INSERT ON t FOR EACH ROW EXECUTE FUNCTION f()",
            &[Unknown],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1'",
            &[SchemaChange],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS int LANGUAGE SQL AS $$ SELECT 1 $$",
            &[SchemaChange],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS void LANGUAGE sql AS 'DELETE FROM t'",
            &[Unknown],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS void LANGUAGE sql AS 'SELECT 1; DROP TABLE t'",
            &[Unknown],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT nextval(''s'')'",
            &[Unknown],
        ),
        // The body is not SQL.
        (
            PG,
            "CREATE FUNCTION f() RETURNS int LANGUAGE plpgsql AS $$ BEGIN RETURN 1; END $$",
            &[Unknown],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS void LANGUAGE sql AS ''",
            &[Unknown],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS void LANGUAGE sql AS 'SELEC 1'",
            &[Unknown],
        ),
        // A body that defines another routine still has its body checked, to
        // a fixed depth.
        (
            PG,
            "CREATE FUNCTION f() RETURNS void LANGUAGE sql AS \
             $a$ CREATE FUNCTION g() RETURNS void LANGUAGE sql AS 'DELETE FROM t' $a$",
            &[Unknown],
        ),
        (
            BQ,
            "CREATE FUNCTION d.f(x INT64) RETURNS INT64 AS (x * 2)",
            &[SchemaChange],
        ),
        (
            BQ,
            "CREATE FUNCTION d.f(x INT64) RETURNS INT64 AS ((SELECT nextval('s')))",
            &[Unknown],
        ),
        (
            BQ,
            "CREATE FUNCTION d.f() RETURNS STRING LANGUAGE js AS \"return 'x';\"",
            &[Unknown],
        ),
        (
            MS,
            "CREATE PROCEDURE p AS BEGIN SELECT 1; END",
            &[SchemaChange],
        ),
        (
            MS,
            "CREATE PROCEDURE p AS BEGIN DELETE FROM t; END",
            &[Unknown],
        ),
        (PG, "ALTER FUNCTION f() RENAME TO g", &[SchemaChange]),
        (PG, "DROP FUNCTION f", &[Destructive]),
        (PG, "DROP PROCEDURE p", &[Destructive]),
    ]);
}

/// A function whose body is `EXPLAIN CREATE FUNCTION ...`, `levels` routine
/// bodies deep. Plain `EXPLAIN` only reads, so only the depth cap applies.
fn nested_routines(levels: usize) -> String {
    let mut body = "SELECT 1".to_owned();
    for l in 1..levels {
        body = format!(
            "EXPLAIN CREATE FUNCTION f{l}() RETURNS int LANGUAGE sql AS $b{l}$ {body} $b{l}$"
        );
    }
    format!("CREATE FUNCTION f() RETURNS int LANGUAGE sql AS $b$ {body} $b$")
}

#[test]
fn routine_body_forms() {
    check(&[
        (
            PG,
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC SELECT 1; END",
            &[SchemaChange],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS void LANGUAGE sql BEGIN ATOMIC DELETE FROM t; END",
            &[Unknown],
        ),
        // No LANGUAGE: the string body is still checked.
        (
            PG,
            "CREATE FUNCTION f() RETURNS void AS 'DELETE FROM t'",
            &[Unknown],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS text LANGUAGE sql \
             AS 'SELECT set_config(''a'', ''b'', false)'",
            &[Unknown],
        ),
        (
            PG,
            "CREATE PROCEDURE p() LANGUAGE sql AS $$DELETE FROM t$$",
            &[Unknown],
        ),
        (
            MY,
            "CREATE PROCEDURE p() BEGIN DELETE FROM t; END",
            &[Unknown],
        ),
        (
            MY,
            "CREATE TRIGGER tr BEFORE INSERT ON t FOR EACH ROW SET NEW.a = 1",
            &[Unknown],
        ),
    ]);
}

#[test]
fn routine_body_recursion_is_capped() {
    check(&[
        (PG, &nested_routines(1), &[SchemaChange]),
        (PG, &nested_routines(4), &[SchemaChange]),
        (PG, &nested_routines(5), &[Unknown]),
        (PG, &nested_routines(8), &[Unknown]),
    ]);
}

#[test]
fn deep_nesting_is_unknown_not_a_crash() {
    let parens = format!("SELECT {}1{}", "(".repeat(5000), ")".repeat(5000));
    check(&[(PG, &parens, &[Unknown])]);
    let explains = format!("{}SELECT 1", "EXPLAIN ".repeat(200));
    check(&[(PG, &explains, &[Unknown])]);
    let options = format!("{}SELECT 1", "EXPLAIN (ANALYZE) ".repeat(200));
    check(&[(PG, &options, &[Unknown])]);
    let describes = format!("{}t", "DESC FORMAT=JSON ".repeat(200));
    check(&[(MY, &describes, &[Unknown])]);
    // Parentheses inside literals and comments are not nesting.
    let literal = format!("SELECT '{}' /* {} */", "(".repeat(5000), "(".repeat(5000));
    check(&[(PG, &literal, &[Read])]);
    // `DESC` in an ordinary `ORDER BY` is not an `EXPLAIN` chain.
    let cols: Vec<String> = (0..40).map(|i| format!("c{i} DESC")).collect();
    let order = format!("EXPLAIN SELECT a FROM t ORDER BY {}", cols.join(", "));
    check(&[(PG, &order, &[Read])]);
}

#[test]
fn deep_statement_nesting_is_unknown_not_a_crash() {
    let ifs = format!("{}SELECT 1", "IF 1=1 ".repeat(200));
    let atomic = format!(
        "{}SELECT 1;{}",
        "CREATE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC ".repeat(100),
        " END;".repeat(100)
    );
    let blocks = format!("{}SELECT 1; {}", "BEGIN ".repeat(200), "END ".repeat(200));
    let prepares = format!("{}SELECT 1", "PREPARE p AS ".repeat(200));
    let procs = format!(
        "{}SELECT 1; {}",
        "CREATE PROCEDURE p AS BEGIN ".repeat(200),
        "END ".repeat(200)
    );
    check(&[
        (MS, &ifs, &[Unknown]),
        (PG, &atomic, &[Unknown]),
        (BQ, &blocks, &[Unknown]),
        (PG, &prepares, &[Unknown]),
        (MS, &procs, &[Unknown]),
    ]);
}

#[test]
fn long_flat_expression_is_not_a_crash() {
    let sum = format!("SELECT 1{}", " + 1".repeat(200_000));
    check(&[(PG, &sum, &[Read])]);
}

#[test]
fn locking_reads_and_sequences() {
    check(&[
        (PG, "SELECT * FROM t FOR UPDATE", &[DataWrite]),
        (PG, "SELECT * FROM t FOR SHARE", &[DataWrite]),
        (MY, "SELECT * FROM t FOR UPDATE", &[DataWrite]),
        (MY, "SELECT * FROM t FOR SHARE", &[DataWrite]),
        (MY, "SELECT * FROM t FOR UPDATE SKIP LOCKED", &[DataWrite]),
        (
            PG,
            "WITH x AS (SELECT * FROM t FOR UPDATE) SELECT * FROM x",
            &[DataWrite],
        ),
        (
            PG,
            "SELECT * FROM (SELECT * FROM t FOR UPDATE) s",
            &[DataWrite],
        ),
        (
            PG,
            "SELECT * FROM t WHERE id IN (SELECT id FROM u FOR UPDATE)",
            &[DataWrite],
        ),
        (PG, "EXPLAIN SELECT * FROM t FOR UPDATE", &[Read]),
        (
            PG,
            "EXPLAIN ANALYZE SELECT * FROM t FOR UPDATE",
            &[DataWrite],
        ),
        // R1: not parsed by sqlparser 0.64, so they fail closed.
        (PG, "SELECT * FROM t FOR KEY SHARE", &[Unknown]),
        (PG, "SELECT * FROM t FOR NO KEY UPDATE", &[Unknown]),
        (MY, "SELECT * FROM t LOCK IN SHARE MODE", &[Unknown]),
        (PG, "SELECT nextval('s')", &[DataWrite]),
        (PG, "SELECT setval('s', 42)", &[DataWrite]),
        (
            PG,
            "SELECT pg_catalog.setval('t_id_seq', 42, true)",
            &[DataWrite],
        ),
        (PG, "SELECT * FROM nextval('s')", &[DataWrite]),
        (PG, "INSERT INTO t VALUES (nextval('s'))", &[DataWrite]),
        (
            PG,
            "CREATE TABLE t (id int DEFAULT nextval('s'))",
            &[SchemaChange],
        ),
        (
            PG,
            "ALTER TABLE ONLY t ALTER COLUMN id SET DEFAULT nextval('t_id_seq'::regclass)",
            &[SchemaChange],
        ),
        (
            PG,
            "CREATE TABLE t (id int DEFAULT coalesce(nextval('s'), 0))",
            &[SchemaChange],
        ),
        // Postgres evaluates volatile defaults for every existing row on ADD COLUMN (rewriting the table and advancing the sequence), so ADD COLUMN ... DEFAULT nextval(...) is SchemaChange + DataWrite -> Unknown.
        (
            PG,
            "ALTER TABLE t ADD COLUMN id int DEFAULT nextval('s')",
            &[Unknown],
        ),
        // R2 and decision 26: only nextval in a stored default is exempt.
        (
            PG,
            "CREATE TABLE t (id int DEFAULT setval('s', 1))",
            &[Unknown],
        ),
        (
            PG,
            "CREATE TABLE t (id int DEFAULT set_config('a', 'b', false))",
            &[Unknown],
        ),
        (
            PG,
            "CREATE TABLE t2 AS SELECT nextval('s') AS id",
            &[Unknown],
        ),
        // Unchanged.
        (PG, "SELECT pg_advisory_lock(1)", &[Unknown]),
        (PG, "SELECT * FROM nextval", &[Read]),
        (
            PG,
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT nextval(''s'')'",
            &[Unknown],
        ),
        (
            PG,
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1 FROM t FOR UPDATE'",
            &[Unknown],
        ),
    ]);
}
