use std::time::{Duration, Instant};

use datagear::*;
use datapack::{config::parse_profiles, guard::App, session::RunOutcome};
use dbc_app::editor::{Buffer as EditBuf, EditorMsg, Selection, SelectionKind};
use dbc_app::input::{Key, KeyCode};
use dbc_app::{schema::NodePath, *};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::{Buffer, Cell},
    style::{Color, Modifier},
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

fn send_keys(s: &mut State, keys: &[Key]) {
    let now = Instant::now();
    for &k in keys {
        let _ = update(s, Message::Key(k), now);
    }
}

fn char_keys(text: &str) -> Vec<Key> {
    text.chars().map(|c| Key::plain(KeyCode::Char(c))).collect()
}

fn find_in_row(buf: &Buffer, y: u16, w: u16, needle: &str) -> Option<u16> {
    let syms: Vec<String> = needle.chars().map(|c| c.to_string()).collect();
    let len = u16::try_from(syms.len()).ok()?;
    (0..=w.checked_sub(len)?).find(|&x| {
        syms.iter()
            .enumerate()
            .all(|(i, s)| buf[(x + u16::try_from(i).unwrap_or(0), y)].symbol() == s)
    })
}

fn five_line_editor() -> State {
    let mut s = state_for(Some(AccessMode::View));
    s.focus = Focus::Editor;
    let buf = &mut s.editor.current_mut().buffer;
    *buf = EditBuf::from_text("SELECT 1;\nSELECT 2;\nSELECT 3;\nSELECT 4;\nSELECT 5;");
    let pos = buf.line_to_char(2);
    buf.set_cursor(pos, None);
    s
}

fn editor_gutter_entries(buf: &Buffer, w: u16, h: u16) -> Vec<(String, Color)> {
    (0..h - 1)
        .filter_map(|y| {
            let x = find_in_row(buf, y, w, "SELECT ")?.checked_sub(2)?;
            Some((buf[(x, y)].symbol().to_owned(), buf[(x, y)].fg))
        })
        .collect()
}

#[test]
fn status_line_shows_both_modes() {
    let s = state_for(Some(AccessMode::View));
    let (buf, out) = render(&s, 50, 10);
    insta::assert_snapshot!("status_line_shows_both_modes", out);

    let vx = find_in_row(&buf, 9, 50, "VIEW").expect("VIEW");
    let nx = find_in_row(&buf, 9, 50, "NORMAL").expect("NORMAL");
    assert!(vx < nx, "access mode must precede vim mode");
    let (vc, nc) = (&buf[(vx, 9)], &buf[(nx, 9)]);
    assert_eq!(
        (vc.fg, vc.bg),
        (Color::Rgb(17, 17, 27), Color::Rgb(166, 227, 161))
    );
    assert_eq!(
        (nc.fg, nc.bg),
        (Color::Rgb(17, 17, 27), Color::Rgb(180, 190, 254))
    );
    assert!(vc.modifier.contains(Modifier::BOLD) && nc.modifier.contains(Modifier::BOLD));
    assert_ne!(vc.style(), nc.style());
}

#[test]
fn vim_off_hides_slot() {
    let mut s = state_for(Some(AccessMode::View));
    s.set_vim_mode(false);
    let (buf, out) = render(&s, 50, 10);
    insta::assert_snapshot!("vim_off_hides_slot", out);
    assert!(find_in_row(&buf, 9, 50, "VIEW").is_some());
    assert!(find_in_row(&buf, 9, 50, "NORMAL").is_none());
}

#[test]
fn relative_numbers() {
    let (buf, out) = render(&five_line_editor(), 50, 10);
    insta::assert_snapshot!("relative_numbers", out);
    let (ov, bl) = (Color::Rgb(108, 112, 134), Color::Rgb(137, 180, 250));
    assert_eq!(
        editor_gutter_entries(&buf, 50, 10),
        vec![
            ("2".into(), ov),
            ("1".into(), ov),
            ("3".into(), bl),
            ("1".into(), ov),
            ("2".into(), ov),
        ]
    );
}

