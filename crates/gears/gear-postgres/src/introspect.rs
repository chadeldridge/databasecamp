//! Schema introspection for PostgreSQL connections.

use datagear::{ColumnNode, DriverError, SchemaNode, SchemaTree, TableKind, TableNode};
use tokio_postgres::Client;

use crate::error;

const INTROSPECT_SQL: &str = "\
SELECT
    n.nspname::text,
    c.relname::text,
    c.relkind::text,
    a.attname::text,
    pg_catalog.format_type(a.atttypid, a.atttypmod)::text,
    NOT a.attnotnull
FROM pg_catalog.pg_attribute a
JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f')
  AND n.nspname NOT IN ('pg_catalog', 'information_schema')
  AND n.nspname NOT LIKE 'pg_toast%'
  AND a.attnum > 0
  AND NOT a.attisdropped
ORDER BY n.nspname, c.relname, a.attnum";

pub(crate) struct IntrospectRow {
    pub(crate) schema: String,
    pub(crate) table: String,
    pub(crate) relkind: String,
    pub(crate) column: String,
    pub(crate) type_name: String,
    pub(crate) nullable: bool,
}

fn relkind_to_table_kind(relkind: &str) -> TableKind {
    match relkind {
        "r" | "p" => TableKind::Table,
        "v" => TableKind::View,
        "m" => TableKind::MaterializedView,
        _ => TableKind::Other,
    }
}

/// Folds ordered catalog rows into a [`SchemaTree`].
pub(crate) fn build_tree(rows: Vec<IntrospectRow>) -> SchemaTree {
    let mut schemas: Vec<SchemaNode> = Vec::new();

    for row in rows {
        let s_idx = if schemas.last().is_some_and(|s| s.name == row.schema) {
            schemas.len() - 1
        } else {
            schemas.push(SchemaNode {
                name: row.schema,
                tables: Vec::new(),
            });
            schemas.len() - 1
        };
        let tables = &mut schemas[s_idx].tables;

        let t_idx = if tables.last().is_some_and(|t| t.name == row.table) {
            tables.len() - 1
        } else {
            tables.push(TableNode {
                name: row.table,
                kind: relkind_to_table_kind(&row.relkind),
                columns: Vec::new(),
            });
            tables.len() - 1
        };

        tables[t_idx].columns.push(ColumnNode {
            name: row.column,
            type_name: row.type_name,
            nullable: row.nullable,
        });
    }

    SchemaTree { schemas }
}

/// Queries system catalogs and builds the [`SchemaTree`] visible on `client`.
pub(crate) async fn run(client: &Client) -> Result<SchemaTree, DriverError> {
    let pg_rows = client
        .query(INTROSPECT_SQL, &[])
        .await
        .map_err(error::map)?;

    let mut rows = Vec::with_capacity(pg_rows.len());
    for r in pg_rows {
        rows.push(IntrospectRow {
            schema: r.try_get(0).map_err(error::map)?,
            table: r.try_get(1).map_err(error::map)?,
            relkind: r.try_get(2).map_err(error::map)?,
            column: r.try_get(3).map_err(error::map)?,
            type_name: r.try_get(4).map_err(error::map)?,
            nullable: r.try_get(5).map_err(error::map)?,
        });
    }

    Ok(build_tree(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        schema: &str,
        table: &str,
        relkind: &str,
        column: &str,
        type_name: &str,
        nullable: bool,
    ) -> IntrospectRow {
        IntrospectRow {
            schema: schema.to_owned(),
            table: table.to_owned(),
            relkind: relkind.to_owned(),
            column: column.to_owned(),
            type_name: type_name.to_owned(),
            nullable,
        }
    }

    #[test]
    fn build_tree_groups_schemas_tables_and_kinds() {
        let tree = build_tree(vec![
            row("analytics", "daily_mv", "m", "day", "date", false),
            row("analytics", "ext_f", "f", "payload", "jsonb", true),
            row("public", "events", "p", "id", "bigint", false),
            row("public", "users", "r", "id", "integer", false),
            row("public", "users", "r", "bio", "text", true),
            row("public", "users_v", "v", "id", "integer", false),
        ]);

        assert_eq!(tree.schemas.len(), 2);
        assert_eq!(tree.schemas[0].name, "analytics");
        assert_eq!(tree.schemas[0].tables[0].kind, TableKind::MaterializedView);
        assert_eq!(tree.schemas[0].tables[1].kind, TableKind::Other);

        assert_eq!(tree.schemas[1].name, "public");
        assert_eq!(tree.schemas[1].tables.len(), 3);
        assert_eq!(tree.schemas[1].tables[0].kind, TableKind::Table);
        assert_eq!(tree.schemas[1].tables[1].name, "users");
        assert_eq!(tree.schemas[1].tables[1].columns.len(), 2);
        assert!(!tree.schemas[1].tables[1].columns[0].nullable);
        assert!(tree.schemas[1].tables[1].columns[1].nullable);
        assert_eq!(tree.schemas[1].tables[2].kind, TableKind::View);
    }
}
