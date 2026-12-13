//! Classifies SQL statements and splits statement byte spans with [`sqlparser`].
//!
//! Classification fails closed: anything that does not parse, or that this
//! module does not recognise, is [`StatementKind::Unknown`]. Statement byte
//! spans for editor execution are produced by [`split_spans`].

pub use sqlparser;

mod dialects;
mod effects;
pub mod spans;

pub use dialects::SqlDialect;
pub use spans::{StatementSpan, split_spans};

use sqlparser::ast::{
    CopyTarget, CreateFunction, CreateFunctionBody, CreateProcedureBody, Expr, Ident, Statement,
    TransactionAccessMode, TransactionMode,
};
use sqlparser::dialect::{Dialect, GenericDialect};
use sqlparser::keywords::Keyword;
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::{Token, Tokenizer};

use crate::{Classified, StatementKind};

/// Parses `script` with `dialect` and classifies each statement.
///
/// Each [`Classified::sql`] is the statement re-rendered from its parse tree,
/// so it is normalised rather than the exact source text. If the script does
/// not parse, the whole script is returned as a single `Unknown` statement.
/// A script that is empty or holds only comments yields no statements.
///
/// Parsing and classification run on a scoped thread with a 64 MiB stack,
/// since sqlparser's stack frames are large enough in debug builds to
/// overflow a default 2 MiB thread stack before its recursion limit is
/// reached. If that thread cannot be spawned or panics,
/// the whole script is `Unknown`.
#[must_use]
pub fn classify_sql(dialect: &(dyn Dialect + Sync), script: &str) -> Vec<Classified> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("dbc-classify".to_owned())
            .stack_size(PARSE_STACK)
            .spawn_scoped(scope, || classify_here(dialect, script))
            .ok()
            .and_then(|handle| handle.join().ok())
    })
    .unwrap_or_else(|| unparsed(script))
}

/// Stack size for the parsing thread. Address space is reserved lazily, so
/// this only costs the pages a deep parse actually touches.
const PARSE_STACK: usize = 64 * 1024 * 1024;

/// [`classify_sql`] on the current thread. The parse tree is also dropped
/// here, since dropping a deep tree recurses too.
fn classify_here(dialect: &dyn Dialect, script: &str) -> Vec<Classified> {
    let ctx = Ctx { dialect, depth: 0 };
    match parse(dialect, script) {
        Ok(stmts) => stmts
            .iter()
            .enumerate()
            .map(|(index, s)| Classified {
                index,
                kind: ctx.kind_of(s),
                sql: s.to_string(),
            })
            .collect(),
        Err(_) => unparsed(script),
    }
}

/// The whole script as one `Unknown` statement.
fn unparsed(script: &str) -> Vec<Classified> {
    vec![Classified {
        index: 0,
        kind: StatementKind::Unknown,
        sql: script.to_owned(),
    }]
}

/// Parser recursion limit; deeper input fails to parse, so is `Unknown`.
const RECURSION_LIMIT: usize = 64;

/// How many routine bodies deep classification follows before failing closed.
const MAX_ROUTINE_DEPTH: usize = 4;

/// Deepest parenthesis nesting [`too_deep`] lets through to the parser.
const MAX_NESTING: usize = 256;

/// Longest run of `EXPLAIN`/`DESCRIBE`/`DESC` keywords [`too_deep`] lets
/// through. sqlparser parses the statement after each one recursively without
/// counting it against the recursion limit, and a debug build overflows a
/// 2 MiB thread stack at around 27 levels. It rejects a nested `EXPLAIN` in
/// any case, so a low limit loses nothing.
const MAX_EXPLAIN_CHAIN: usize = 8;

/// Parses `sql` with the recursion limit this module uses everywhere, first
/// rejecting input nested deeply enough to overflow the parser's stack.
fn parse(dialect: &dyn Dialect, sql: &str) -> Result<Vec<Statement>, ParserError> {
    if too_deep(dialect, sql)? {
        return Err(ParserError::RecursionLimitExceeded);
    }
    Parser::new(dialect)
        .with_recursion_limit(RECURSION_LIMIT)
        .try_with_sql(sql)?
        .parse_statements()
}

