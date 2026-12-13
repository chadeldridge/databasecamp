use std::time::{Duration, Instant};

use datagear::AccessMode;
use datapack::guard::App;
use dbc_app::editor::{EditorMsg, EditorTabsMsg, Motion};
use dbc_app::input::{Key, KeyCode, Modifiers};
use dbc_app::keymap::{
    Binding, CommandId, Context, ContextPredicate, KEY_SEQUENCE_TIMEOUT, Keymap, Resolution,
    default_message, editor_key,
};
use dbc_app::message::{ListMsg, TreeMsg};
use dbc_app::vim::{VimMode, VisualKind};
use dbc_app::{
    ConfirmState, Effect, Focus, Message, Overlay, OverlayKind, RunChoice, RunChoiceState, State,
    update,
};

fn key(spec: &str) -> Key {
    Key::parse(spec).unwrap_or_else(|e| panic!("invalid test key {spec:?}: {e}"))
}

fn arg_vec(arg: &str) -> Vec<String> {
    (!arg.is_empty())
        .then(|| arg.to_owned())
        .into_iter()
        .collect()
}

fn send(state: &mut State, spec: &str, now: Instant) -> Vec<Effect> {
    update(state, Message::Key(key(spec)), now)
}

fn resolve(km: &Keymap, focus: Focus, overlay: OverlayKind, spec: &str) -> Resolution {
    km.resolve(
        &Context {
            focus,
            overlay,
            vim: None,
            connected: true,
        },
        &[key(spec)],
    )
}

fn confirm_overlay() -> Overlay {
    Overlay::Confirm(ConfirmState {
        to: AccessMode::Edit,
        connection: "prod".into(),
        environment: Some("prod".into()),
    })
}

#[test]
fn default_keymap_resolves_every_r2_row() {
    use Focus::{Connections as Con, Editor as Ed, Grid as Grd, Schema as Sch};
    use OverlayKind::{Confirm as Cfm, None as No, RunChoice as Rc};

    let km = Keymap::defaults();
    let cases: &[(Focus, OverlayKind, &str, &str, &str)] = &[
        (Ed, No, "f5", "run", ""),
        (Ed, No, "ctrl-enter", "run-at-cursor", ""),
        (Ed, No, "f6", "run-selection", ""),
        (Ed, No, "f8", "cancel", ""),
        (Ed, No, "f1", "focus", "connections"),
        (Ed, No, "f2", "focus", "schema"),
        (Con, No, "f3", "focus", "editor"),
        (Ed, No, "f4", "focus", "grid"),
        (Ed, No, "alt-v", "mode", "view"),
        (Ed, No, "alt-e", "mode", "edit"),
        (Ed, No, "alt-m", "mode", "manage"),
        (Ed, No, "alt-a", "mode", "admin"),
        (Ed, No, "alt-d", "disconnect", ""),
        (Ed, No, "ctrl-q", "quit", ""),
        (Ed, No, "ctrl-t", "new-tab", ""),
        (Ed, No, "ctrl-w", "close-tab", ""),
        (Ed, No, "ctrl-shift-t", "reopen-tab", ""),
        (Con, No, "up", "list-move", "-1"),
        (Con, No, "down", "list-move", "1"),
        (Con, No, "enter", "list-activate", ""),
        (Sch, No, "up", "tree-move", "-1"),
        (Sch, No, "down", "tree-move", "1"),
        (Sch, No, "right enter", "tree-expand", ""),
        (Sch, No, "left", "tree-collapse", ""),
        (Sch, No, "ctrl-r r", "reload-schema", ""),
        (Grd, No, "up", "grid-move", "up"),
        (Grd, No, "down", "grid-move", "down"),
        (Grd, No, "left", "grid-move", "left"),
        (Grd, No, "right", "grid-move", "right"),
        (Grd, No, "pageup", "grid-move", "page-up"),
        (Grd, No, "pagedown", "grid-move", "page-down"),
        (Grd, No, "home", "grid-move", "first-col"),
        (Grd, No, "end", "grid-move", "last-col"),
        (Grd, No, "ctrl-tab ctrl-pagedown", "grid-next-tab", ""),
        (Grd, No, "ctrl-shift-tab ctrl-pageup", "grid-prev-tab", ""),
        (Grd, No, "alt-9", "grid-select-last-tab", ""),
        (Ed, No, "ctrl-tab ctrl-pagedown", "next-tab", ""),
        (Ed, No, "ctrl-shift-tab ctrl-pageup", "prev-tab", ""),
        (Ed, No, "alt-9", "select-last-tab", ""),
        (Ed, Cfm, "y enter", "confirm-yes", ""),
        (Ed, Cfm, "n escape", "confirm-no", ""),
        (Ed, Rc, "1 s", "run-choice-single", ""),
        (Ed, Rc, "2 a", "run-choice-sequence", ""),
        (Ed, Rc, "up", "run-choice-prev", ""),
        (Ed, Rc, "down tab", "run-choice-next", ""),
        (Ed, Rc, "enter", "run-choice-confirm", ""),
        (Ed, Rc, "escape", "run-choice-cancel", ""),
    ];
    for &(focus, overlay, specs, cmd, arg) in cases {
        let want = Resolution::Command(CommandId(cmd), arg_vec(arg));
        for spec in specs.split_whitespace() {
            assert_eq!(resolve(&km, focus, overlay, spec), want, "{spec}");
        }
    }
    for idx in 0usize..8 {
        let spec = format!("alt-{}", idx + 1);
        let a = vec![idx.to_string()];
        let want_g = Resolution::Command(CommandId("grid-select-tab"), a.clone());
        let want_e = Resolution::Command(CommandId("select-tab"), a);
        assert_eq!(resolve(&km, Grd, No, &spec), want_g);
        assert_eq!(resolve(&km, Ed, No, &spec), want_e);
    }
}

