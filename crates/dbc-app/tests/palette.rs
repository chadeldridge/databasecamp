use std::time::Instant;

use datagear::AccessMode;
use datapack::guard::App;
use dbc_app::command::CommandId;
use dbc_app::input::Key;
use dbc_app::keymap::Context;
use dbc_app::palette::{PaletteForm, fuzzy, rank_commands};
use dbc_app::{Conn, ConnInfo, Focus, Message, Overlay, OverlayKind, State, update};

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
    let _ = update(&mut s, key("enter"), t0());
    assert!(!s.vim_mode());
    assert!(matches!(s.overlay, Overlay::None));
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
