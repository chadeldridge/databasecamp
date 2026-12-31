use std::time::{Duration, Instant};

use datagear::AccessMode;
use datapack::guard::App;
use dbc_app::command::{self, REGISTRY};
use dbc_app::editor::{EditorMsg, EditorTabsMsg, Motion};
use dbc_app::input::{Key, KeyCode, Modifiers};
use dbc_app::keymap::{
    Args, Binding, BindingAction, CommandId, Context, ContextExpr, KEY_SEQUENCE_TIMEOUT, Keymap,
    Resolution, editor_key, parse_context, parse_keys,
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

fn cmd_args(arg: &str) -> Args {
    let values = (!arg.is_empty())
        .then(|| arg.to_owned())
        .into_iter()
        .collect();
    Args {
        bang: false,
        values,
    }
}

fn cmd_id(name: &str) -> CommandId {
    command::lookup(name)
        .unwrap_or_else(|| panic!("unknown command {name}"))
        .id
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
        let want = Resolution::Command(cmd_id(cmd), cmd_args(arg));
        for spec in specs.split_whitespace() {
            assert_eq!(resolve(&km, focus, overlay, spec), want, "{spec}");
        }
    }
    for idx in 0usize..8 {
        let spec = format!("alt-{}", idx + 1);
        let a = Args {
            bang: false,
            values: vec![idx.to_string()],
        };
        assert_eq!(
            resolve(&km, Grd, No, &spec),
            Resolution::Command(CommandId::GridSelectTab, a.clone())
        );
        assert_eq!(
            resolve(&km, Ed, No, &spec),
            Resolution::Command(CommandId::SelectTab, a)
        );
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
        let want = Resolution::Command(CommandId::Quit, Args::default());
        assert_eq!(resolve(&km, f, O::None, "ctrl-q"), want);
    }
    for ov in [O::Confirm, O::RunChoice, O::Palette] {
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
    let b = |keys: &str, cmd, arg| Binding {
        keys: parse_keys(keys).unwrap_or_else(|e| panic!("{e}")),
        context: parse_context("true").unwrap_or_else(|e| panic!("{e}")),
        action: BindingAction::Command(cmd_id(cmd), cmd_args(arg)),
    };
    let custom = Keymap::from_bindings(vec![
        b("g", "new-tab", ""),
        b("g g", "focus", "grid"),
        b("j", "focus", "schema"),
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
    assert_eq!(
        s.pending_fallback,
        Some((CommandId::NewTab, Args::default()))
    );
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
        assert!(command::to_message(cmd_id(c), &cmd_args(a)).is_ok_and(p));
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
    assert!(command::lookup("unknown-command").is_none());
    assert_eq!(
        Some(VimMode::Visual(VisualKind::Line)),
        Some(VimMode::Visual(VisualKind::Line))
    );
}

fn sample_contexts() -> Vec<Context> {
    let mut out = Vec::new();
    for overlay in [
        OverlayKind::None,
        OverlayKind::Confirm,
        OverlayKind::RunChoice,
        OverlayKind::Palette,
    ] {
        for focus in [
            Focus::Connections,
            Focus::Schema,
            Focus::Editor,
            Focus::Grid,
        ] {
            for vim in [
                None,
                Some(VimMode::Normal),
                Some(VimMode::Insert),
                Some(VimMode::Visual(VisualKind::Char)),
                Some(VimMode::Replace),
                Some(VimMode::OperatorPending),
            ] {
                for connected in [false, true] {
                    out.push(Context {
                        focus,
                        overlay,
                        vim,
                        connected,
                    });
                }
            }
        }
    }
    out
}

fn sample_context_satisfying(expr: &ContextExpr) -> Context {
    sample_contexts()
        .into_iter()
        .find(|c| expr.matches(c))
        .unwrap_or_else(|| panic!("no context satisfies {expr:?}"))
}

#[test]
fn every_default_binding_resolves_in_its_context() {
    let km = Keymap::from_registry();
    for s in REGISTRY {
        for (ctx_src, keys_src) in s.default_bindings {
            let expr = parse_context(ctx_src).unwrap_or_else(|e| panic!("{ctx_src}: {e}"));
            let ctx = sample_context_satisfying(&expr);
            let keys = parse_keys(keys_src).unwrap_or_else(|e| panic!("{keys_src}: {e}"));
            match km.resolve(&ctx, &keys) {
                Resolution::Command(id, _) | Resolution::Ambiguous(id, _) => {
                    assert_eq!(id, s.id, "{keys_src} in {ctx_src}");
                }
                r => panic!("{keys_src} in {ctx_src}: {r:?}"),
            }
        }
    }
}

#[test]
fn no_two_defaults_share_keys_in_overlapping_contexts() {
    let all: Vec<_> = REGISTRY
        .iter()
        .flat_map(|s| {
            s.default_bindings.iter().map(move |&(c, k)| {
                (
                    s.name,
                    parse_context(c).unwrap_or_else(|e| panic!("{c}: {e}")),
                    parse_keys(k).unwrap_or_else(|e| panic!("{k}: {e}")),
                )
            })
        })
        .collect();
    let ctxs = sample_contexts();
    for i in 0..all.len() {
        for j in (i + 1)..all.len() {
            if all[i].2 == all[j].2 {
                assert!(
                    !ctxs
                        .iter()
                        .any(|c| all[i].1.matches(c) && all[j].1.matches(c)),
                    "overlap: {} and {}",
                    all[i].0,
                    all[j].0
                );
            }
        }
    }
}

#[test]
fn palette_keys_work_in_every_mode() {
    let km = Keymap::from_registry();
    for vim in [
        None,
        Some(VimMode::Normal),
        Some(VimMode::Insert),
        Some(VimMode::Visual(VisualKind::Char)),
    ] {
        for focus in [
            Focus::Editor,
            Focus::Grid,
            Focus::Schema,
            Focus::Connections,
        ] {
            let ctx = Context {
                focus,
                overlay: OverlayKind::None,
                vim,
                connected: false,
            };
            for k in ["ctrl-shift-p", "ctrl-p"] {
                let keys = parse_keys(k).unwrap_or_else(|e| panic!("{k}: {e}"));
                assert!(
                    matches!(
                        km.resolve(&ctx, &keys),
                        Resolution::Command(CommandId::Palette, _)
                    ),
                    "{k} {focus:?} {vim:?}"
                );
            }
        }
    }
}

#[test]
fn context_grammar() {
    let ctx = |focus, vim| Context {
        focus,
        overlay: OverlayKind::None,
        vim,
        connected: false,
    };
    let e =
        parse_context("editor && vim_mode == normal || !grid").unwrap_or_else(|e| panic!("{e}"));
    assert!(e.matches(&ctx(Focus::Editor, Some(VimMode::Normal))));
    assert!(e.matches(&ctx(Focus::Schema, None)));
    assert!(!e.matches(&ctx(Focus::Grid, None)));
    assert!(parse_context("editor &&").is_err());
    assert!(parse_context("bogus").is_err());
}

#[test]
fn key_syntax() {
    assert_eq!(
        parse_keys("ctrl-shift-p"),
        Ok(vec![Key {
            code: KeyCode::Char('p'),
            mods: Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            }
        }])
    );
    assert_eq!(parse_keys("g g").map(|v| v.len()), Ok(2));
    assert!(parse_keys("ctrl-").is_err());
    assert!(parse_keys("").is_err());
}

#[test]
fn binding_for_tracks_defaults_remaps_and_unbinds() {
    use datapack::guard::App;
    use dbc_app::input::format_keys_label;
    use dbc_app::keymap::parse_keymap;

    let ctx = Context {
        focus: Focus::Editor,
        overlay: OverlayKind::None,
        vim: None,
        connected: false,
    };
    let defaults = Keymap::defaults();
    for (target, want) in [
        ("connections", "F1"),
        ("schema", "F2"),
        ("editor", "F3"),
        ("grid", "F4"),
    ] {
        let keys = defaults
            .binding_for(App::Studio, &ctx, CommandId::Focus, &[target])
            .expect("default focus binding");
        assert_eq!(format_keys_label(keys), want);
    }

    let user = parse_keymap(
        r#"
[[bind]]
keys = "alt-1"
command = "focus connections"

[[bind]]
keys = "f2"
unbind = true

[[bind]]
keys = "f3"
command = "run"
"#,
        "keymap.toml",
    )
    .expect("parse keymap");
    let km = Keymap::defaults().with_user(user);
    assert_eq!(
        km.binding_for(App::Studio, &ctx, CommandId::Focus, &["connections"])
            .map(format_keys_label)
            .as_deref(),
        Some("Alt+1")
    );
    assert_eq!(
        km.binding_for(App::Studio, &ctx, CommandId::Focus, &["schema"]),
        None
    );
    assert_eq!(
        km.binding_for(App::Studio, &ctx, CommandId::Focus, &["editor"]),
        None
    );
    assert_eq!(
        km.binding_for(App::Studio, &ctx, CommandId::Focus, &["grid"])
            .map(format_keys_label)
            .as_deref(),
        Some("F4")
    );
}

#[test]
fn pane_title_tracks_keymap_and_stays_visible_with_overlay() {
    use datapack::guard::App;
    use dbc_app::Overlay;
    use dbc_app::keymap::parse_keymap;

    let mut state = dbc_app::State::new(vec![], App::Studio);
    assert_eq!(state.pane_title(Focus::Connections), "Connections (F1)");
    assert_eq!(state.pane_title(Focus::Schema), "Schema (F2)");
    assert_eq!(state.pane_title(Focus::Editor), "Editor (F3)");
    assert_eq!(state.pane_title(Focus::Grid), "Results (F4)");

    state.overlay = Overlay::Info {
        title: "Help".into(),
        body: "body".into(),
    };
    assert_eq!(state.pane_title(Focus::Connections), "Connections (F1)");

    let user = parse_keymap(
        "[[bind]]\nkeys = \"alt-1\"\ncommand = \"focus connections\"\n[[bind]]\nkeys = \"f2\"\nunbind = true\n",
        "keymap.toml",
    )
    .expect("parse keymap");
    state.keymap = Keymap::defaults().with_user(user);
    assert_eq!(state.pane_title(Focus::Connections), "Connections (Alt+1)");
    assert_eq!(state.pane_title(Focus::Schema), "Schema");
}
