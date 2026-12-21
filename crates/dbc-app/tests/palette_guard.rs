use std::time::Instant;

use datagear::AccessMode;
use datapack::guard::App;
use dbc_app::command::{Args, CommandId};
use dbc_app::editor::TabOrigin;
use dbc_app::input::{Key, KeyCode};
use dbc_app::keymap::{Binding, BindingAction, Keymap, parse_context, parse_keys};
use dbc_app::palette::{PaletteForm, PaletteState};
use dbc_app::{Conn, ConnInfo, Effect, Focus, Level, Message, Overlay, State, update};

#[derive(Clone, Copy, Debug)]
enum Entry {
    CommandLine(&'static str),
    Fuzzy(&'static str, &'static str),
    UserBinding(&'static str, CommandId, &'static str),
}

fn t0() -> Instant {
    Instant::now()
}

fn key(spec: &str) -> Message {
    Message::Key(Key::parse(spec).unwrap_or_else(|e| panic!("invalid key {spec:?}: {e}")))
}

fn type_str(s: &mut State, text: &str) {
    for ch in text.chars() {
        let _ = update(s, Message::Key(Key::plain(KeyCode::Char(ch))), t0());
    }
}

fn connected_state(mode: AccessMode, max_mode: AccessMode) -> State {
    let mut s = State::new(vec![], App::Studio);
    s.focus = Focus::Editor;
    s.conn = Conn::Connected(ConnInfo {
        profile: "prod".into(),
        driver: "postgres".into(),
        environment: Some("production".into()),
        mode,
        max_mode,
    });
    s
}

fn connected_with_text(sql: &str) -> State {
    let mut s = connected_state(AccessMode::View, AccessMode::Admin);
    let _ = s.open_tab("q.sql".into(), sql.into(), TabOrigin::Scratch);
    s
}

fn current_mode(s: &State) -> AccessMode {
    match &s.conn {
        Conn::Connected(info) => info.mode,
        other => panic!("expected connected state, got {other:?}"),
    }
}

fn palette(s: &State) -> &PaletteState {
    match &s.overlay {
        Overlay::Palette(p) => p,
        other => panic!("expected palette overlay, got {other:?}"),
    }
}

fn drive(s: &mut State, entry: Entry) -> Vec<Effect> {
    match entry {
        Entry::CommandLine(line) => {
            let _ = update(
                s,
                Message::OpenPalette {
                    prefill: line.to_owned(),
                },
                t0(),
            );
            update(s, key("enter"), t0())
        }
        Entry::Fuzzy(query, arg) => {
            let _ = update(s, key("ctrl-shift-p"), t0());
            type_str(s, query);
            let _ = update(s, key("enter"), t0());
            assert_eq!(palette(s).form, PaletteForm::CommandLine);
            type_str(s, arg);
            update(s, key("enter"), t0())
        }
        Entry::UserBinding(chord, cmd, arg) => {
            let binding = Binding {
                context: parse_context("true").unwrap_or_else(|e| panic!("context: {e}")),
                keys: parse_keys(chord).unwrap_or_else(|e| panic!("keys: {e}")),
                action: BindingAction::Command(
                    cmd,
                    Args {
                        bang: false,
                        values: vec![arg.to_owned()],
                    },
                ),
            };
            s.keymap = Keymap::from_registry().with_user(vec![binding]);
            update(s, key(chord), t0())
        }
    }
}

#[test]
fn mode_admin_from_every_entry_point_confirms() {
    for entry in [
        Entry::CommandLine(":mode admin"),
        Entry::Fuzzy("mode", "admin"),
        Entry::UserBinding("ctrl-alt-a", CommandId::Mode, "admin"),
    ] {
        let label = format!("{entry:?}");
        let mut s = connected_state(AccessMode::View, AccessMode::Admin);
        let fx = drive(&mut s, entry);
        assert!(
            matches!(&s.overlay, Overlay::Confirm(c) if c.to == AccessMode::Admin),
            "{label}: got {:?}",
            s.overlay
        );
        assert!(
            !fx.iter().any(|e| matches!(e, Effect::SwitchMode { .. })),
            "{label}: emitted SwitchMode directly"
        );
        assert_eq!(current_mode(&s), AccessMode::View, "{label}");
    }
}

#[test]
fn run_from_palette_equals_key_run() {
    let mut a = connected_with_text("DELETE FROM t");
    let mut b = a.clone();
    let fa = drive(&mut a, Entry::CommandLine(":run"));
    let fb = update(&mut b, key("f5"), t0());
    assert_eq!(fa, fb);
}

#[test]
fn mode_above_ceiling_is_refused_with_message() {
    let mut s = connected_state(AccessMode::View, AccessMode::Edit);
    let fx = drive(&mut s, Entry::CommandLine(":mode admin"));
    assert!(fx.is_empty());
    assert!(matches!(s.overlay, Overlay::None));
    let msg = s
        .status
        .message
        .as_ref()
        .unwrap_or_else(|| panic!("expected status error"));
    assert_eq!(msg.level, Level::Error);
    assert!(msg.text.contains("ceiling"), "unexpected msg: {}", msg.text);
}
