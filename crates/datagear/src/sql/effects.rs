//! Side effects found anywhere inside a parsed statement.
//!
//! The walk uses sqlparser's [`Visit`] so that every nested query and
//! expression is reached: derived tables, scalar and `IN`/`EXISTS`
//! subqueries, CTEs, set operations, function arguments and lateral joins.

use core::ops::ControlFlow;

use sqlparser::ast::{
    Expr, ObjectName, ObjectNamePart, Query, Select, SetExpr, Statement, TableFactor, Visit,
    Visitor,
};

/// What a statement does beyond what its own variant says.
#[derive(Default)]
pub(crate) struct Effects {
    /// A data-modifying statement appears as a query body or CTE.
    pub(crate) writes: bool,
    /// A `SELECT ... INTO` creates a table.
    pub(crate) creates: bool,
    /// A function with side effects is called (see [`is_side_effecting`]).
    pub(crate) side_effect_call: bool,
}

/// Walks every query, expression and table factor in `stmt`.
pub(crate) fn statement_effects(stmt: &Statement) -> Effects {
    let mut fx = Effects::default();
    // The visitor never breaks, so the result carries nothing.
    let _ = stmt.visit(&mut fx);
    fx
}

impl Visitor for Effects {
    type Break = ();

    fn pre_visit_query(&mut self, q: &Query) -> ControlFlow<()> {
        // CTE bodies and `SetExpr::Query` operands are visited as queries in
        // their own right, so only the set-operation tree is scanned here.
        scan_set_expr(&q.body, self);
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, s: &Select) -> ControlFlow<()> {
        self.creates |= s.into.is_some();
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, e: &Expr) -> ControlFlow<()> {
        if let Expr::Function(f) = e {
            self.side_effect_call |= is_side_effecting(&f.name);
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
                self.side_effect_call |= is_side_effecting(name);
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

/// Postgres functions with side effects, matched exactly (design spec §8.1
/// item 4).
const PG_EXACT: &[&str] = &[
    "set_config",
    "pg_reload_conf",
    "nextval",
    "setval",
    "pg_terminate_backend",
    "pg_cancel_backend",
    "pg_file_write",
];

/// Postgres function-name prefixes with side effects (design spec §8.1 item 4).
const PG_PREFIX: &[&str] = &["lo_", "dblink", "pg_advisory", "pg_write_"];

/// MySQL functions with side effects, matched exactly (design spec §8.1
/// item 4).
const MYSQL_EXACT: &[&str] = &["get_lock", "release_lock", "release_all_locks"];

/// Whether `name` is a function with side effects.
///
/// Only the last part of the name counts (`pg_catalog.set_config` is
/// `set_config`), compared case-insensitively. Every list applies whatever
/// the dialect: a name that is harmless in another engine still fails closed,
/// which is simpler and safer than tracking which engine runs the statement.
fn is_side_effecting(name: &ObjectName) -> bool {
    let Some(last) = name.0.last() else {
        return false;
    };
    let ident = match last {
        ObjectNamePart::Identifier(i) => &i.value,
        ObjectNamePart::Function(f) => &f.name.value,
    };
    let lower = ident.to_ascii_lowercase();
    PG_EXACT.iter().chain(MYSQL_EXACT).any(|n| lower == *n)
        || PG_PREFIX.iter().any(|p| lower.starts_with(p))
}