#[test]
fn absolute_numbers_when_off() {
    let mut s = five_line_editor();
    s.vim_options.relative_line_numbers = false;
    let (buf, out) = render(&s, 50, 10);
    insta::assert_snapshot!("absolute_numbers_when_off", out);
    let (ov, bl) = (Color::Rgb(108, 112, 134), Color::Rgb(137, 180, 250));
    assert_eq!(
        editor_gutter_entries(&buf, 50, 10),
        vec![
            ("1".into(), ov),
            ("2".into(), ov),
            ("3".into(), bl),
            ("4".into(), ov),
            ("5".into(), ov),
        ]
    );
}

#[test]
fn search_prompt_rendered() {
    let mut s = state_for(Some(AccessMode::View));
    s.focus = Focus::Editor;
    s.editor.current_mut().buffer = EditBuf::from_text("SELECT * FROM users;");
    send_keys(&mut s, &char_keys("/users"));
    let (_, out) = render(&s, 50, 10);
    insta::assert_snapshot!("search_prompt_rendered", out);
    assert_eq!(out.lines().last(), Some("/users"));

    send_keys(&mut s, &[Key::plain(KeyCode::Esc)]);
    send_keys(&mut s, &char_keys("?SELECT"));
    assert_eq!(render(&s, 50, 10).1.lines().last(), Some("?SELECT"));

    send_keys(&mut s, &[Key::plain(KeyCode::Esc)]);
    s.focus = Focus::Connections;
    send_keys(&mut s, &char_keys("/prod"));
    assert_eq!(render(&s, 50, 10).1.lines().last(), Some("/prod"));
}

#[test]
fn search_matches_highlighted() {
    let mut s = state_for(Some(AccessMode::View));
    s.focus = Focus::Editor;
    s.editor.current_mut().buffer =
        EditBuf::from_text("SELECT id FROM users;\nSELECT name FROM users;\nSELECT 1;");
    let mut keys = char_keys("/users");
    keys.push(Key::plain(KeyCode::Enter));
    send_keys(&mut s, &keys);

    let (buf, out) = render(&s, 50, 10);
    insta::assert_snapshot!("search_matches_highlighted", out);
    let mut matched_rows = 0;
    for y in 0..9 {
        if let Some(col) = find_in_row(&buf, y, 50, "users") {
            matched_rows += 1;
            for off in 0..5 {
                let c = &buf[(col + off, y)];
                assert_eq!(
                    (c.fg, c.bg),
                    (Color::Rgb(17, 17, 27), Color::Rgb(148, 226, 213))
                );
            }
            let sx = find_in_row(&buf, y, 50, "SELECT").expect("SELECT");
            assert_eq!(buf[(sx, y)].bg, Color::Rgb(30, 30, 46));
        }
    }
    assert_eq!(matched_rows, 2);
}

fn find_in_buf(buf: &Buffer, w: u16, h: u16, needle: &str) -> Option<(u16, u16)> {
    (0..h).find_map(|y| find_in_row(buf, y, w, needle).map(|x| (x, y)))
}

fn state_with_palette(input: &str, form: palette::PaletteForm) -> State {
    let mut s = state_for(None);
    let prefill = if form == palette::PaletteForm::CommandLine {
        ":"
    } else {
        ""
    };
    let _ = update(
        &mut s,
        Message::OpenPalette {
            prefill: prefill.to_owned(),
        },
        Instant::now(),
    );
    let text = if form == palette::PaletteForm::CommandLine {
        input.strip_prefix(':').unwrap_or(input)
    } else {
        input
    };
    send_keys(&mut s, &char_keys(text));
    s
}

