use datagear::{ColumnNode, DriverError, SchemaTree, TableKind};
use mysql_async::{Conn, Value, prelude::Queryable};

use crate::error;

const INTROSPECT_SQL: &str = "\
SELECT c.TABLE_SCHEMA, c.TABLE_NAME, t.TABLE_TYPE, c.COLUMN_NAME, c.COLUMN_TYPE, c.IS_NULLABLE \
FROM information_schema.columns AS c \
JOIN information_schema.tables AS t \
  ON c.TABLE_SCHEMA = t.TABLE_SCHEMA AND c.TABLE_NAME = t.TABLE_NAME \
WHERE c.TABLE_SCHEMA NOT IN ('mysql', 'information_schema', 'performance_schema', 'sys') \
ORDER BY c.TABLE_SCHEMA, c.TABLE_NAME, c.ORDINAL_POSITION";

pub(crate) type IntrospectRow = (String, String, String, String, String, String);

pub(crate) fn fold(rows: Vec<IntrospectRow>) -> SchemaTree {
    SchemaTree::from_ordered_rows(rows.into_iter().map(
        |(schema, table, table_type, column, column_type, is_nullable)| {
            (
                schema,
                table,
                table_kind(&table_type),
                ColumnNode {
                    name: column,
                    type_name: column_type,
                    nullable: is_nullable.eq_ignore_ascii_case("YES"),
                },
            )
        },
    ))
}

fn table_kind(table_type: &str) -> TableKind {
    if table_type.eq_ignore_ascii_case("BASE TABLE") {
        TableKind::Table
    } else if table_type.eq_ignore_ascii_case("VIEW") {
        TableKind::View
    } else {
        TableKind::Other
    }
}

pub(crate) async fn run(conn: &mut Conn) -> Result<SchemaTree, DriverError> {
    let mut result = conn.query_iter(INTROSPECT_SQL).await.map_err(error::map)?;
    let mut rows = Vec::new();

    while let Some(row) = result.next().await.map_err(error::map)? {
        let mut cells = row.unwrap_raw().into_iter();
        rows.push((
            take_text(&mut cells),
            take_text(&mut cells),
            take_text(&mut cells),
            take_text(&mut cells),
            take_text(&mut cells),
            take_text(&mut cells),
        ));
    }

    result.drop_result().await.map_err(error::map)?;
    Ok(fold(rows))
}

fn take_text(cells: &mut impl Iterator<Item = Option<Value>>) -> String {
    match cells.next().flatten() {
        Some(Value::Bytes(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
        Some(Value::NULL) | None => String::new(),
        Some(other) => crate::results::cell_from_text(other).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use datagear::TableKind;

    use super::fold;

    #[test]
    fn introspect_fold() {
        let rows = vec![
            (
                "app".to_owned(),
                "users".to_owned(),
                "BASE TABLE".to_owned(),
                "id".to_owned(),
                "bigint unsigned".to_owned(),
                "NO".to_owned(),
            ),
            (
                "app".to_owned(),
                "users".to_owned(),
                "BASE TABLE".to_owned(),
                "email".to_owned(),
                "varchar(255)".to_owned(),
                "yes".to_owned(),
            ),
            (
                "app".to_owned(),
                "active_users".to_owned(),
                "VIEW".to_owned(),
                "id".to_owned(),
                "bigint unsigned".to_owned(),
                "NO".to_owned(),
            ),
            (
                "analytics".to_owned(),
                "events_sys".to_owned(),
                "SYSTEM VIEW".to_owned(),
                "payload".to_owned(),
                "json".to_owned(),
                "YES".to_owned(),
            ),
        ];

        let tree = fold(rows);
        assert_eq!(tree.schemas.len(), 2);
        assert_eq!(tree.schemas[0].name, "app");
        assert_eq!(tree.schemas[0].tables.len(), 2);
        assert_eq!(tree.schemas[0].tables[0].name, "users");
        assert_eq!(tree.schemas[0].tables[0].kind, TableKind::Table);
        assert_eq!(tree.schemas[0].tables[0].columns.len(), 2);
        assert!(!tree.schemas[0].tables[0].columns[0].nullable);
        assert!(tree.schemas[0].tables[0].columns[1].nullable);
        assert_eq!(
            tree.schemas[0].tables[0].columns[1].type_name,
            "varchar(255)"
        );
        assert_eq!(tree.schemas[0].tables[1].kind, TableKind::View);
        assert_eq!(tree.schemas[1].name, "analytics");
        assert_eq!(tree.schemas[1].tables[0].kind, TableKind::Other);
    }
}