/// Whether `sql` nests parentheses deeper than [`MAX_NESTING`] or chains more
/// than [`MAX_EXPLAIN_CHAIN`] `EXPLAIN`-like keywords.
///
/// Works on tokens, so literals and comments do not count. A chain is the
/// keywords at parenthesis depth 0 between two top-level `,` or `;` tokens;
/// an `EXPLAIN` chain holds only option words, `=` and parenthesised option
/// lists between its keywords, while `ORDER BY a DESC, b DESC` is broken up
/// by its commas.
fn too_deep(dialect: &dyn Dialect, sql: &str) -> Result<bool, ParserError> {
    let tokens = Tokenizer::new(dialect, sql).tokenize()?;
    let mut depth = 0usize;
    let mut chain = 0usize;
    for t in &tokens {
        match t {
            Token::LParen => {
                depth += 1;
                if depth > MAX_NESTING {
                    return Ok(true);
                }
            }
            Token::RParen => depth = depth.saturating_sub(1),
            Token::Comma | Token::SemiColon if depth == 0 => chain = 0,
            Token::Word(w)
                if depth == 0
                    && w.quote_style.is_none()
                    && matches!(
                        w.keyword,
                        Keyword::EXPLAIN | Keyword::DESCRIBE | Keyword::DESC
                    ) =>
            {
                chain += 1;
                if chain > MAX_EXPLAIN_CHAIN {
                    return Ok(true);
                }
            }
            _ => {}
        }
    }
    Ok(false)
}

/// Classifies a single parsed statement.
///
/// The statement's own variant gives a base kind, which is then joined with
/// what a walk of its nested queries and expressions finds: a call to a
/// function with side effects makes it `Unknown`, and a nested data-modifying
/// query or `SELECT ... INTO` adds `DataWrite` or `SchemaChange`.
///
/// A routine body given as a string is parsed with [`GenericDialect`];
/// [`classify_sql`] uses the script's own dialect instead. Unlike
/// [`classify_sql`], this runs on the caller's thread and stack.
#[must_use]
pub fn kind_of(stmt: &Statement) -> StatementKind {
    Ctx {
        dialect: &GenericDialect {},
        depth: 0,
    }
    .kind_of(stmt)
}

/// What classification needs beyond the statement itself.
#[derive(Clone, Copy)]
struct Ctx<'a> {
    /// Dialect that parses routine bodies given as strings.
    dialect: &'a dyn Dialect,
    /// Routine bodies entered so far.
    depth: usize,
}