fn state_with_sub_confirm() -> State {
    let mut s = state_for(None);
    s.editor.current_mut().buffer = EditBuf::from_text("SELECT a, a FROM t;");
    let _ = update(
        &mut s,
        Message::OpenPalette {
            prefill: ":s/a/b/gc".to_owned(),
        },
        Instant::now(),
    );
    send_keys(&mut s, &[Key::plain(KeyCode::Enter)]);
    s
}

#[test]
fn palette_and_substitute_snapshots() {
    use palette::PaletteForm;

    let fuzzy = state_with_palette("tog", PaletteForm::Fuzzy);
    insta::assert_snapshot!("palette_fuzzy_snapshot", render(&fuzzy, 80, 24).1);

    let mut err = state_with_palette(":frob", PaletteForm::CommandLine);
    if let Overlay::Palette(ref mut p) = err.overlay {
        p.error = Some("unknown command `frob`".to_owned());
    }
    insta::assert_snapshot!("palette_cmdline_error_snapshot", render(&err, 80, 24).1);

    let mut comp = state_with_palette(":connect pr", PaletteForm::CommandLine);
    if let Overlay::Palette(ref mut p) = comp.overlay {
        p.completions = vec!["prod".to_owned(), "prod-replica".to_owned()];
    }
    insta::assert_snapshot!("palette_completion_snapshot", render(&comp, 80, 24).1);

    let sub = state_with_sub_confirm();
    insta::assert_snapshot!("substitute_confirm_snapshot", render(&sub, 80, 24).1);
}

#[test]
fn narrow_terminal_does_not_panic() {
    let mut info = state_for(None);
    info.overlay = Overlay::Info {
        title: "Help".into(),
        body: "Use Ctrl+Shift+P or Ctrl+P.".into(),
    };
    let mut comp = state_with_palette(":connect pr", palette::PaletteForm::CommandLine);
    if let Overlay::Palette(ref mut p) = comp.overlay {
        p.completions = vec!["prod".to_owned(), "prod-replica".to_owned()];
    }
    for w in [10, 20, 39] {
        let _ = render(&state_with_palette("x", palette::PaletteForm::Fuzzy), w, 5);
        let _ = render(&comp, w, 5);
        let _ = render(&state_with_sub_confirm(), w, 5);
        let _ = render(&info, w, 5);
    }
    let _ = render(&info, 1, 5);
}

#[test]
fn palette_colors_and_info_overlay() {
    let s = state_with_palette("tog", palette::PaletteForm::Fuzzy);
    let (buf, _) = render(&s, 80, 24);
    let (bx, by) = find_in_buf(&buf, 80, 24, "┌ Command Palette").expect("palette border");
    assert_eq!(
        (buf[(bx, by)].fg, buf[(bx, by)].bg),
        (Color::Rgb(137, 180, 250), Color::Rgb(24, 24, 37))
    );
    let (tx, ty) = find_in_buf(&buf, 80, 24, "toggle-vim").expect("toggle-vim row");
    assert_eq!(buf[(tx, ty)].bg, Color::Rgb(49, 50, 68));
    let Overlay::Palette(ref pal) = s.overlay else {
        panic!("expected palette overlay");
    };
    let name_len = pal.items[0].name.chars().count();
    for &idx in &pal.items[0].match_indices {
        let i = usize::try_from(idx).expect("u32 fits usize");
        let off = u16::try_from(if i < name_len { i } else { i + 1 }).expect("col");
        let cell = &buf[(tx + off, ty)];
        assert_eq!(
            (cell.fg, cell.bg),
            (Color::Rgb(148, 226, 213), Color::Rgb(49, 50, 68))
        );
        assert!(cell.modifier.contains(Modifier::BOLD));
    }

    let (ubuf, uout) = render(
        &state_with_palette("disconnect", palette::PaletteForm::Fuzzy),
        80,
        24,
    );
    let (dx, dy) = find_in_buf(&ubuf, 80, 24, "disconnect  —").expect("disconnect row");
    assert!(uout.contains("requires connection"));
    assert_eq!(
        (ubuf[(dx, dy)].fg, ubuf[(dx, dy)].bg),
        (Color::Rgb(108, 112, 134), Color::Rgb(49, 50, 68))
    );

    let mut err = state_with_palette(":frob", palette::PaletteForm::CommandLine);
    if let Overlay::Palette(ref mut p) = err.overlay {
        p.error = Some("unknown command `frob`".to_owned());
    }
    let (ebuf, _) = render(&err, 80, 24);
    let (ex, ey) = find_in_buf(&ebuf, 80, 24, "unknown command").expect("error text");
    assert_eq!(ebuf[(ex, ey)].fg, Color::Rgb(243, 139, 168));

    let origin = keymap::Context {
        focus: Focus::Editor,
        overlay: OverlayKind::None,
        vim: None,
        connected: false,
    };
    let p = palette::PaletteState::open("", origin, &state_for(None));
    let area = ratatui::layout::Rect::new(0, 0, 80, 24);
    let mut direct = Buffer::empty(area);
    dbc_tui::panes::palette::render_palette(&p, area, &mut direct);
    assert!(find_in_buf(&direct, 80, 24, "palette").is_some());

    let mut info = state_for(None);
    info.overlay = Overlay::Info {
        title: "Help".into(),
        body: "Press Ctrl+P to open the command palette.".into(),
    };
    let (ibuf, iout) = render(&info, 80, 24);
    assert!(iout.contains("Help") && iout.contains("Press Ctrl+P to open the command palette."));
    let (title_x, title_y) = find_in_buf(&ibuf, 80, 24, "Help").expect("title");
    assert_eq!(ibuf[(title_x, title_y)].bg, Color::Rgb(24, 24, 37));
}

