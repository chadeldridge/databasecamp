//! Headless tests for Vim navigation, visual yank, and `/` search in non-editor panes.

use std::collections::BTreeMap;
use std::time::Instant;

use datagear::{
    AccessMode, Column, SchemaNode, SchemaTree, StatementResult, TableKind, TableNode, TlsMode,
    Value,
};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::guard::App;
use dbc_app::grid::{ResultTab, column_widths};
use dbc_app::input::{Key, KeyCode};
use dbc_app::keymap::KEY_SEQUENCE_TIMEOUT;
use dbc_app::vim::{self, RegisterKind};
use dbc_app::{Effect, Focus, Message, State, update};

fn profile(name: &str) -> ConnectionProfile {
    ConnectionProfile {
        name: name.to_owned(),
        driver: "postgres".to_owned(),
        host: Some("localhost".to_owned()),
        port: Some(5432),
        database: Some("app".to_owned()),
        user: Some("alice".to_owned()),
        environment: None,
        default_mode: AccessMode::View,
        max_mode: AccessMode::Edit,
        db_guard: true,
        tls: TlsMode::VerifyFull,
        credential: CredentialRef::None,
        mode_credentials: BTreeMap::new(),
        ssh: None,
        history: true,
    }
}

fn grid_state(rows: Vec<Vec<Value>>) -> State {
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Grid;
    let columns = ["id", "name", "note"]
        .iter()
        .map(|&name| Column {
            name: name.to_owned(),
            type_name: None,
        })
        .collect();
    let result = StatementResult {
        columns,
        rows,
        rows_affected: None,
        truncated: false,
        total_rows: None,
    };
    let widths = column_widths(&result);
    s.grid.results = vec![ResultTab {
        title: "1: SELECT".to_owned(),
        result,
        widths,
        cursor: (0, 0),
        scroll: (0, 0),
        visual_anchor: None,
    }];
    s
}

fn sample_rows() -> Vec<Vec<Value>> {
    vec![
        vec![Value::Int(1), Value::Text("Ada".to_owned()), Value::Null],
        vec![Value::Int(2), Value::Text("Bob".to_owned()), Value::Int(42)],
        vec![
            Value::Int(3),
            Value::Text("Cal".to_owned()),
            Value::Text("ok".to_owned()),
        ],
    ]
}

fn feed(state: &mut State, seq: &str, now: Instant) -> Vec<Effect> {
    let mut effects = Vec::new();
    for k in vim::keys::parse(seq).expect("valid keys") {
        effects.extend(update(state, Message::Key(k), now));
    }
    effects
}

fn cursor(state: &State) -> (usize, usize) {
    state.grid.results[state.grid.active].cursor
}

#[test]
fn grid_hjkl_moves_cursor() {
    let now = Instant::now();
    let mut s = grid_state(sample_rows());
    feed(&mut s, "j", now);
    assert_eq!(cursor(&s), (1, 0));
    feed(&mut s, "l", now);
    assert_eq!(cursor(&s), (1, 1));
    feed(&mut s, "w", now);
    assert_eq!(cursor(&s), (1, 2));
    feed(&mut s, "b", now);
    assert_eq!(cursor(&s), (1, 1));
    feed(&mut s, "h", now);
    assert_eq!(cursor(&s), (1, 0));
    feed(&mut s, "k", now);
    assert_eq!(cursor(&s), (0, 0));
}

#[test]
#[allow(non_snake_case)]
fn grid_gg_and_G() {
    let now = Instant::now();
    let mut s = grid_state(sample_rows());
    feed(&mut s, "G", now);
    assert_eq!(cursor(&s), (2, 0));
    feed(&mut s, "gg", now);
    assert_eq!(cursor(&s), (0, 0));
}

#[test]
fn grid_dollar_and_zero() {
    let now = Instant::now();
    let mut s = grid_state(sample_rows());
    feed(&mut s, "$", now);
    assert_eq!(cursor(&s), (0, 2));
    feed(&mut s, "0", now);
    assert_eq!(cursor(&s), (0, 0));
}

#[test]
fn grid_ctrl_d_moves_half_page() {
    let now = Instant::now();
    let rows: Vec<Vec<Value>> = (0..25)
        .map(|i| vec![Value::Int(i), Value::Text(format!("r{i}")), Value::Null])
        .collect();
    let mut s = grid_state(rows);
    feed(&mut s, "<C-d>", now);
    assert_eq!(cursor(&s), (10, 0));
    feed(&mut s, "<C-u>", now);
    assert_eq!(cursor(&s), (0, 0));
}

