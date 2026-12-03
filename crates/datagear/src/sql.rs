//! Classifies SQL statements with [`sqlparser`].
//!
//! Classification fails closed: anything that does not parse, or that this
//! module does not recognise, is [`StatementKind::Unknown`].

pub use sqlparser;

use sqlparser::ast::{
    CopySource, CopyTarget, Query, SetExpr, Statement, TransactionAccessMode, TransactionMode,
};
use sqlparser::dialect::Dialect;
use sqlparser::parser::Parser;

use crate::{Classified, StatementKind};

/// Parses `script` with `dialect` and classifies each statement.
///
/// Each [`Classified::sql`] is the statement re-rendered from its parse tree,
/// so it is normalised rather than the exact source text. If the script does
/// not parse, the whole script is returned as a single `Unknown` statement.
/// A script that is empty or holds only comments yields no statements.
#[must_use]
pub fn classify_sql(dialect: &dyn Dialect, script: &str) -> Vec<Classified> {
    match Parser::parse_sql(dialect, script) {
        Ok(stmts) => stmts
            .iter()
            .enumerate()
            .map(|(index, s)| Classified {
                index,
                kind: kind_of(s),
                sql: s.to_string(),
            })
            .collect(),
        Err(_) => vec![Classified {
            index: 0,
            kind: StatementKind::Unknown,
            sql: script.to_owned(),
        }],
    }
}

/// Classifies a single parsed statement.
#[must_use]
pub fn kind_of(stmt: &Statement) -> StatementKind {
    use StatementKind::{DataWrite, Destructive, Read, SchemaChange, TransactionControl, Unknown};
    match stmt {
        // `COPY ... TO/FROM PROGRAM` runs a shell command on the server.
        Statement::Copy {
            target: CopyTarget::Program { .. },
            ..
        } => Unknown,
        Statement::Query(q)
        | Statement::Copy {
            to: true,
            source: CopySource::Query(q),
            ..
        } => query_kind(q),
        Statement::Copy { to: false, .. } => DataWrite,
        // sqlparser parses `DESCRIBE`/`DESC <table>` as `ExplainTable`.
        Statement::Copy { .. } | Statement::ExplainTable { .. } => Read,
        // `EXPLAIN ANALYZE` executes the statement; Postgres also accepts the
        // option form `EXPLAIN (ANALYZE) ...`, which sqlparser keeps in `options`.
        Statement::Explain {
            analyze,
            options,
            statement,
            ..
        } => {
            let analyze_opt = options
                .iter()
                .flatten()
                .any(|o| o.name.value.eq_ignore_ascii_case("analyze"));
            // Plain `EXPLAIN` only plans, but an inner statement this module
            // cannot classify (such as a scripting block) still fails closed.
            match kind_of(statement) {
                inner if *analyze || analyze_opt => inner,
                Unknown => Unknown,
                _ => Read,
            }
        }
        // BigQuery and Snowflake parse a scripting block (`BEGIN <stmts>; END`,
        // optionally with `EXCEPTION WHEN ...`) as `StartTransaction` carrying
        // the nested statements, which then run. Fail closed rather than let
        // a block pass as transaction control.
        Statement::StartTransaction {
            statements,
            exception,
            ..
        } if !statements.is_empty() || exception.is_some() => Unknown,
        // `BEGIN`/`START TRANSACTION READ WRITE` lifts a read-only session
        // default for that transaction, like `SET TRANSACTION READ WRITE`.
        // Only `StartTransaction` carries modes; `Commit`/`Rollback` do not.
        Statement::StartTransaction { modes, .. }
            if modes.contains(&TransactionMode::AccessMode(
                TransactionAccessMode::ReadWrite,
            )) =>
        {
            SchemaChange
        }
        s if is_data_write(s) => DataWrite,
        s if is_schema_change(s) => SchemaChange,
        s if is_destructive(s) => Destructive,
        s if is_transaction_control(s) => TransactionControl,
        s if is_show(s) => Read,
        // Fail closed: anything not listed, including variants added by a
        // future sqlparser release, needs `Admin`.
        _ => Unknown,
    }
}

fn is_data_write(s: &Statement) -> bool {
    // MySQL/Hive `LOAD DATA` is `Statement::LoadData`.
    matches!(
        s,
        Statement::Insert(_)
            | Statement::Update(_)
            | Statement::Delete(_)
            | Statement::Merge(_)
            | Statement::LoadData { .. }
    )
}