#[test]
fn script_browser_snapshot() {
    use datagear::sql::SqlDialect;
    use datapack::script::{
        ApprovalsFile, LibraryKind, LibraryRef, LibraryScript, LoadedLibrary, TrustState,
        load_script, parse_approvals, parse_script, prepare,
    };
    let lib = |label: &str, dir: &str, kind, trust, scripts, src: Option<String>| {
        let approvals = src.as_deref().map_or_else(ApprovalsFile::default, |s| {
            parse_approvals(s).expect("approvals")
        });
        LoadedLibrary {
            lib: LibraryRef {
                label: label.into(),
                dir: dir.into(),
                kind,
            },
            scripts,
            trust,
            approvals,
            approvals_src: src,
            approvals_error: None,
        }
    };
    let item = |id: &str, path: &str, file| LibraryScript {
        id: id.into(),
        path: path.into(),
        file,
    };
    let sql = "SELECT 1;";
    let d = SqlDialect::postgres();
    let fp = prepare(load_script(sql, &d).expect("load"), &d)
        .expect("prep")
        .fingerprint()
        .clone();
    let appr = format!(
        "[[approval]]\nscript = \"monthly.sql\"\nfingerprint = \"{fp}\"\nmodes = [\"view\"]\n\
         connections = [\"prod\"]\napproved_by = \"Alice\"\napproved_at = 2026-12-10T00:00:00Z\n"
    );
    let m = parse_script(&format!(
        "-- dbc:script\n-- name = \"Monthly report\"\n{sql}"
    ))
    .expect("s");
    let f = parse_script("-- dbc:script\n-- name = \"Find person\"\nSELECT 2;").expect("s");
    let personal = lib(
        "personal",
        "/data/scripts",
        LibraryKind::Personal,
        TrustState::Personal,
        vec![item("personal/monthly", "/data/scripts/monthly.sql", Ok(m))],
        Some(appr),
    );
    let team = lib(
        "team",
        "/shared/team",
        LibraryKind::Shared,
        TrustState::Untrusted,
        vec![
            item("team/find-person", "/shared/team/find-person.sql", Ok(f)),
            item(
                "team/broken",
                "/shared/team/broken.sql",
                Err("invalid script header (line 2)".into()),
            ),
        ],
        None,
    );
    let mut s = state_for(Some(AccessMode::View));
    let _ = update(
        &mut s,
        Message::LibrariesLoaded(vec![personal, team]),
        Instant::now(),
    );
    let cmd =
        command::to_message(command::CommandId::Scripts, &command::Args::default()).expect("c");
    let _ = update(&mut s, cmd, Instant::now());
    insta::assert_snapshot!("script_browser_80x20", render(&s, 80, 20).1);
}

