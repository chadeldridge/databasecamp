/// Introspected schema tree for a connection.
#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SchemaTree {
    pub schemas: Vec<SchemaNode>,
}

impl SchemaTree {
    /// Folds rows ordered by `(schema, table, column position)` into a [`SchemaTree`].
    ///
    /// Consecutive rows sharing a schema name and table name are grouped into one
    /// [`SchemaNode`] and [`TableNode`] in `O(n)` time, preserving input order and
    /// taking each table's [`TableKind`] from its first row.
    #[must_use]
    pub fn from_ordered_rows<I>(rows: I) -> Self
    where
        I: IntoIterator<Item = (String, String, TableKind, ColumnNode)>,
    {
        let mut schemas: Vec<SchemaNode> = Vec::new();

        for (schema, table, kind, column) in rows {
            let s_idx = if schemas.last().is_some_and(|s| s.name == schema) {
                schemas.len() - 1
            } else {
                schemas.push(SchemaNode {
                    name: schema,
                    tables: Vec::new(),
                });
                schemas.len() - 1
            };
            let tables = &mut schemas[s_idx].tables;

            let t_idx = if tables.last().is_some_and(|t| t.name == table) {
                tables.len() - 1
            } else {
                tables.push(TableNode {
                    name: table,
                    kind,
                    columns: Vec::new(),
                });
                tables.len() - 1
            };

            tables[t_idx].columns.push(column);
        }

        Self { schemas }
    }
}

/// A schema or namespace in a [`SchemaTree`].
#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SchemaNode {
    pub name: String,
    pub tables: Vec<TableNode>,
}

/// A relation inside a [`SchemaNode`].
#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TableNode {
    pub name: String,
    pub kind: TableKind,
    pub columns: Vec<ColumnNode>,
}

/// Kind of relation represented by a [`TableNode`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TableKind {
    Table,
    View,
    MaterializedView,
    Other,
}

/// A column inside a [`TableNode`].
#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ColumnNode {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        schema: &str,
        table: &str,
        kind: TableKind,
        name: &str,
        type_name: &str,
        nullable: bool,
    ) -> (String, String, TableKind, ColumnNode) {
        (
            schema.to_owned(),
            table.to_owned(),
            kind,
            ColumnNode {
                name: name.to_owned(),
                type_name: type_name.to_owned(),
                nullable,
            },
        )
    }

    #[test]
    fn from_ordered_rows_empty() {
        let tree = SchemaTree::from_ordered_rows([]);
        assert!(tree.schemas.is_empty());
    }

    #[test]
    fn from_ordered_rows_groups_schemas_tables_and_columns() {
        let tree = SchemaTree::from_ordered_rows([
            row(
                "analytics",
                "daily_mv",
                TableKind::MaterializedView,
                "day",
                "date",
                false,
            ),
            row(
                "analytics",
                "ext",
                TableKind::Other,
                "payload",
                "jsonb",
                true,
            ),
            row("public", "users", TableKind::Table, "id", "integer", false),
            row("public", "users", TableKind::View, "bio", "text", true),
            row("public", "users_v", TableKind::View, "id", "integer", false),
        ]);

        assert_eq!(tree.schemas.len(), 2);
        assert_eq!(tree.schemas[0].name, "analytics");
        assert_eq!(tree.schemas[0].tables.len(), 2);
        assert_eq!(tree.schemas[0].tables[0].kind, TableKind::MaterializedView);
        assert_eq!(tree.schemas[0].tables[1].kind, TableKind::Other);

        assert_eq!(tree.schemas[1].name, "public");
        assert_eq!(tree.schemas[1].tables.len(), 2);
        assert_eq!(tree.schemas[1].tables[0].name, "users");
        assert_eq!(tree.schemas[1].tables[0].kind, TableKind::Table);
        assert_eq!(tree.schemas[1].tables[0].columns.len(), 2);
        assert!(!tree.schemas[1].tables[0].columns[0].nullable);
        assert!(tree.schemas[1].tables[0].columns[1].nullable);
        assert_eq!(tree.schemas[1].tables[1].kind, TableKind::View);
    }
}
