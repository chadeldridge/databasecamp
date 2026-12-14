use std::time::{Duration, Instant};

use datagear::AccessMode;
use datapack::guard::{App, DEFAULT_IDLE_REVERT};
use dbc_app::input::{Key, KeyCode};
use dbc_app::mode::confirm_prompt;
use dbc_app::{
    Conn, ConnInfo, Effect, Focus, Level, MODE_DISCLAIMER, Message, ModeBadge, ModeChangeReason,
    Overlay, OverlayKind, RunState, State, Tone, mode_badge, update,
};

fn connected_state(
    app: App,
    profile: &str,
    environment: Option<&str>,
    mode: AccessMode,
    max_mode: AccessMode,
) -> State {
    let mut state = State::new(vec![], app);
    state.focus = Focus::Editor;
    state.conn = Conn::Connected(ConnInfo {
        profile: profile.to_owned(),
        driver: "postgres".to_owned(),
        environment: environment.map(str::to_owned),
        mode,
        max_mode,
    });
    state
}

#[test]
fn view_to_edit_opens_confirm_overlay_with_connection_and_env() {
    let now = Instant::now();
    let mut state = connected_state(
        App::Studio,
        "prod",
        Some("production"),
        AccessMode::View,
        AccessMode::Admin,
    );

    let effects = update(&mut state, Message::RequestMode(AccessMode::Edit), now);

    assert!(effects.is_empty());
    let Overlay::Confirm(confirm) = &state.overlay else {
        panic!("expected Confirm overlay, got {:?}", state.overlay);
    };
    assert_eq!(confirm.to, AccessMode::Edit);
    assert_eq!(confirm.connection, "prod");
    assert_eq!(confirm.environment.as_deref(), Some("production"));

    let prompt = confirm.prompt_text(AccessMode::View);
    assert_eq!(prompt, confirm_prompt(confirm, AccessMode::View));
    assert!(prompt.contains("Switch prod [production] from VIEW to EDIT?"));
    assert!(prompt.contains(MODE_DISCLAIMER));
    assert!(prompt.contains("y = yes   n = no"));
}

#[test]
fn confirm_yes_emits_switch_mode_and_closes_overlay() {
    let now = Instant::now();
    let mut state = connected_state(
        App::Studio,
        "prod",
        Some("production"),
        AccessMode::View,
        AccessMode::Admin,
    );

    assert!(update(&mut state, Message::RequestMode(AccessMode::Edit), now).is_empty());
    assert_eq!(state.overlay_kind(), OverlayKind::Confirm);

    let effects = update(&mut state, Message::ConfirmYes, now);

    assert_eq!(state.overlay, Overlay::None);
    assert_eq!(
        effects,
        vec![Effect::SwitchMode {
            to: AccessMode::Edit
        }]
    );
}

#[test]
fn lowering_edit_to_view_switches_immediately_without_overlay() {
    let now = Instant::now();
    let mut state = connected_state(
        App::Studio,
        "prod",
        Some("production"),
        AccessMode::Edit,
        AccessMode::Admin,
    );

    let effects = update(&mut state, Message::RequestMode(AccessMode::View), now);

    assert_eq!(state.overlay, Overlay::None);
    assert_eq!(
        effects,
        vec![Effect::SwitchMode {
            to: AccessMode::View
        }]
    );
}

#[test]
fn request_mode_above_ceiling_sets_error_without_overlay_or_effect() {
    let now = Instant::now();
    let mut state = connected_state(
        App::Studio,
        "staging",
        Some("staging"),
        AccessMode::View,
        AccessMode::Edit,
    );

    let effects = update(&mut state, Message::RequestMode(AccessMode::Admin), now);

    assert!(effects.is_empty());
    assert_eq!(state.overlay, Overlay::None);
    let msg = state
        .status
        .message
        .as_ref()
        .expect("ceiling refusal must set error status");
    assert_eq!(msg.level, Level::Error);
    assert_eq!(msg.text, "ADMIN exceeds this connection's EDIT ceiling");
}

#[test]
fn confirm_overlay_swallows_non_overlay_keys() {
    let now = Instant::now();
    let mut state = connected_state(
        App::Studio,
        "prod",
        Some("production"),
        AccessMode::View,
        AccessMode::Admin,
    );
    let _ = update(&mut state, Message::RequestMode(AccessMode::Edit), now);
    assert_eq!(state.overlay_kind(), OverlayKind::Confirm);

    let fx_x = update(
        &mut state,
        Message::Key(Key::plain(KeyCode::Char('x'))),
        now,
    );
    let fx_f5 = update(&mut state, Message::Key(Key::plain(KeyCode::F(5))), now);
    assert!(fx_x.is_empty());
    assert!(fx_f5.is_empty());
    assert_eq!(state.overlay_kind(), OverlayKind::Confirm);
    assert_eq!(state.editor.current().buffer.text(), "");
    assert_eq!(state.run, RunState::Idle);

    assert!(
        update(
            &mut state,
            Message::Key(Key::plain(KeyCode::Char('n'))),
            now
        )
        .is_empty()
    );
    assert_eq!(state.overlay, Overlay::None);

    let _ = update(&mut state, Message::RequestMode(AccessMode::Edit), now);
    assert_eq!(state.overlay_kind(), OverlayKind::Confirm);
    assert!(update(&mut state, Message::Key(Key::plain(KeyCode::Esc)), now).is_empty());
    assert_eq!(state.overlay, Overlay::None);
}

