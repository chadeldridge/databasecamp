use std::time::Instant;

use datagear::{AccessMode, ColumnNode, SchemaNode, SchemaTree, TableKind, TableNode};
use datapack::guard::App;
use dbc_app::input::Key;
use dbc_app::message::TreeMsg;
use dbc_app::schema::{NodePath, SchemaState, TreeRow};
use dbc_app::{Conn, ConnInfo, Effect, Focus, Level, Message, State, update};

fn col(name: &str, type_name: &str) -> ColumnNode {
    ColumnNode {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        nullable: false,
    }
}

fn tbl(name: &str, kind: TableKind, columns: Vec<ColumnNode>) -> TableNode {
    TableNode {
        name: name.to_owned(),
        kind,
        columns,
    }
}

fn sample_tree() -> SchemaTree {
    SchemaTree {
        schemas: vec![
            SchemaNode {
                name: "public".to_owned(),
                tables: vec![
                    tbl(
                        "users",
                        TableKind::Table,
                        vec![col("id", "int4"), col("email", "text")],
                    ),
                    tbl("orders", TableKind::Table, vec![col("total", "numeric")]),
                ],
            },
            SchemaNode {
                name: "analytics".to_owned(),
                tables: vec![tbl("events", TableKind::View, vec![])],
            },
        ],
    }
}

fn conn_info() -> ConnInfo {
    ConnInfo {
        profile: "dev".to_owned(),
        driver: "postgres".to_owned(),
        environment: Some("dev".to_owned()),
        mode: AccessMode::View,
        max_mode: AccessMode::Edit,
    }
}

fn key(spec: &str) -> Key {
    Key::parse(spec).unwrap_or_else(|e| panic!("invalid test key {spec:?}: {e}"))
}

#[test]
fn collapsed_two_schema_tree_shows_two_depth_zero_rows() {
    let schema = SchemaState {
        tree: Some(sample_tree()),
        ..SchemaState::default()
    };

    assert_eq!(
        schema.rows(),
        vec![
            TreeRow {
                depth: 0,
                label: "public".to_owned(),
                path: Some(NodePath::Schema("public".to_owned())),
                expanded: Some(false),
            },
            TreeRow {
                depth: 0,
                label: "analytics".to_owned(),
                path: Some(NodePath::Schema("analytics".to_owned())),
                expanded: Some(false),
            },
        ]
    );
}

#[test]
fn expand_schema_and_table_reveals_tables_and_columns() {
    let mut schema = SchemaState {
        tree: Some(sample_tree()),
        ..SchemaState::default()
    };

    schema.apply(TreeMsg::Expand);
    let rows = schema.rows();
    assert_eq!(rows.len(), 4);
    assert_eq!((rows[0].depth, rows[0].expanded), (0, Some(true)));
    assert_eq!(
        rows[1],
        TreeRow {
            depth: 1,
            label: "users".to_owned(),
            path: Some(NodePath::Table("public".to_owned(), "users".to_owned())),
            expanded: Some(false),
        }
    );
    assert_eq!((rows[2].depth, rows[2].label.as_str()), (1, "orders"));
    assert_eq!((rows[3].depth, rows[3].label.as_str()), (0, "analytics"));

    schema.apply(TreeMsg::Move(1));
    schema.apply(TreeMsg::Expand);
    let rows = schema.rows();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[1].expanded, Some(true));
    assert_eq!(
        rows[2],
        TreeRow {
            depth: 2,
            label: "id  int4".to_owned(),
            path: None,
            expanded: None,
        }
    );
    assert_eq!(rows[3].label, "email  text");
}

