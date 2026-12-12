//! Side effects found anywhere inside a parsed statement.
//!
//! The walk uses sqlparser's [`Visit`] so that every nested query and
//! expression is reached: derived tables, scalar and `IN`/`EXISTS`
//! subqueries, CTEs, set operations, function arguments and lateral joins.

use core::ops::ControlFlow;

use sqlparser::ast::{
    AlterColumnOperation, AlterTable, AlterTableOperation, ColumnOption, CreateTable, Expr,
    ObjectName, ObjectNamePart, Query, Select, SetExpr, Statement, TableFactor, Visit, Visitor,
};

/// What a statement does beyond what its own variant says.
#[derive(Default)]
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct Effects {
    /// A data-modifying statement appears as a query body or CTE.
    pub(crate) writes: bool,
    /// A `SELECT ... INTO` creates a table.
    pub(crate) creates: bool,
    /// A function with side effects is called (see [`is_side_effecting`]).
    pub(crate) side_effect_call: bool,
    /// A query carries a row-locking clause (`FOR UPDATE`, `FOR SHARE`, ...).
    pub(crate) locks: bool,
    /// A sequence-mutating function (`nextval` outside a stored default, or `setval`) is called.
    pub(crate) sequence_call: bool,
}

/// Walks every query, expression and table factor in `stmt`.
pub(crate) fn statement_effects(stmt: &Statement) -> Effects {
    let mut visitor = EffectsVisitor {
        fx: Effects::default(),
        stored_defaults: collect_stored_defaults(stmt),
        stored_default_depth: 0,
    };
    // The visitor never breaks, so the result carries nothing.
    let _ = stmt.visit(&mut visitor);
    visitor.fx
}

struct EffectsVisitor {
    fx: Effects,
    stored_defaults: Vec<*const Expr>,
    stored_default_depth: usize,
}

impl EffectsVisitor {
    fn is_stored_default(&self, e: &Expr) -> bool {
        self.stored_defaults.iter().any(|&p| core::ptr::eq(p, e))
    }

    fn record_call(&mut self, name: &ObjectName) {
        let Some(lower) = last_name_lower(name) else {
            return;
        };
        if is_side_effecting(&lower) {
            self.fx.side_effect_call = true;
        }
        // `nextval` stored in a column default definition is exempt so DDL like
        // `CREATE TABLE ... DEFAULT nextval('s')` stays `SchemaChange`; `setval`
        // is never exempt.
        if SEQUENCE_FNS.iter().any(|n| lower == *n)
            && !(lower == "nextval" && self.stored_default_depth > 0)
        {
            self.fx.sequence_call = true;
        }
    }
}

/// Collects pointers to stored column default expressions (excluding `CTAS`
/// and `ADD COLUMN`, which evaluate defaults immediately).
fn collect_stored_defaults(stmt: &Statement) -> Vec<*const Expr> {
    match stmt {
        Statement::CreateTable(CreateTable {
            query: None,
            columns,
            ..
        }) => columns
            .iter()
            .flat_map(|c| &c.options)
            .filter_map(|opt| match &opt.option {
                ColumnOption::Default(e) => Some(core::ptr::from_ref(e)),
                _ => None,
            })
            .collect(),
        Statement::AlterTable(AlterTable { operations, .. }) => operations
            .iter()
            .filter_map(|op| match op {
                AlterTableOperation::AlterColumn {
                    op: AlterColumnOperation::SetDefault { value },
                    ..
                } => Some(core::ptr::from_ref(value)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

impl Visitor for EffectsVisitor {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        self.fx.locks |= !q.locks.is_empty();
        // CTE bodies and `SetExpr::Query` operands are visited as queries in
        // their own right, so only the set-operation tree is scanned here.
        scan_set_expr(&q.body, &mut self.fx);
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, s: &Select) -> ControlFlow<()> {
        self.fx.creates |= s.into.is_some();
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        if self.is_stored_default(e) {
            self.stored_default_depth += 1;
        }
        if let Expr::Function(f) = e {
            self.record_call(&f.name);
        }
        ControlFlow::Continue(())
    }

    fn post_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        if self.is_stored_default(e) {
            self.stored_default_depth = self.stored_default_depth.saturating_sub(1);
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, t: &TableFactor) -> ControlFlow<()> {
        // Table-valued calls in `FROM`, such as `dblink(...)`. A plain table
        // name (`args: None`) is a relation, not a call. `TableFunction`
        // wraps an `Expr` and is caught by `pre_visit_expr`.
        match t {
            TableFactor::Table {
                name,
                args: Some(_),
                ..
            }
            | TableFactor::Function { name, .. } => {
                self.record_call(name);
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

fn scan_set_expr(e: &SetExpr, fx: &mut Effects) {
    // Exhaustive on purpose: a new `SetExpr` variant must be reviewed here.
    match e {
        SetExpr::SetOperation { left, right, .. } => {
            scan_set_expr(left, fx);
            scan_set_expr(right, fx);
        }
        SetExpr::Insert(_) | SetExpr::Update(_) | SetExpr::Delete(_) | SetExpr::Merge(_) => {
            fx.writes = true;
        }
        SetExpr::Select(_) | SetExpr::Query(_) | SetExpr::Values(_) | SetExpr::Table(_) => {}
    }
}

/// Postgres sequence functions classified as `DataWrite` (design spec §8.1
/// items 4 and 10).
const SEQUENCE_FNS: &[&str] = &["nextval", "setval"];

/// Postgres functions with side effects, matched exactly (design spec §8.1
/// items 4 and 10).
const PG_EXACT: &[&str] = &[
    "set_config",
    "pg_reload_conf",
    "pg_terminate_backend",
    "pg_cancel_backend",
    "pg_file_write",
];

/// Postgres function-name prefixes with side effects (design spec §8.1 item 4).
const PG_PREFIX: &[&str] = &["lo_", "dblink", "pg_advisory", "pg_write_"];

/// MySQL functions with side effects, matched exactly (design spec §8.1
/// item 4).
const MYSQL_EXACT: &[&str] = &["get_lock", "release_lock", "release_all_locks"];

/// Last part of `name` in ASCII lowercase (`pg_catalog.set_config` -> `set_config`).
fn last_name_lower(name: &ObjectName) -> Option<String> {
    let last = name.0.last()?;
    let ident = match last {
        ObjectNamePart::Identifier(i) => &i.value,
        ObjectNamePart::Function(f) => &f.name.value,
    };
    Some(ident.to_ascii_lowercase())
}

/// Whether `lower` (the lowercased final component of a function name) is a
/// function with side effects.
///
/// Every list applies whatever the dialect: a name that is harmless in another
/// engine still fails closed, which is simpler and safer than tracking which
/// engine runs the statement.
fn is_side_effecting(lower: &str) -> bool {
    PG_EXACT.iter().chain(MYSQL_EXACT).any(|n| lower == *n)
        || PG_PREFIX.iter().any(|p| lower.starts_with(p))
}