#[test]
fn idle_revert_updates_badge_and_status_message() {
    let now = Instant::now();
    let mut state = connected_state(
        App::Studio,
        "prod",
        Some("production"),
        AccessMode::Edit,
        AccessMode::Admin,
    );
    assert_eq!(state.idle_revert, DEFAULT_IDLE_REVERT);

    let effects = update(
        &mut state,
        Message::ModeChanged {
            mode: AccessMode::View,
            reason: ModeChangeReason::IdleRevert,
        },
        now,
    );

    assert!(effects.is_empty());
    let view = state.status_view(now);
    assert_eq!(
        view.mode,
        Some(ModeBadge {
            label: "VIEW",
            tone: Tone::Safe,
        })
    );
    let msg = view
        .message
        .as_ref()
        .expect("idle revert must set status message");
    assert_eq!(msg.level, Level::Info);
    assert_eq!(msg.text, "Mode reverted to VIEW after 15 min idle");
}

#[test]
fn scout_request_mode_non_view_is_refused() {
    let now = Instant::now();
    let mut state = connected_state(
        App::Scout,
        "prod",
        Some("production"),
        AccessMode::View,
        AccessMode::Admin,
    );

    for target in [AccessMode::Edit, AccessMode::Manage, AccessMode::Admin] {
        let effects = update(&mut state, Message::RequestMode(target), now);
        assert!(effects.is_empty());
        assert_eq!(state.overlay, Overlay::None);
        let msg = state
            .status
            .message
            .as_ref()
            .expect("scout refusal must set error status");
        assert_eq!(msg.level, Level::Error);
        assert_eq!(msg.text, "DataScout is locked to VIEW");
    }
}

#[test]
fn mode_badge_tones_and_status_view_elapsed() {
    assert_eq!(
        mode_badge(AccessMode::View),
        ModeBadge {
            label: "VIEW",
            tone: Tone::Safe,
        }
    );
    assert_eq!(
        mode_badge(AccessMode::Edit),
        ModeBadge {
            label: "EDIT",
            tone: Tone::Caution,
        }
    );
    assert_eq!(
        mode_badge(AccessMode::Manage),
        ModeBadge {
            label: "MANAGE",
            tone: Tone::Danger,
        }
    );
    assert_eq!(
        mode_badge(AccessMode::Admin),
        ModeBadge {
            label: "ADMIN",
            tone: Tone::Critical,
        }
    );

    let t0 = Instant::now();
    let t1 = t0 + Duration::from_secs(3);
    let mut state = connected_state(
        App::Studio,
        "prod",
        Some("production"),
        AccessMode::Admin,
        AccessMode::Admin,
    );
    state.run = RunState::Running { started: t0 };

    let view = state.status_view(t1);
    assert_eq!(view.mode, Some(mode_badge(AccessMode::Admin)));
    assert_eq!(view.vim, Some("NORMAL"));
    assert_eq!(view.connection.as_deref(), Some("prod"));
    assert_eq!(view.environment.as_deref(), Some("production"));
    assert_eq!(view.running, Some(Duration::from_secs(3)));

    state.set_vim_mode(false);
    assert_eq!(state.status_view(t1).vim, None);
}

#[test]
fn prompt_without_environment_and_keymap_end_to_end() {
    let now = Instant::now();
    let mut state = connected_state(
        App::Studio,
        "local",
        None,
        AccessMode::View,
        AccessMode::Admin,
    );

    // Alt+m opens confirm without environment brackets.
    let effects = update(
        &mut state,
        Message::Key(Key::parse("alt-m").expect("alt-m")),
        now,
    );
    assert!(effects.is_empty());
    let Overlay::Confirm(confirm) = &state.overlay else {
        panic!("expected Confirm overlay");
    };
    let prompt = confirm.prompt_text(AccessMode::View);
    assert!(prompt.contains("Switch local from VIEW to MANAGE?"));
    assert!(!prompt.contains('['));

    // Enter confirms and emits SwitchMode.
    let effects = update(
        &mut state,
        Message::Key(Key::parse("enter").expect("enter")),
        now,
    );
    assert_eq!(state.overlay, Overlay::None);
    assert_eq!(
        effects,
        vec![Effect::SwitchMode {
            to: AccessMode::Manage
        }]
    );

    // Apply ModeChanged(User) then request Edit (incomparable with Manage -> confirms).
    let _ = update(
        &mut state,
        Message::ModeChanged {
            mode: AccessMode::Manage,
            reason: ModeChangeReason::User,
        },
        now,
    );
    let effects = update(
        &mut state,
        Message::Key(Key::parse("alt-e").expect("alt-e")),
        now,
    );
    assert!(effects.is_empty());
    assert_eq!(state.overlay_kind(), OverlayKind::Confirm);

    // Disconnected clears an open Confirm overlay.
    let _ = update(&mut state, Message::Disconnected, now);
    assert_eq!(state.overlay, Overlay::None);
    assert_eq!(state.status_view(now).mode, None);

    // RequestMode while disconnected sets an info hint without effects.
    let effects = update(&mut state, Message::RequestMode(AccessMode::Edit), now);
    assert!(effects.is_empty());
    let msg = state
        .status
        .message
        .as_ref()
        .expect("hint when disconnected");
    assert_eq!(msg.level, Level::Info);

    // ModeFailed sets an error status.
    let effects = update(
        &mut state,
        Message::ModeFailed("reconnect failed".into()),
        now,
    );
    assert!(effects.is_empty());
    let msg = state.status.message.as_ref().expect("mode failed error");
    assert_eq!(msg.level, Level::Error);
    assert_eq!(msg.text, "reconnect failed");
}