impl Ctx<'_> {
    fn kind_of(self, stmt: &Statement) -> StatementKind {
        match stmt {
            // A trigger runs code the classifier cannot see.
            Statement::CreateTrigger(_) => return StatementKind::Unknown,
            Statement::CreateFunction(f) => return self.function_kind(stmt, f),
            Statement::CreateProcedure { language, body, .. } => {
                return self.procedure_kind(stmt, language.as_ref(), body);
            }
            _ => {}
        }
        let base = base_kind(self, stmt);
        // `EXPLAIN` classifies its inner statement itself, since plain
        // `EXPLAIN` runs nothing; `Unknown` cannot get any stricter.
        if base == StatementKind::Unknown || matches!(stmt, Statement::Explain { .. }) {
            return base;
        }
        let fx = effects::statement_effects(stmt);
        if fx.side_effect_call {
            return StatementKind::Unknown;
        }
        let nested = match (fx.writes || fx.locks || fx.sequence_call, fx.creates) {
            (false, false) => StatementKind::Read,
            (true, false) => StatementKind::DataWrite,
            (false, true) => StatementKind::SchemaChange,
            // `DataWrite` and `SchemaChange` are incomparable (`Edit` permits
            // one, `Manage` the other), so doing both fails closed to `Unknown`.
            (true, true) => StatementKind::Unknown,
        };
        match (base, nested) {
            (k, StatementKind::Read) | (StatementKind::Read, k) => k,
            (a, b) if a == b => a,
            _ => StatementKind::Unknown,
        }
    }

    /// `CREATE FUNCTION`: `SchemaChange` if its body only reads, else
    /// `Unknown`, since calling the function later runs the body.
    fn function_kind(self, stmt: &Statement, f: &CreateFunction) -> StatementKind {
        // A Hive `USING JAR` or BigQuery remote function runs external code.
        if !is_sql_language(f.language.as_ref())
            || f.using.is_some()
            || f.remote_connection.is_some()
            || !only_reads(stmt)
        {
            return StatementKind::Unknown;
        }
        let reads = match &f.function_body {
            // A link symbol names a function in a shared library.
            Some(CreateFunctionBody::AsBeforeOptions {
                link_symbol: Some(_),
                ..
            })
            | None => false,
            Some(
                CreateFunctionBody::AsBeforeOptions { body: e, .. }
                | CreateFunctionBody::AsAfterOptions(e)
                | CreateFunctionBody::Return(e)
                | CreateFunctionBody::AsReturnExpr(e),
            ) => self.expr_body_reads(e),
            Some(CreateFunctionBody::AsBeginEnd(b) | CreateFunctionBody::BeginAtomic(b)) => {
                self.body_reads(&b.statements)
            }
            // Already walked by `only_reads`.
            Some(CreateFunctionBody::AsReturnSelect(_)) => true,
        };
        if reads {
            StatementKind::SchemaChange
        } else {
            StatementKind::Unknown
        }
    }

    /// `CREATE PROCEDURE`: as [`Self::function_kind`], for a statement-list body.
    fn procedure_kind(
        self,
        stmt: &Statement,
        language: Option<&Ident>,
        body: &CreateProcedureBody,
    ) -> StatementKind {
        let statements = match body {
            CreateProcedureBody::As(c) => c.statements(),
            CreateProcedureBody::BeginAtomic(b) => &b.statements,
        };
        if is_sql_language(language) && only_reads(stmt) && self.body_reads(statements) {
            StatementKind::SchemaChange
        } else {
            StatementKind::Unknown
        }
    }

    /// Whether an expression body only reads. A string literal is SQL source
    /// and is parsed; any other expression was already walked by `only_reads`.
    fn expr_body_reads(self, e: &Expr) -> bool {
        let Expr::Value(v) = e else {
            return true;
        };
        let Some(src) = v.value.clone().into_string() else {
            return true;
        };
        parse(self.dialect, &src).is_ok_and(|stmts| self.body_reads(&stmts))
    }

    /// Whether a routine body holds at least one statement and every one of
    /// them classifies `Read`, within [`MAX_ROUTINE_DEPTH`].
    fn body_reads(self, stmts: &[Statement]) -> bool {
        let inner = Ctx {
            depth: self.depth + 1,
            ..self
        };
        inner.depth <= MAX_ROUTINE_DEPTH
            && !stmts.is_empty()
            && stmts
                .iter()
                .all(|s| inner.kind_of(s) == StatementKind::Read)
    }
}

/// The kind a statement's variant implies, before its nested effects.
fn base_kind(ctx: Ctx<'_>, stmt: &Statement) -> StatementKind {
    use StatementKind::{DataWrite, Destructive, Read, SchemaChange, TransactionControl, Unknown};
    match stmt {
        // `COPY ... TO/FROM PROGRAM` runs a shell command on the server, and
        // `COPY ... TO '<file>'` writes a file on it.
        Statement::Copy {
            target: CopyTarget::Program { .. },
            ..
        }
        | Statement::Copy {
            to: true,
            target: CopyTarget::File { .. },
            ..
        } => Unknown,
        Statement::Copy { to: false, .. } => DataWrite,
        // A query's writes and `SELECT ... INTO`, including those in
        // `COPY (<query>) TO`, are found by the walk. sqlparser parses
        // `DESCRIBE`/`DESC <table>` as `ExplainTable`.
        Statement::Query(_) | Statement::Copy { .. } | Statement::ExplainTable { .. } => Read,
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
            match ctx.kind_of(statement) {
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

/// Whether a routine's `LANGUAGE`, if given, is SQL.
fn is_sql_language(language: Option<&Ident>) -> bool {
    language.is_none_or(|l| l.value.eq_ignore_ascii_case("sql"))
}

/// Whether the effects walk finds nothing but reads in `stmt`.
fn only_reads(stmt: &Statement) -> bool {
    let fx = effects::statement_effects(stmt);
    !(fx.side_effect_call || fx.writes || fx.creates || fx.locks || fx.sequence_call)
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
    // form is `Statement::Set(..)`. `CREATE FUNCTION`, `PROCEDURE` and
    // `TRIGGER` are classified by `Ctx::kind_of` before this is reached.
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