#[test]
fn status_approved_unverified() {
    let mut s = state_for(Some(AccessMode::View));
    s.status.approval = Some(ApprovalBadge::ApprovedUnverified);
    let (buf, out) = render(&s, 80, 10);
    insta::assert_snapshot!("status_approved_unverified", out);

    let bx = find_in_row(&buf, 9, 80, "APPROVED · UNVERIFIED").expect("badge");
    let cell = &buf[(bx, 9)];
    assert_eq!(
        (cell.fg, cell.bg),
        (Color::Rgb(17, 17, 27), Color::Rgb(250, 179, 135))
    );
    assert!(cell.modifier.contains(Modifier::BOLD));

    let vx = find_in_row(&buf, 9, 80, "VIEW").expect("VIEW");
    let nx = find_in_row(&buf, 9, 80, "NORMAL").expect("NORMAL");
    assert!(vx < nx && nx < bx);

    let mut stale = state_for(Some(AccessMode::View));
    let id = stale.open_tab(
        "personal/q".into(),
        "SELECT 1;".into(),
        dbc_app::editor::TabOrigin::Script {
            id: "personal/q".into(),
            path: "/personal/q.sql".into(),
            approved_fps: vec![],
        },
    );
    let _ = update(
        &mut stale,
        Message::ScriptChecked {
            tab: id,
            check: ScriptCheck::NoLongerApplies,
        },
        Instant::now(),
    );
    let (sbuf, sout) = render(&stale, 80, 10);
    assert!(sout.contains("personal/q — approval no longer applies"));
    let (sx, sy) = find_in_buf(&sbuf, 80, 10, "— approval no longer applies").expect("suffix");
    assert_eq!(sbuf[(sx, sy)].fg, Color::Rgb(250, 179, 135));
}

#[test]
fn history_overlay_snapshot() {
    use datapack::history::{HistoryEntry, HistoryOutcome as Ho};

    let rows = [
        (
            "2026-12-10T14:22:05Z",
            "prod",
            AccessMode::Edit,
            "DELETE FROM sessions\nWHERE expired_at < NOW();",
            Some(("Chad Eldridge", true)),
            Ho::Ok { rows: 14 },
        ),
        (
            "2026-12-10T14:20:00Z",
            "prod",
            AccessMode::View,
            "DO $$ BEGIN PERFORM 1; END $$;",
            Some(("Alice", false)),
            Ho::Ok { rows: 0 },
        ),
        (
            "2026-12-10T14:15:30Z",
            "prod",
            AccessMode::View,
            "DROP TABLE audit_log;",
            None,
            Ho::Denied {
                reason: "denied".into(),
            },
        ),
        (
            "2026-12-10T14:10:12Z",
            "staging",
            AccessMode::View,
            "SELECT * FROM missing_table;",
            None,
            Ho::Error {
                message: "err".into(),
            },
        ),
    ];
    let entries = rows
        .into_iter()
        .map(|(at, c, m, sql, ap, outcome)| HistoryEntry {
            at: at.into(),
            connection: c.into(),
            login_mode: m,
            sql: sql.into(),
            script: ap.map(|_| "team/s".into()),
            fingerprint: ap.map(|_| "sha256:a".into()),
            approved_by: ap.map(|(b, _)| b.into()),
            verified: ap.map(|(_, v)| v),
            vars: Vec::new(),
            outcome,
            elapsed_ms: 10,
        })
        .collect();
    let mut s = state_for(Some(AccessMode::View));
    let _ = update(&mut s, Message::HistoryLoaded(entries), Instant::now());
    insta::assert_snapshot!("history_overlay", render(&s, 100, 24).1);
}

