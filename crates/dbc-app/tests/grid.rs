use std::time::Instant;

use datagear::{Column, StatementResult, Value};
use datapack::guard::App;
use dbc_app::grid::{GridMotion, GridState, ResultTab, cell_text, column_widths};
use dbc_app::input::Key;
use dbc_app::message::GridMsg;
use dbc_app::{Focus, Message, State, update};
use unicode_width::UnicodeWidthStr;

fn res(cols: &[&str], rows: Vec<Vec<Value>>) -> StatementResult {
    let columns = cols
        .iter()
        .map(|&name| Column {
            name: name.into(),
            type_name: None,
        })
        .collect();
    StatementResult {
        columns,
        rows,
        rows_affected: None,
        truncated: false,
        total_rows: None,
    }
}

fn tab(result: StatementResult) -> ResultTab {
    let widths = column_widths(&result);
    ResultTab {
        title: "1: SELECT".into(),
        result,
        widths,
        cursor: (0, 0),
        scroll: (0, 0),
        visual_anchor: None,
    }
}

#[test]
fn summary_widths_and_cell_text() {
    let mut r = res(&[], vec![]);
    assert_eq!(tab(r.clone()).summary(), "OK");
    r.rows_affected = Some(12);
    assert_eq!(tab(r).summary(), "12 rows affected");

    let mut trunc = res(&["id"], vec![vec![Value::Int(1)]; 10_000]);
    (trunc.truncated, trunc.total_rows) = (true, Some(52_113));
    assert_eq!(tab(trunc).summary(), "10,000 of 52,113 rows (truncated)");
    let three = tab(res(&["id"], vec![vec![Value::Int(1)]; 3]));
    assert_eq!(three.summary(), "3 rows");

    let txt = |s: &str| Value::Text(s.into());
    let mut rows = vec![vec![txt("a"), txt("1"), Value::Null]; 200];
    rows[0][0] = Value::Text("x".repeat(1_048_576));
    rows.push(vec![txt("a"), txt("after_200_long"), Value::Null]);
    assert_eq!(column_widths(&res(&["huge", "x", "n"], rows)), [40, 3, 4]);

    assert_eq!(cell_text(&Value::Null, 10), "NULL");
    let b20 = Value::Bytes((0u8..20).collect());
    assert_eq!(cell_text(&b20, 40), "\\x000102030405060708090a0b0c0d0e0f…");
    assert_eq!(cell_text(&Value::Bytes(vec![0xde, 0xad]), 40), "\\xdead");
    let other = Value::Other {
        type_name: "jsonb".into(),
        text: None,
    };
    assert_eq!(cell_text(&other, 20), "<jsonb>");
    let cut = cell_text(&Value::Text("表".repeat(30)), 40);
    assert!(cut.ends_with('…') && cut.width() <= 40 && cut.width() == 39);
    assert_eq!(cell_text(&txt("e\u{301}e\u{301}e\u{301}"), 2), "e\u{301}…");
}

#[test]
fn grid_motion_scroll_and_tab_keys() {
    let names: Vec<String> = (0..500).map(|i| format!("c{i}")).collect();
    let cols: Vec<&str> = names.iter().map(String::as_str).collect();
    let rows = vec![(0..500).map(Value::Int).collect(); 30];
    let mut g = GridState::default();
    g.results.push(tab(res(&cols, rows)));

    g.apply(GridMsg::Move(GridMotion::LastCol));
    let t = &g.results[0];
    assert!(t.cursor.1 == 499 && t.scroll.1 > 0 && t.scroll.1 <= 499);
    g.apply(GridMsg::Move(GridMotion::Right));
    assert_eq!(g.results[0].cursor.1, 499);
    g.apply(GridMsg::Move(GridMotion::FirstCol));
    assert_eq!((g.results[0].cursor.1, g.results[0].scroll.1), (0, 0));
    g.apply(GridMsg::Move(GridMotion::LastRow));
    assert!(g.results[0].cursor.0 == 29 && g.results[0].scroll.0 > 0);
    g.apply(GridMsg::Move(GridMotion::FirstRow));
    assert_eq!((g.results[0].cursor.0, g.results[0].scroll.0), (0, 0));

    let now = Instant::now();
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Grid;
    s.grid.results = (1..=4)
        .map(|n| tab(res(&["n", "m"], vec![vec![Value::Int(n); 2]])))
        .collect();

    let press = |s: &mut State, k| {
        let _ = update(s, Message::Key(Key::parse(k).expect("key")), now);
    };
    let tabs = [
        ("ctrl-tab", 1),
        ("ctrl-pagedown", 2),
        ("ctrl-shift-tab", 1),
        ("ctrl-pageup", 0),
        ("alt-9", 3),
        ("alt-2", 1),
        ("alt-8", 3),
    ];
    for (k, want) in tabs {
        press(&mut s, k);
        assert_eq!(s.grid.active, want, "{k}");
    }
    for (k, pos) in [("right", (0, 1)), ("home", (0, 0)), ("end", (0, 1))] {
        press(&mut s, k);
        assert_eq!(s.grid.results[3].cursor, pos, "{k}");
    }
}