#[test]
fn grid_y_yanks_cell_text() {
    let now = Instant::now();
    let mut s = grid_state(sample_rows());
    feed(&mut s, "l", now);
    let _ = feed(&mut s, "y", now);
    let effects = update(&mut s, Message::Tick(now + KEY_SEQUENCE_TIMEOUT), now);
    let reg = s.vim.registers().get('"').expect("unnamed register set");
    assert_eq!(reg.text, "Ada");
    assert_eq!(reg.kind, RegisterKind::Charwise);
    assert_eq!(effects, vec![Effect::ClipboardSet("Ada".to_owned())]);
}

#[test]
fn grid_yy_yanks_row_as_tsv() {
    let now = Instant::now();
    let mut s = grid_state(sample_rows());
    let effects = feed(&mut s, "yy", now);
    let reg = s.vim.registers().get('"').expect("unnamed register set");
    assert_eq!(reg.text, "1\tAda\tNULL\n");
    assert_eq!(reg.kind, RegisterKind::Linewise);
    assert_eq!(
        effects,
        vec![Effect::ClipboardSet("1\tAda\tNULL\n".to_owned())]
    );
}

#[test]
fn grid_visual_block_yank() {
    let now = Instant::now();
    let mut s = grid_state(sample_rows());
    let effects = feed(&mut s, "vjly", now);
    let reg = s.vim.registers().get('"').expect("unnamed register set");
    assert_eq!(reg.text, "1\tAda\n2\tBob");
    assert_eq!(reg.kind, RegisterKind::Blockwise);
    assert_eq!(
        effects,
        vec![Effect::ClipboardSet("1\tAda\n2\tBob".to_owned())]
    );
    assert!(s.grid.results[0].visual_anchor.is_none());
}

#[test]
fn list_j_k_wrap_free() {
    let now = Instant::now();
    let mut s = State::new(vec![profile("a"), profile("b"), profile("c")], App::Studio);
    s.focus = Focus::Connections;
    feed(&mut s, "k", now);
    assert_eq!(s.connections.selected, 0);
    feed(&mut s, "jjjj", now);
    assert_eq!(s.connections.selected, 2);
    feed(&mut s, "gg", now);
    assert_eq!(s.connections.selected, 0);
    feed(&mut s, "G", now);
    assert_eq!(s.connections.selected, 2);
}

#[test]
fn tree_slash_search_selects_first_match_and_n_advances() {
    let now = Instant::now();
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Schema;
    let tree = SchemaTree {
        schemas: vec![
            SchemaNode {
                name: "alpha".to_owned(),
                tables: vec![],
            },
            SchemaNode {
                name: "users_prod".to_owned(),
                tables: vec![TableNode {
                    name: "accounts".to_owned(),
                    kind: TableKind::Table,
                    columns: vec![],
                }],
            },
            SchemaNode {
                name: "orders".to_owned(),
                tables: vec![],
            },
            SchemaNode {
                name: "users_dev".to_owned(),
                tables: vec![],
            },
        ],
    };
    s.schema.set_tree(tree);
    feed(&mut s, "/users<CR>", now);
    assert_eq!(s.schema.selected, 1);
    assert_eq!(
        s.pane_search
            .as_ref()
            .map(|p| (&p.matches[..], p.input_active)),
        Some((&[1, 3][..], false))
    );
    feed(&mut s, "n", now);
    assert_eq!(s.schema.selected, 3);
    feed(&mut s, "n", now);
    assert_eq!(s.schema.selected, 1);
    feed(&mut s, "N", now);
    assert_eq!(s.schema.selected, 3);

    // Global chord while typing cancels pane_search and passes through.
    feed(&mut s, "/ord", now);
    assert!(s.pane_search.as_ref().is_some_and(|p| p.input_active));
    let quit = update(&mut s, Message::Key(Key::ctrl('q')), now);
    assert!(s.pane_search.is_none());
    assert_eq!(quit, vec![Effect::Quit]);
}

#[test]
fn vim_off_unbinds_pane_keys() {
    let now = Instant::now();
    let mut s = grid_state(sample_rows());
    s.set_vim_mode(false);
    feed(&mut s, "j", now);
    assert_eq!(cursor(&s), (0, 0));

    let _ = update(&mut s, Message::Key(Key::ctrl('f')), now);
    assert!(s.pane_search.as_ref().is_some_and(|p| p.input_active));
    for c in ['b', 'o', 'b'] {
        let _ = update(&mut s, Message::Key(Key::plain(KeyCode::Char(c))), now);
    }
    assert_eq!(cursor(&s), (1, 0));
}

#[test]
fn counts_ignored_in_panes() {
    let now = Instant::now();
    let mut s = grid_state(sample_rows());
    feed(&mut s, "5j", now);
    assert_eq!(cursor(&s), (1, 0));
}
