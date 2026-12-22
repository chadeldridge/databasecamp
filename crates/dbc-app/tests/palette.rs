use std::path::Path;
use std::time::Instant;

use datagear::{AccessMode, TlsMode};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::guard::App;
use dbc_app::command::{CommandError, CommandId};
use dbc_app::editor::EditorTabsMsg;
use dbc_app::input::Key;
use dbc_app::keymap::Context;
use dbc_app::palette::cmdline::{CmdlineError, Dispatch, dispatch, parse_line};
use dbc_app::palette::complete::{Completion, complete};
use dbc_app::palette::ex::{Addr, RangeSpec};
use dbc_app::palette::{PaletteForm, PaletteState, fuzzy, rank_commands};
use dbc_app::{Conn, ConnInfo, Effect, Focus, Message, Overlay, OverlayKind, State, update};

fn t0() -> Instant {
    Instant::now()
}

fn key(spec: &str) -> Message {
    Message::Key(Key::parse(spec).unwrap_or_else(|e| panic!("invalid key {spec:?}: {e}")))
}

fn test_state(vim: bool) -> State {
    let mut s = State::new(vec![], App::Studio);
    s.set_vim_mode(vim);
    s.focus = Focus::Editor;
    s
}

fn open_palette() -> State {
    let mut s = test_state(true);
    let _ = update(&mut s, key("ctrl-shift-p"), t0());
    s
}

fn type_str(s: &mut State, text: &str) {
    for ch in text.chars() {
        let _ = update(
            s,
            Message::Key(Key::plain(dbc_app::input::KeyCode::Char(ch))),
            t0(),
        );
    }
}

fn ctx_editor(connected: bool) -> Context {
    Context {
        focus: Focus::Editor,
        overlay: OverlayKind::None,
        vim: None,
        connected,
    }
}

#[test]
fn fuzzy_rank_is_generic() {
    let ranked = fuzzy::rank("tgv", &["run", "toggle-vim"]);
    assert_eq!(ranked.first().map(|&(i, _)| i), Some(1));
    assert_eq!(fuzzy::rank("", &["a", "b"]), vec![(0, 0), (1, 0)]);
    assert!(fuzzy::rank("zzzzzz", &["run", "quit"]).is_empty());
}

#[test]
fn ctrl_shift_p_opens_fuzzy_palette_with_vim_off_and_on() {
    for vim in [false, true] {
        let mut s = test_state(vim);
        let _ = update(&mut s, key("ctrl-shift-p"), t0());
        let Overlay::Palette(p) = &s.overlay else {
            panic!("expected palette overlay");
        };
        assert_eq!(p.form, PaletteForm::Fuzzy);
        assert_eq!(p.input, "");
        assert_eq!(s.overlay_kind(), OverlayKind::Palette);
    }
}

#[test]
fn colon_in_normal_and_visual_prefills() {
    let mut s = test_state(true);
    let _ = update(&mut s, key(":"), t0());
    assert!(matches!(
        &s.overlay,
        Overlay::Palette(p) if p.input == ":" && p.form == PaletteForm::CommandLine
    ));

    let mut s = test_state(true);
    let _ = update(&mut s, key("V"), t0());
    let _ = update(&mut s, key(":"), t0());
    assert!(matches!(
        &s.overlay,
        Overlay::Palette(p) if p.input == ":'<,'>" && p.form == PaletteForm::CommandLine
    ));
}

#[test]
fn typing_colon_first_switches_to_command_line() {
    let mut s = open_palette();
    let _ = update(&mut s, key(":"), t0());
    assert!(matches!(
        &s.overlay,
        Overlay::Palette(p) if p.form == PaletteForm::CommandLine && p.input == ":"
    ));
}

#[test]
fn fuzzy_matches_name_and_description() {
    let s = test_state(false);
    let items = rank_commands("tgvim", &ctx_editor(false), &s);
    assert_eq!(items.first().map(|i| i.id), Some(CommandId::ToggleVim));
    let items = rank_commands("disconnect from", &ctx_editor(false), &s);
    assert_eq!(items.first().map(|i| i.id), Some(CommandId::Disconnect));
    assert!(items.first().is_some_and(|i| !i.match_indices.is_empty()));
}