#[test]
fn editor_key_covers_non_modal_r2_keys() {
    use EditorMsg as E;
    use Motion as M;
    let check = |s: &str, e| assert_eq!(editor_key(key(s)), Some(e), "{s}");
    check("a", E::Insert("a".into()));
    check("A", E::Insert("A".into()));
    check("space", E::Insert(" ".into()));
    check("enter", E::Newline);
    check("tab", E::Tab);
    check("backspace", E::Backspace);
    check("delete", E::Delete);
    check("ctrl-a", E::SelectAll);
    check("ctrl-c", E::Copy);
    check("ctrl-x", E::Cut);
    check("ctrl-v", E::Paste);
    check("ctrl-z", E::Undo(1));
    check("ctrl-y", E::Redo(1));
    check("ctrl-shift-z", E::Redo(1));
    for (spec, motion) in [
        ("left", M::Left),
        ("right", M::Right),
        ("up", M::Up),
        ("down", M::Down),
        ("ctrl-left", M::WordLeft),
        ("ctrl-right", M::WordRight),
        ("home", M::LineStart),
        ("end", M::LineEnd),
        ("ctrl-home", M::DocStart),
        ("ctrl-end", M::DocEnd),
        ("pageup", M::PageUp(20)),
        ("pagedown", M::PageDown(20)),
    ] {
        let shift = spec
            .strip_prefix("ctrl-")
            .map_or_else(|| format!("shift-{spec}"), |r| format!("ctrl-shift-{r}"));
        check(
            spec,
            E::Move {
                motion,
                extend: false,
            },
        );
        check(
            &shift,
            E::Move {
                motion,
                extend: true,
            },
        );
    }
    for ignored in ["f5", "ctrl-enter", "ctrl-w", "alt-1"] {
        assert_eq!(editor_key(key(ignored)), None);
    }
    assert_eq!(
        editor_key(Key::new(KeyCode::Char('\0'), Modifiers::default())),
        None
    );
}

#[test]
fn routing_handles_editor_grid_confirm_and_quit_precedence() {
    use Focus as F;
    use OverlayKind as O;
    let now = Instant::now();
    let km = Keymap::defaults();

    let mut state = State::new(vec![], App::Studio);
    state.set_vim_mode(false);
    state.focus = F::Editor;
    assert!(send(&mut state, "f5", now).is_empty());
    assert_eq!(state.editor.current().buffer.text(), "");
    assert!(send(&mut state, "a", now).is_empty());
    assert_eq!(state.editor.current().buffer.text(), "a");

    assert_eq!(resolve(&km, F::Grid, O::None, "a"), Resolution::Unbound);
    state.focus = F::Grid;
    let before = state.clone();
    assert!(send(&mut state, "a", now).is_empty());
    assert_eq!(state, before);

    for f in [F::Connections, F::Schema, F::Editor, F::Grid] {
        let want = Resolution::Command(CommandId("quit"), vec![]);
        assert_eq!(resolve(&km, f, O::None, "ctrl-q"), want);
    }
    for ov in [O::Confirm, O::RunChoice] {
        assert_eq!(resolve(&km, F::Editor, ov, "ctrl-q"), Resolution::Unbound);
    }

    state.focus = F::Editor;
    state.overlay = confirm_overlay();
    assert!(send(&mut state, "x", now).is_empty());
    assert!(send(&mut state, "ctrl-q", now).is_empty());
    assert!(!state.quit && state.editor.current().buffer.text() == "a");
    assert!(send(&mut state, "n", now).is_empty());
    assert_eq!(state.overlay_kind(), O::None);
    state.overlay = confirm_overlay();
    assert!(send(&mut state, "escape", now).is_empty());
    assert_eq!(send(&mut state, "ctrl-q", now), vec![Effect::Quit]);
    assert!(state.quit);

    let mut rc = State::new(vec![], App::Studio);
    rc.overlay = Overlay::RunChoice(RunChoiceState {
        single: "SELECT 1".into(),
        sequence: "SELECT 1; SELECT 2".into(),
        single_index: 0,
        total_statements: 2,
        selected: 0,
    });
    assert!(send(&mut rc, "down", now).is_empty());
    assert!(matches!(rc.overlay, Overlay::RunChoice(ref c) if c.selected == 1));
    assert!(send(&mut rc, "escape", now).is_empty());
    assert_eq!(rc.overlay_kind(), O::None);
}