#[test]
fn approve_overlay_100x30() {
    use datapack::script::{load_script, prepare};
    let sql = "-- dbc:script\n-- name = \"Purge\"\n-- [vars.DAYS]\n-- type = \"integer\"\n-- default = \"30\"\nDELETE FROM sessions WHERE age_days > {{DAYS}};";
    let d = datagear::sql::SqlDialect::postgres();
    let p = prepare(load_script(sql, &d).expect("l"), &d).expect("p");
    let ap = ApproveState {
        script_id: "team/purge-sessions".into(),
        lib_dir: "/shared/team".into(),
        sql: p.sql().into(),
        statements: p.statements().to_vec(),
        vars: p.script().file.vars.clone(),
        fingerprint: p.fingerprint().clone(),
        modes: vec![AccessMode::View],
        connections: vec!["prod".into()],
        environments: vec!["prod".into()],
        approved_by: "Alice".into(),
        note: "weekly cleanup".into(),
        focus: ApproveField::Confirm,
        confirm: false,
    };
    let mut s = state_for(Some(AccessMode::View));
    s.overlay = Overlay::Approve(ap);
    let out = render(&s, 100, 30).1;
    let body = out
        .lines()
        .filter_map(|l| l.rsplit('│').nth(2).map(str::trim));
    let joined = body.filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    assert!(joined.contains(SAFEGUARD_NOTICE), "missing notice:\n{out}");
    insta::assert_snapshot!("approve_overlay_100x30", out);
}

#[test]
fn approve_overlay_wide_terminal_does_not_overflow() {
    use datapack::script::{load_script, prepare};
    let sql = "SELECT 1;";
    let d = datagear::sql::SqlDialect::postgres();
    let p = prepare(load_script(sql, &d).expect("load"), &d).expect("prepare");
    let ap = ApproveState {
        script_id: "team/wide".into(),
        lib_dir: "/shared/team".into(),
        sql: p.sql().into(),
        statements: p.statements().to_vec(),
        vars: p.script().file.vars.clone(),
        fingerprint: p.fingerprint().clone(),
        modes: vec![AccessMode::View],
        connections: vec!["prod".into()],
        environments: vec!["prod".into()],
        approved_by: "Alice".into(),
        note: String::new(),
        focus: ApproveField::Confirm,
        confirm: false,
    };
    let mut s = state_for(Some(AccessMode::View));
    s.overlay = Overlay::Approve(ap);
    let (_, out) = render(&s, 800, 40);
    assert!(out.contains("Approve Script: team/wide"));
}

#[test]
fn pane_titles_reflect_custom_and_unbound_focus_keys() {
    use dbc_app::keymap::{Keymap, parse_keymap};

    let mut s = state_for(None);
    let default_out = render(&s, 100, 30).1;
    for expected in [
        " Connections (F1) ",
        " Schema (F2) ",
        " Editor (F3) ",
        " Results (F4) ",
    ] {
        assert!(
            default_out.contains(expected),
            "missing {expected:?} in:\n{default_out}"
        );
    }

    let user = parse_keymap(
        "[[bind]]\nkeys = \"alt-1\"\ncommand = \"focus connections\"\n[[bind]]\nkeys = \"f2\"\nunbind = true\n",
        "keymap.toml",
    )
    .expect("parse keymap");
    s.keymap = Keymap::defaults().with_user(user);
    let custom_out = render(&s, 100, 30).1;
    assert!(
        custom_out.contains(" Connections (Alt+1) "),
        "missing remapped title in:\n{custom_out}"
    );
    assert!(
        custom_out.contains(" Schema ") && !custom_out.contains("Schema (F2)"),
        "expected unbound Schema title without (F2) in:\n{custom_out}"
    );
}
