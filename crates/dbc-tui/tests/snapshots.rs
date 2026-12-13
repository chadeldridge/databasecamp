use std::time::{Duration, Instant};

use datagear::*;
use datapack::{config::parse_profiles, guard::App, session::RunOutcome};
use dbc_app::editor::{Buffer as EditBuf, EditorMsg, Selection, SelectionKind};
use dbc_app::{schema::NodePath, *};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::{Buffer, Cell},
    style::Color,
};
use unicode_width::UnicodeWidthStr;

fn render(state: &State, w: u16, h: u16) -> (Buffer, String) {
    let mut term = Terminal::new(TestBackend::new(w, h)).expect("test terminal");
    term.draw(|f| dbc_tui::view(state, f, Instant::now()))
        .expect("draw");
    let buf = term.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..h {
        let (mut line, mut x) = (String::new(), 0);
        while x < w {
            let sym = buf[(x, y)].symbol();
            line.push_str(sym);
            x += u16::try_from(sym.width().max(1)).unwrap_or(1);
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out.pop();
    (buf, out)
}

fn state_for(mode: Option<AccessMode>) -> State {
    let toml = include_str!("fixtures/profiles.toml");
    let mut s = State::new(
        parse_profiles(toml).expect("profiles").connections,
        App::Studio,
    );
    if let Some(mode) = mode {
        s.conn = Conn::Connected(ConnInfo {
            profile: "prod".into(),
            driver: "postgres".into(),
            environment: Some("prod".into()),
            mode,
            max_mode: AccessMode::Admin,
        });
    }
    s
}

fn snap(s: &State) -> String {
    render(s, 100, 30).1
}

#[test]
fn workspace_pane_snapshots() {
    insta::assert_snapshot!("disconnected_start_screen", snap(&state_for(None)));
    let mut s = state_for(Some(AccessMode::View));
    s.focus = Focus::Schema;
    let c = |n: &str, t: &str| ColumnNode {
        name: n.into(),
        type_name: t.into(),
        nullable: false,
    };
    let t = |n: &str, cs| TableNode {
        name: n.into(),
        kind: TableKind::Table,
        columns: cs,
    };
    let tables = vec![
        t("users", vec![c("id", "int4"), c("email", "text")]),
        t("orders", vec![]),
    ];
    let schemas = vec![SchemaNode {
        name: "public".into(),
        tables,
    }];
    s.schema.set_tree(SchemaTree { schemas });
    let exp = &mut s.schema.expanded;
    exp.insert(NodePath::Schema("public".into()));
    exp.insert(NodePath::Table("public".into(), "users".into()));
    s.schema.selected = 2;
    insta::assert_snapshot!("connected_expanded_schema", snap(&s));
    s = state_for(Some(AccessMode::View));
    s.focus = Focus::Editor;
    let buf = &mut s.editor.current_mut().buffer;
    *buf = EditBuf::from_text("SELECT '表👍' AS label;\nSELECT 1;");
    buf.set_cursor(11, None);
    let sel = Selection {
        anchor: 7,
        head: 11,
        kind: SelectionKind::Char,
    };
    buf.set_selection(Some(sel));
    insta::assert_snapshot!("editor_selection_and_wide_chars", snap(&s));
    s = state_for(Some(AccessMode::View));
    s.focus = Focus::Grid;
    let col = |n: &str, t: &str| Column {
        name: n.into(),
        type_name: Some(t.into()),
    };
    let res = |columns, rows, rows_affected, truncated, total_rows| StatementResult {
        columns,
        rows,
        rows_affected,
        truncated,
        total_rows,
    };
    let rows = vec![
        vec![Value::Int(1), Value::Text("hello".into())],
        vec![Value::Int(2), Value::Null],
    ];
    let cols = vec![col("id", "int4"), col("note", "text")];
    let r1 = res(cols, rows, None, true, Some(52_113));
    let r2 = res(vec![], vec![], Some(12), false, None);
    let st = |index, sql: &str, kind| Classified {
        index,
        sql: sql.into(),
        kind,
    };
    let (rd, wr) = (StatementKind::Read, StatementKind::DataWrite);
    let statements = vec![st(0, "SELECT 1", rd), st(1, "UPDATE t", wr)];
    s.grid.set_results(RunOutcome {
        results: vec![r1, r2],
        statements,
        login_mode: AccessMode::View,
        approval: None,
        elapsed: Duration::from_millis(42),
    });
    insta::assert_snapshot!("grid_nulls_truncated_and_two_tabs", snap(&s));
}

#[test]
fn overlay_status_layout_and_rgb() {
    let now = Instant::now();
    let mut s = state_for(Some(AccessMode::View));
    let _ = update(&mut s, Message::RequestMode(AccessMode::Admin), now);
    insta::assert_snapshot!("confirm_overlay_view_to_admin", snap(&s));
    s.overlay = Overlay::None;
    s.focus = Focus::Editor;
    let buf = &mut s.editor.current_mut().buffer;
    *buf = EditBuf::from_text("SELECT 1;\nSELECT * FROM users WHERE active = true;\nSELECT 3;");
    buf.set_cursor(12, None);
    let _ = update(&mut s, Message::RunAtCursor, now);
    insta::assert_snapshot!("run_choice_overlay", snap(&s));
    s = state_for(Some(AccessMode::View));
    s.status.set_error("VIEW mode does not permit DataWrite");
    insta::assert_snapshot!("error_status", snap(&s));
    s = state_for(Some(AccessMode::Edit));
    s.focus = Focus::Editor;
    s.editor.current_mut().buffer = EditBuf::from_text("SELECT 42;");
    insta::assert_snapshot!("narrow_layout_50x10", render(&s, 50, 10).1);
    let small = state_for(Some(AccessMode::View));
    insta::assert_snapshot!("too_small_15x4", render(&small, 15, 4).1);
    let _ = render(&state_for(Some(AccessMode::Admin)), 1, 1);
    s = state_for(Some(AccessMode::Admin));
    s.focus = Focus::Editor;
    s.editor.current_mut().buffer = EditBuf::from_text("SELECT 1");
    s.editor.current_mut().apply(EditorMsg::SelectAll);
    let (buf, _) = render(&s, 100, 30);
    let x = (0..100).find(|&x| buf[(x, 29)].symbol() == "A").expect("A");
    assert_eq!(buf[(x, 29)].bg, Color::Rgb(243, 139, 168));
    assert_eq!(buf[(x, 29)].fg, Color::Rgb(17, 17, 27));
    let has = |sym, pred: fn(&Cell) -> bool| {
        (0..29).any(|y| (0..100).any(|x| buf[(x, y)].symbol() == sym && pred(&buf[(x, y)])))
    };
    assert!(has("S", |c| c.bg == Color::Rgb(69, 71, 90)));
    assert!(has("┌", |c| c.fg == Color::Rgb(137, 180, 250)));
}