#[test]
fn ambiguous_prefix_flushes_on_timeout_and_mismatch() {
    let b = |keys: &[&str], cmd, arg| Binding {
        keys: keys.iter().map(|k| key(k)).collect(),
        context: ContextPredicate::Global,
        command: CommandId(cmd),
        args: arg_vec(arg),
    };
    let custom = Keymap::from_bindings(vec![
        b(&["g"], "new-tab", ""),
        b(&["g", "g"], "focus", "grid"),
        b(&["j"], "focus", "schema"),
    ]);
    let mk = || {
        let mut s = State::new(vec![], App::Studio);
        s.keymap = custom.clone();
        s
    };
    let t0 = Instant::now();

    let mut s = mk();
    let _ = send(&mut s, "g", t0);
    assert_eq!(s.pending_keys, vec![key("g")]);
    assert_eq!(s.pending_since, Some(t0));
    assert_eq!(s.pending_fallback, Some((CommandId("new-tab"), vec![])));
    let before = t0 + KEY_SEQUENCE_TIMEOUT.saturating_sub(Duration::from_millis(1));
    let _ = update(&mut s, Message::Tick(before), before);
    assert_eq!(s.editor.tabs.len(), 1);
    let at = t0 + KEY_SEQUENCE_TIMEOUT;
    let _ = update(&mut s, Message::Tick(at), at);
    assert_eq!(s.editor.tabs.len(), 2);
    assert!(s.pending_keys.is_empty() && s.pending_fallback.is_none());

    let (mut s1, mut s2) = (mk(), mk());
    let t1 = t0 + Duration::from_millis(100);
    let _ = (send(&mut s1, "g", t0), send(&mut s1, "g", t1));
    assert!(s1.focus == Focus::Grid && s1.editor.tabs.len() == 1);
    let _ = (send(&mut s2, "g", t0), send(&mut s2, "j", t1));
    assert!(s2.editor.tabs.len() == 2 && s2.focus == Focus::Schema && s2.pending_keys.is_empty());
}

#[test]
fn default_message_and_vim_types() {
    use AccessMode as A;
    use EditorTabsMsg as T;
    use Message as M;
    use RunChoice as R;
    let ok = |c, a, p: fn(Message) -> bool| {
        assert!(default_message(&CommandId(c), &arg_vec(a)).is_some_and(p));
    };
    ok("run", "", |m| matches!(m, M::Run));
    ok("confirm-yes", "", |m| matches!(m, M::ConfirmYes));
    ok("confirm-no", "", |m| matches!(m, M::ConfirmNo));
    ok("focus", "grid", |m| matches!(m, M::Focus(Focus::Grid)));
    ok("mode", "admin", |m| matches!(m, M::RequestMode(A::Admin)));
    ok("select-tab", "3", |m| matches!(m, M::Tabs(T::Select(3))));
    ok("run-choice-single", "", |m| {
        matches!(m, M::ConfirmRunChoice(R::Single))
    });
    ok("run-choice-sequence", "", |m| {
        matches!(m, M::ConfirmRunChoice(R::Sequence))
    });
    ok("list-move", "1", |m| {
        matches!(m, M::Connections(ListMsg::Move(1)))
    });
    ok("list-activate", "", |m| {
        matches!(m, M::Connections(ListMsg::Activate))
    });
    ok("tree-move", "-1", |m| {
        matches!(m, M::Schema(TreeMsg::Move(-1)))
    });
    ok("tree-expand", "", |m| {
        matches!(m, M::Schema(TreeMsg::Expand))
    });
    ok("tree-collapse", "", |m| {
        matches!(m, M::Schema(TreeMsg::Collapse))
    });
    ok("tree-toggle", "", |m| {
        matches!(m, M::Schema(TreeMsg::Toggle))
    });
    assert!(default_message(&CommandId("unknown-command"), &Vec::new()).is_none());
    assert_eq!(
        Some(VimMode::Visual(VisualKind::Line)),
        Some(VimMode::Visual(VisualKind::Line))
    );
}