#[test]
fn unavailable_items_sort_after_available_and_show_error_on_enter() {
    let mut s = test_state(false);
    let items = rank_commands("", &ctx_editor(false), &s);
    let first_unavail = items.iter().position(|i| !i.available);
    let last_avail = items.iter().rposition(|i| i.available);
    assert!(first_unavail.is_some() && last_avail.is_some());
    assert!(last_avail < first_unavail);

    let _ = update(&mut s, key("ctrl-shift-p"), t0());
    type_str(&mut s, "disconnect");
    let _ = update(&mut s, key("enter"), t0());
    assert!(matches!(
        &s.overlay,
        Overlay::Palette(p) if p.error.as_deref().is_some_and(|e| e.contains("not available"))
    ));

    s.overlay = Overlay::None;
    s.conn = Conn::Connected(ConnInfo {
        profile: "dev".into(),
        driver: "postgres".into(),
        environment: None,
        mode: AccessMode::View,
        max_mode: AccessMode::Edit,
    });
    let connected_items = rank_commands("disconnect", &ctx_editor(true), &s);
    assert!(
        connected_items
            .iter()
            .any(|i| i.id == CommandId::Disconnect && i.available)
    );
}

#[test]
fn enter_runs_selected_through_update() {
    let mut s = open_palette();
    assert!(s.vim_mode());
    type_str(&mut s, "toggle vim");
    let fx = update(&mut s, key("enter"), t0());
    assert!(!s.vim_mode());
    assert!(matches!(s.overlay, Overlay::None));
    assert!(fx.contains(&Effect::SaveSettings(s.settings.clone())));
}

#[test]
fn enter_on_command_with_required_args_switches_to_command_line() {
    let mut s = open_palette();
    type_str(&mut s, "mode");
    let _ = update(&mut s, key("enter"), t0());
    assert!(matches!(
        &s.overlay,
        Overlay::Palette(p) if p.form == PaletteForm::CommandLine && p.input == ":mode "
    ));
}

#[test]
fn navigation_esc_and_backspace_on_empty() {
    let mut s = open_palette();
    let _ = update(&mut s, key("down"), t0());
    assert!(matches!(&s.overlay, Overlay::Palette(p) if p.selected == 1));
    let _ = update(&mut s, key("ctrl-n"), t0());
    assert!(matches!(&s.overlay, Overlay::Palette(p) if p.selected == 2));
    let _ = update(&mut s, key("up"), t0());
    assert!(matches!(&s.overlay, Overlay::Palette(p) if p.selected == 1));
    let _ = update(&mut s, key("ctrl-p"), t0());
    assert!(matches!(&s.overlay, Overlay::Palette(p) if p.selected == 0));
    let _ = update(&mut s, key("backspace"), t0());
    assert!(matches!(s.overlay, Overlay::None));

    let mut s = open_palette();
    let _ = update(&mut s, key("escape"), t0());
    assert!(matches!(s.overlay, Overlay::None));
}

#[test]
fn colon_types_a_colon_with_vim_off() {
    let mut s = test_state(false);
    let _ = update(&mut s, key(":"), t0());
    assert!(matches!(s.overlay, Overlay::None));
    assert!(s.editor.current().buffer.text().ends_with(':'));
}

#[test]
fn scout_filters_mode_command_out_of_palette() {
    let s = State::new(vec![], App::Scout);
    let items = rank_commands("", &ctx_editor(false), &s);
    assert!(items.iter().all(|i| i.id != CommandId::Mode));
}

fn open_palette_with(prefill: &str) -> State {
    let mut s = test_state(true);
    let _ = update(
        &mut s,
        Message::OpenPalette {
            prefill: prefill.to_owned(),
        },
        t0(),
    );
    s
}

