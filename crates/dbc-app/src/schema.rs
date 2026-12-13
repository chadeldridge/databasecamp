//! Introspected schema tree state, flattening, and navigation.

use std::collections::BTreeSet;

use datagear::SchemaTree;

use crate::connections::move_selection;
use crate::message::TreeMsg;

const HALF_PAGE: i64 = 10;

/// Identifier for an expandable node in a [`SchemaTree`].
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum NodePath {
    /// A schema or namespace node identified by name.
    Schema(String),
    /// A table or view node identified by `(schema_name, table_name)`.
    Table(String, String),
}

/// A single flattened visible row in the schema tree.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TreeRow {
    /// Nesting depth (`0` for schema, `1` for table, `2` for column).
    pub depth: u8,
    /// Display text for the row.
    pub label: String,
    /// Expandable path for schema/table rows, or `None` for column leaves.
    pub path: Option<NodePath>,
    /// Expansion state for schema/table rows, or `None` for column leaves.
    pub expanded: Option<bool>,
}

/// Schema tree pane state.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct SchemaState {
    /// Introspected schema tree for the active connection, if loaded.
    pub tree: Option<SchemaTree>,
    /// Set of currently expanded schema and table nodes.
    pub expanded: BTreeSet<NodePath>,
    /// Index of the currently selected visible row.
    pub selected: usize,
    /// Whether a schema introspection request is currently in flight.
    pub loading: bool,
}

impl SchemaState {
    /// Flattens the visible portion of the schema tree according to `expanded`.
    #[must_use]
    pub fn rows(&self) -> Vec<TreeRow> {
        let Some(tree) = &self.tree else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for schema in &tree.schemas {
            let schema_path = NodePath::Schema(schema.name.clone());
            let schema_expanded = self.expanded.contains(&schema_path);
            out.push(TreeRow {
                depth: 0,
                label: schema.name.clone(),
                path: Some(schema_path),
                expanded: Some(schema_expanded),
            });
            if !schema_expanded {
                continue;
            }
            for table in &schema.tables {
                let table_path = NodePath::Table(schema.name.clone(), table.name.clone());
                let table_expanded = self.expanded.contains(&table_path);
                out.push(TreeRow {
                    depth: 1,
                    label: table.name.clone(),
                    path: Some(table_path),
                    expanded: Some(table_expanded),
                });
                if !table_expanded {
                    continue;
                }
                for col in &table.columns {
                    out.push(TreeRow {
                        depth: 2,
                        label: format!("{}  {}", col.name, col.type_name),
                        path: None,
                        expanded: None,
                    });
                }
            }
        }
        out
    }

    /// Applies a tree navigation or expansion intent.
    pub fn apply(&mut self, msg: TreeMsg) {
        let rows = self.rows();
        let len = rows.len();
        match msg {
            TreeMsg::Move(delta) => {
                self.selected = move_selection(self.selected, len, delta);
            }
            TreeMsg::First => {
                self.selected = 0;
            }
            TreeMsg::Last => {
                self.selected = len.saturating_sub(1);
            }
            TreeMsg::HalfPageDown => {
                self.selected = move_selection(self.selected, len, HALF_PAGE);
            }
            TreeMsg::HalfPageUp => {
                self.selected = move_selection(self.selected, len, -HALF_PAGE);
            }
            TreeMsg::Expand => {
                if let Some(path) = rows.get(self.selected).and_then(|r| r.path.clone()) {
                    self.expanded.insert(path);
                }
            }
            TreeMsg::Toggle => {
                if let Some(path) = rows.get(self.selected).and_then(|r| r.path.clone())
                    && !self.expanded.remove(&path)
                {
                    self.expanded.insert(path);
                }
            }
            TreeMsg::Collapse => self.collapse_selected(&rows),
        }
    }

    /// Replaces the schema tree, preserving still-valid expansions and clamping `selected`.
    pub fn set_tree(&mut self, tree: SchemaTree) {
        self.expanded.retain(|path| match path {
            NodePath::Schema(schema) => tree.schemas.iter().any(|s| s.name == *schema),
            NodePath::Table(schema, table) => tree
                .schemas
                .iter()
                .find(|s| s.name == *schema)
                .is_some_and(|s| s.tables.iter().any(|t| t.name == *table)),
        });
        self.tree = Some(tree);
        self.loading = false;
        let len = self.rows().len();
        self.selected = if len == 0 {
            0
        } else {
            self.selected.min(len - 1)
        };
    }

    /// Clears the loaded tree, expansions, selection, and loading state.
    pub fn clear(&mut self) {
        self.tree = None;
        self.expanded.clear();
        self.selected = 0;
        self.loading = false;
    }

    fn collapse_selected(&mut self, rows: &[TreeRow]) {
        let Some(row) = rows.get(self.selected) else {
            return;
        };
        if let Some(path) = &row.path {
            if self.expanded.remove(path) {
                return;
            }
            if row.depth == 0 {
                return;
            }
        }
        let target_depth = row.depth.saturating_sub(1);
        if let Some((parent_idx, parent_path)) = rows[..self.selected]
            .iter()
            .enumerate()
            .rev()
            .find_map(|(idx, r)| {
                (r.depth == target_depth)
                    .then(|| r.path.clone().map(|path| (idx, path)))
                    .flatten()
            })
        {
            self.selected = parent_idx;
            self.expanded.remove(&parent_path);
        }
    }
}