fn is_schema_change(s: &Statement) -> bool {
    // Role and user statements: `CreateRole`, `AlterRole`, `CreateUser`,
    // `AlterUser`, `GrantRole`, `RevokeRole`; `DENY` is `Deny`. Every `SET`
    // form is `Statement::Set(..)`.
    matches!(
        s,
        Statement::CreateView(_)
            | Statement::CreateTable(_)
            | Statement::CreateVirtualTable { .. }
            | Statement::CreateIndex(_)
            | Statement::CreateRole(_)
            | Statement::CreateSecret { .. }
            | Statement::CreateServer(_)
            | Statement::CreateForeignTable(_)
            | Statement::CreateForeignDataWrapper(_)
            | Statement::CreateUserMapping(_)
            | Statement::CreatePolicy(_)
            | Statement::CreateRule(_)
            | Statement::CreateConnector(_)
            | Statement::CreateOperator(_)
            | Statement::CreateOperatorFamily(_)
            | Statement::CreateOperatorClass(_)
            | Statement::CreateTextSearch(_)
            | Statement::CreateAggregate(_)
            | Statement::CreateExtension(_)
            | Statement::CreateCollation(_)
            | Statement::CreateSchema { .. }
            | Statement::CreateDatabase { .. }
            | Statement::CreateFunction(_)
            | Statement::CreateTrigger(_)
            | Statement::CreateProcedure { .. }
            | Statement::CreateMacro { .. }
            | Statement::CreateStage { .. }
            | Statement::CreateFileFormat { .. }
            | Statement::CreateWarehouse { .. }
            | Statement::CreateSequence { .. }
            | Statement::CreateDomain(_)
            | Statement::CreateType { .. }
            | Statement::CreateUser(_)
            | Statement::AlterTable(_)
            | Statement::AlterSchema(_)
            | Statement::AlterIndex { .. }
            | Statement::AlterView { .. }
            | Statement::AlterFunction(_)
            | Statement::AlterType(_)
            | Statement::AlterCollation(_)
            | Statement::AlterOperator(_)
            | Statement::AlterOperatorFamily(_)
            | Statement::AlterOperatorClass(_)
            | Statement::AlterTextSearch(_)
            | Statement::AlterRole { .. }
            | Statement::AlterPolicy(_)
            | Statement::AlterTrigger(_)
            | Statement::AlterConnector { .. }
            | Statement::AlterSession { .. }
            | Statement::AlterUser(_)
            | Statement::AlterDefaultPrivileges(_)
            | Statement::Comment { .. }
            | Statement::Grant(_)
            | Statement::GrantRole(_)
            | Statement::Deny(_)
            | Statement::Revoke(_)
            | Statement::RevokeRole(_)
            | Statement::Set(_)
            | Statement::Reset(_)
    )
}

fn is_destructive(s: &Statement) -> bool {
    matches!(
        s,
        Statement::Drop { .. }
            | Statement::DropFunction(_)
            | Statement::DropDomain(_)
            | Statement::DropProcedure { .. }
            | Statement::DropSecret { .. }
            | Statement::DropPolicy(_)
            | Statement::DropRule(_)
            | Statement::DropConnector { .. }
            | Statement::DropExtension(_)
            | Statement::DropOperator(_)
            | Statement::DropOperatorFamily(_)
            | Statement::DropOperatorClass(_)
            | Statement::DropTrigger(_)
            | Statement::Truncate(_)
    )
}

fn is_transaction_control(s: &Statement) -> bool {
    // `BEGIN`/`START TRANSACTION` is `StartTransaction`.
    matches!(
        s,
        Statement::StartTransaction { .. }
            | Statement::Commit { .. }
            | Statement::Rollback { .. }
            | Statement::Savepoint { .. }
            | Statement::ReleaseSavepoint { .. }
    )
}

fn is_show(s: &Statement) -> bool {
    matches!(
        s,
        Statement::ShowFunctions { .. }
            | Statement::ShowVariable { .. }
            | Statement::ShowStatus { .. }
            | Statement::ShowVariables { .. }
            | Statement::ShowCreate { .. }
            | Statement::ShowColumns { .. }
            | Statement::ShowCatalogs { .. }
            | Statement::ShowDatabases { .. }
            | Statement::ShowProcessList { .. }
            | Statement::ShowSchemas { .. }
            | Statement::ShowCharset(_)
            | Statement::ShowObjects(_)
            | Statement::ShowTables { .. }
            | Statement::ShowViews { .. }
            | Statement::ShowCollation { .. }
            | Statement::Use(_)
    )
}

/// What a query does once its CTEs and set operations are taken into account.
#[derive(Default)]
struct Effects {
    /// A data-modifying statement appears in the body or a CTE.
    writes: bool,
    /// A `SELECT ... INTO` creates a table.
    creates: bool,
}

fn query_kind(q: &Query) -> StatementKind {
    let mut fx = Effects::default();
    scan_query(q, &mut fx);
    match (fx.writes, fx.creates) {
        (false, false) => StatementKind::Read,
        (true, false) => StatementKind::DataWrite,
        (false, true) => StatementKind::SchemaChange,
        // `DataWrite` and `SchemaChange` are incomparable (`Edit` permits one,
        // `Manage` the other), so a query doing both fails closed to `Unknown`.
        (true, true) => StatementKind::Unknown,
    }
}

fn scan_query(q: &Query, fx: &mut Effects) {
    for cte in q.with.iter().flat_map(|w| &w.cte_tables) {
        scan_query(&cte.query, fx);
    }
    scan_set_expr(&q.body, fx);
}

fn scan_set_expr(e: &SetExpr, fx: &mut Effects) {
    // Exhaustive on purpose: a new `SetExpr` variant must be reviewed here.
    match e {
        SetExpr::Select(s) => fx.creates |= s.into.is_some(),
        SetExpr::Query(q) => scan_query(q, fx),
        SetExpr::SetOperation { left, right, .. } => {
            scan_set_expr(left, fx);
            scan_set_expr(right, fx);
        }
        SetExpr::Insert(_) | SetExpr::Update(_) | SetExpr::Delete(_) | SetExpr::Merge(_) => {
            fx.writes = true;
        }
        SetExpr::Values(_) | SetExpr::Table(_) => {}
    }
}
