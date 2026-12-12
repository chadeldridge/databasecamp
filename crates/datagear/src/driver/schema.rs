/// Introspected schema tree for a connection.
#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SchemaTree {
    pub schemas: Vec<SchemaNode>,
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