#[test]
fn parses_names_bang_and_quoted_args() {
    let p = parse_line(r#"export! csv "/tmp/my out.csv""#).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p.range, None);
    assert_eq!(p.name, "export");
    assert!(p.bang);
    assert_eq!(p.args, vec!["csv", "/tmp/my out.csv"]);

    let p2 = parse_line("  mode   edit ").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p2.args, vec!["edit"]);

    let p3 = parse_line(r#"open 'a b.sql' "c \"d\".sql""#).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p3.args, vec!["a b.sql", r#"c "d".sql"#]);

    assert_eq!(parse_line("  "), Err(CmdlineError::Empty));
    assert_eq!(
        parse_line(r#"e "unclosed"#),
        Err(CmdlineError::UnterminatedQuote)
    );
    assert_eq!(
        parse_line(r#"e "trail\"#),
        Err(CmdlineError::TrailingBackslash)
    );
}

#[test]
fn aliases_dispatch_like_names() {
    assert!(matches!(
        dispatch(&parse_line("r").unwrap_or_else(|e| panic!("{e}"))),
        Ok(Dispatch::App(Message::Run))
    ));
    assert!(matches!(
        dispatch(&parse_line("run").unwrap_or_else(|e| panic!("{e}"))),
        Ok(Dispatch::App(Message::Run))
    ));
    assert!(matches!(
        dispatch(&parse_line("q").unwrap_or_else(|e| panic!("{e}"))),
        Ok(Dispatch::App(Message::Tabs(EditorTabsMsg::Close)))
    ));
    assert!(matches!(
        dispatch(&parse_line("qa").unwrap_or_else(|e| panic!("{e}"))),
        Ok(Dispatch::App(Message::Quit))
    ));
    assert!(matches!(
        dispatch(&parse_line("w").unwrap_or_else(|e| panic!("{e}"))),
        Ok(Dispatch::App(Message::SaveScript(None)))
    ));
}

#[test]
fn unknown_command_stays_open_with_error() {
    let mut s = open_palette_with(":frobnicate");
    let _ = update(&mut s, key("enter"), t0());
    assert!(matches!(
        &s.overlay,
        Overlay::Palette(p) if p.error.as_deref() == Some("unknown command `frobnicate`")
    ));
}

#[test]
fn open_file_effect_and_result() {
    let mut s = open_palette_with(":e /tmp/q.sql");
    let fx = update(&mut s, key("enter"), t0());
    assert_eq!(
        fx,
        vec![Effect::OpenFile(Path::new("/tmp/q.sql").to_owned())]
    );
    assert!(matches!(s.overlay, Overlay::None));

    let _ = update(
        &mut s,
        Message::FileOpened {
            path: "/tmp/q.sql".into(),
            text: "SELECT 1".into(),
        },
        t0(),
    );
    assert_eq!(s.editor.current().buffer.text(), "SELECT 1");
    assert_eq!(s.editor.current_title(), "q.sql");
}

#[test]
fn app_command_rejects_range() {
    let p = parse_line("1,3run").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p.range, Some(RangeSpec::Two(Addr::Line(1), Addr::Line(3))));
    assert_eq!(p.name, "run");
    assert!(matches!(
        dispatch(&p),
        Err(CommandError::Unavailable(msg)) if msg.contains("takes no range")
    ));
}

#[test]
fn save_script_on_scratch_without_name_errors() {
    let mut s = open_palette_with(":w");
    let fx = update(&mut s, key("enter"), t0());
    assert!(fx.is_empty());
    assert!(matches!(s.overlay, Overlay::None));
    assert_eq!(
        s.status.message.as_ref().map(|m| m.text.as_str()),
        Some("save-script needs a name, e.g. :w personal/report.sql")
    );
}

fn profile_named(name: &str) -> ConnectionProfile {
    ConnectionProfile {
        name: name.to_owned(),
        driver: "postgres".to_owned(),
        host: Some("localhost".to_owned()),
        port: None,
        database: Some("db".to_owned()),
        user: Some("u".to_owned()),
        environment: None,
        default_mode: AccessMode::View,
        max_mode: AccessMode::Admin,
        db_guard: true,
        tls: TlsMode::VerifyFull,
        credential: CredentialRef::None,
        mode_credentials: std::collections::BTreeMap::new(),
        ssh: None,
        history: true,
    }
}

fn st_with(names: &[&str]) -> State {
    State::new(
        names.iter().map(|n| profile_named(n)).collect(),
        App::Studio,
    )
}

fn connected_with_max(max_mode: AccessMode) -> State {
    let mut s = State::new(vec![], App::Studio);
    s.conn = Conn::Connected(ConnInfo {
        profile: "dev".into(),
        driver: "postgres".into(),
        environment: None,
        mode: AccessMode::View,
        max_mode,
    });
    s
}

fn palette(s: &State) -> &PaletteState {
    match &s.overlay {
        Overlay::Palette(p) => p,
        other => panic!("expected palette overlay, got {other:?}"),
    }
}

#[test]
fn completes_command_names() {
    let s = State::new(vec![], App::Studio);
    assert_eq!(
        complete("tog", &s),
        Completion::Candidates(vec!["toggle-vim".into()])
    );
    let scout = State::new(vec![], App::Scout);
    assert_eq!(complete("mod", &scout), Completion::Candidates(vec![]));
}

#[test]
fn completes_connections() {
    let s = st_with(&["prod", "prod-replica", "dev"]);
    assert_eq!(
        complete("connect pr", &s),
        Completion::Candidates(vec!["prod".into(), "prod-replica".into()])
    );
}

#[test]
fn modes_capped_by_ceiling() {
    assert_eq!(
        complete("mode ", &connected_with_max(AccessMode::Edit)),
        Completion::Candidates(vec!["view".into(), "edit".into()])
    );
    assert_eq!(
        complete("mode ", &connected_with_max(AccessMode::Manage)),
        Completion::Candidates(vec!["view".into(), "manage".into()])
    );
    assert_eq!(
        complete("mode ", &State::new(vec![], App::Studio)),
        Completion::Candidates(vec![
            "view".into(),
            "edit".into(),
            "manage".into(),
            "admin".into(),
        ])
    );
}

#[test]
fn completes_other_arg_kinds() {
    let s = State::new(vec![], App::Studio);
    assert_eq!(
        complete("focus ", &s),
        Completion::Candidates(vec![
            "connections".into(),
            "schema".into(),
            "editor".into(),
            "grid".into(),
        ])
    );
    assert_eq!(
        complete("export ", &s),
        Completion::Candidates(vec!["csv".into()])
    );
    assert_eq!(
        complete("set vim", &s),
        Completion::Candidates(vec!["vim_mode".into()])
    );
}

#[test]
fn paths_go_through_effect() {
    let s = State::new(vec![], App::Studio);
    assert_eq!(
        complete("e ~/sq", &s),
        Completion::NeedsPath {
            prefix: "~/sq".into()
        }
    );
    assert_eq!(
        complete("export csv /tmp/o", &s),
        Completion::NeedsPath {
            prefix: "/tmp/o".into()
        }
    );
}

#[test]
fn tab_inserts_common_prefix_then_cycles() {
    let mut s = st_with(&["prod", "prod-replica", "dev"]);
    let _ = update(
        &mut s,
        Message::OpenPalette {
            prefill: ":connect pr".into(),
        },
        t0(),
    );
    let _ = update(&mut s, key("tab"), t0());
    assert_eq!(palette(&s).input, ":connect prod");
    assert_eq!(palette(&s).completions, vec!["prod", "prod-replica"]);

    let _ = update(&mut s, key("tab"), t0());
    assert_eq!(palette(&s).input, ":connect prod");

    let _ = update(&mut s, key("tab"), t0());
    assert_eq!(palette(&s).input, ":connect prod-replica");
}

#[test]
fn tab_on_path_emits_effect_and_applies_reply() {
    let mut s = open_palette_with(":e /tmp/sq");
    let fx = update(&mut s, key("tab"), t0());
    assert_eq!(
        fx,
        vec![Effect::CompletePath {
            prefix: "/tmp/sq".into()
        }]
    );
    let _ = update(
        &mut s,
        Message::PathCompletions {
            prefix: "/tmp/sq".into(),
            entries: vec!["/tmp/sql-a/".into(), "/tmp/sql-b.sql".into()],
        },
        t0(),
    );
    assert_eq!(palette(&s).input, ":e /tmp/sql-");
    assert_eq!(
        palette(&s).completions,
        vec!["/tmp/sql-a/", "/tmp/sql-b.sql"]
    );
    let _ = update(&mut s, key("tab"), t0());
    assert_eq!(palette(&s).input, ":e /tmp/sql-a/");
}

#[test]
fn info_overlay_context_and_dismiss() {
    use dbc_app::keymap::parse_context;

    let expr = parse_context("info").unwrap_or_else(|e| panic!("{e}"));
    let ctx = Context {
        focus: Focus::Editor,
        overlay: OverlayKind::Info,
        vim: None,
        connected: false,
    };
    assert!(expr.matches(&ctx));
    assert!(!expr.matches(&ctx_editor(false)));

    for dismiss in ["escape", "enter", "q"] {
        let mut s = test_state(true);
        s.overlay = Overlay::Info {
            title: "Help".into(),
            body: "Summary".into(),
        };
        assert_eq!(s.overlay_kind(), OverlayKind::Info);
        let _ = update(&mut s, key("j"), t0());
        assert_eq!(s.overlay_kind(), OverlayKind::Info);
        let _ = update(&mut s, key(dismiss), t0());
        assert!(matches!(s.overlay, Overlay::None));
    }
}