#[test]
fn collapse_on_column_and_collapsed_table_moves_to_parent_and_collapses() {
    let mut schema = SchemaState {
        tree: Some(sample_tree()),
        ..SchemaState::default()
    };

    schema.apply(TreeMsg::Expand);
    schema.apply(TreeMsg::Move(1));
    schema.apply(TreeMsg::Expand);
    schema.apply(TreeMsg::Move(2));
    assert_eq!(schema.rows()[schema.selected].label, "email  text");

    schema.apply(TreeMsg::Collapse);
    assert_eq!(schema.selected, 1);
    assert_eq!(schema.rows()[1].expanded, Some(false));
    assert!(
        !schema
            .expanded
            .contains(&NodePath::Table("public".to_owned(), "users".to_owned()))
    );

    schema.apply(TreeMsg::Collapse);
    assert_eq!(schema.selected, 0);
    assert_eq!(schema.rows()[0].expanded, Some(false));
    assert!(
        !schema
            .expanded
            .contains(&NodePath::Schema("public".to_owned()))
    );
}

#[test]
fn schema_loaded_preserves_existing_expansions_prunes_missing_and_clamps_selected() {
    let mut state = State::new(vec![], App::Studio);
    let now = Instant::now();
    state.schema.loading = true;

    let _ = update(&mut state, Message::SchemaLoaded(sample_tree()), now);
    assert!(!state.schema.loading);

    for msg in [
        TreeMsg::Expand,
        TreeMsg::Move(1),
        TreeMsg::Expand,
        TreeMsg::Last,
    ] {
        let _ = update(&mut state, Message::Schema(msg), now);
    }
    assert_eq!(state.schema.selected, 5);

    let reduced = SchemaTree {
        schemas: vec![SchemaNode {
            name: "public".to_owned(),
            tables: vec![tbl("orders", TableKind::Table, vec![])],
        }],
    };
    let _ = update(&mut state, Message::SchemaLoaded(reduced), now);
    assert!(
        state
            .schema
            .expanded
            .contains(&NodePath::Schema("public".to_owned()))
    );
    assert!(
        !state
            .schema
            .expanded
            .contains(&NodePath::Table("public".to_owned(), "users".to_owned()))
    );
    assert_eq!(state.schema.rows().len(), 2);
    assert_eq!(state.schema.selected, 1);
}

#[test]
fn disconnected_clears_schema_tree_and_state() {
    let mut state = State::new(vec![], App::Studio);
    let now = Instant::now();
    state.conn = Conn::Connected(conn_info());
    let _ = update(&mut state, Message::SchemaLoaded(sample_tree()), now);
    let _ = update(&mut state, Message::Schema(TreeMsg::Expand), now);
    let _ = update(&mut state, Message::Schema(TreeMsg::Move(1)), now);
    state.schema.loading = true;

    let effects = update(&mut state, Message::Disconnected, now);
    assert!(effects.is_empty());
    assert!(state.schema.tree.is_none());
    assert!(state.schema.expanded.is_empty());
    assert_eq!(state.schema.selected, 0);
    assert!(!state.schema.loading);
}

#[test]
fn reload_keys_in_schema_focus_trigger_load_schema_when_connected() {
    let mut state = State::new(vec![], App::Studio);
    let now = Instant::now();
    state.focus = Focus::Schema;

    assert!(update(&mut state, Message::Key(key("r")), now).is_empty());
    assert!(!state.schema.loading);

    state.conn = Conn::Connected(conn_info());
    assert_eq!(
        update(&mut state, Message::Key(key("r")), now),
        vec![Effect::LoadSchema]
    );
    assert!(state.schema.loading);

    assert!(
        update(
            &mut state,
            Message::SchemaFailed("permission denied".to_owned()),
            now,
        )
        .is_empty()
    );
    assert!(!state.schema.loading);
    let status = state
        .status
        .message
        .as_ref()
        .expect("schema failure should set status");
    assert_eq!(status.level, Level::Error);
    assert!(status.text.contains("permission denied"));

    assert_eq!(
        update(&mut state, Message::Key(key("ctrl-r")), now),
        vec![Effect::LoadSchema]
    );
    assert!(state.schema.loading);
}
