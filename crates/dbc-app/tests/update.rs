use std::collections::BTreeMap;
use std::time::Instant;

use datagear::{AccessMode, TlsMode};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::guard::App;
use dbc_app::{Conn, ConnInfo, Effect, Focus, Level, Message, OverlayKind, State, update};

fn profile(name: &str) -> ConnectionProfile {
    ConnectionProfile {
        name: name.to_owned(),
        driver: "postgres".to_owned(),
        host: Some("localhost".to_owned()),
        port: Some(5432),
        database: Some("app".to_owned()),
        user: Some("reader".to_owned()),
        environment: Some("prod".to_owned()),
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

fn conn_info(name: &str) -> ConnInfo {
    ConnInfo {
        profile: name.to_owned(),
        driver: "postgres".to_owned(),
        environment: Some("prod".to_owned()),
        mode: AccessMode::View,
        max_mode: AccessMode::Edit,
    }
}

#[test]
fn started_with_initial_connection_emits_connect() {
    let prod = profile("prod");
    let mut state = State::new(vec![prod.clone()], App::Studio);
    state.initial_connection = Some("prod".to_owned());

    let effects = update(&mut state, Message::Started, Instant::now());

    assert_eq!(
        state.conn,
        Conn::Connecting {
            profile: "prod".to_owned()
        }
    );
    assert!(state.scripts.loading);
    assert_eq!(
        effects,
        vec![Effect::LoadLibraries, Effect::Connect { profile: prod }]
    );
}

#[test]
fn quit_sets_flag_and_emits_quit() {
    let mut state = State::new(vec![], App::Studio);

    let effects = update(&mut state, Message::Quit, Instant::now());

    assert!(state.quit);
    assert_eq!(effects, vec![Effect::Quit]);
}

#[test]
fn focus_updates_pane_without_effects() {
    let mut state = State::new(vec![], App::Studio);
    assert_eq!(state.focus, Focus::Connections);

    let effects = update(&mut state, Message::Focus(Focus::Grid), Instant::now());

    assert_eq!(state.focus, Focus::Grid);
    assert!(effects.is_empty());
}

#[test]
fn connect_known_profile_transitions_and_emits_effect() {
    let prod = profile("prod");
    let mut state = State::new(vec![prod.clone()], App::Studio);

    let effects = update(
        &mut state,
        Message::Connect("prod".to_owned()),
        Instant::now(),
    );

    assert_eq!(
        state.conn,
        Conn::Connecting {
            profile: "prod".to_owned()
        }
    );
    assert_eq!(effects, vec![Effect::Connect { profile: prod }]);
}

#[test]
fn connect_missing_profile_sets_error_status() {
    let mut state = State::new(vec![profile("prod")], App::Studio);

    let effects = update(
        &mut state,
        Message::Connect("missing".to_owned()),
        Instant::now(),
    );

    assert_eq!(state.conn, Conn::Disconnected);
    assert!(effects.is_empty());
    let status = state
        .status
        .message
        .as_ref()
        .expect("missing profile must set an error status");
    assert_eq!(status.level, Level::Error);
    assert!(status.text.contains("missing"));
}

#[test]
fn connected_sets_state_and_loads_schema() {
    let mut state = State::new(vec![profile("prod")], App::Studio);
    let info = conn_info("prod");

    let effects = update(&mut state, Message::Connected(info.clone()), Instant::now());

    assert_eq!(state.conn, Conn::Connected(info));
    assert_eq!(effects, vec![Effect::LoadSchema]);
}

#[test]
fn connect_failed_resets_to_disconnected_with_error() {
    let mut state = State::new(vec![profile("prod")], App::Studio);
    state.conn = Conn::Connecting {
        profile: "prod".to_owned(),
    };

    let effects = update(
        &mut state,
        Message::ConnectFailed("connection refused".to_owned()),
        Instant::now(),
    );

    assert_eq!(state.conn, Conn::Disconnected);
    assert!(effects.is_empty());
    let status = state
        .status
        .message
        .as_ref()
        .expect("connect failure must set an error status");
    assert_eq!(status.level, Level::Error);
    assert!(status.text.contains("connection refused"));
}

#[test]
fn tick_emits_effect_only_when_connected() {
    let now = Instant::now();
    let mut state = State::new(vec![profile("prod")], App::Studio);

    let disconnected_effects = update(&mut state, Message::Tick(now), now);
    assert!(disconnected_effects.is_empty());

    state.conn = Conn::Connected(conn_info("prod"));
    let connected_effects = update(&mut state, Message::Tick(now), now);
    assert_eq!(connected_effects, vec![Effect::Tick]);
}

#[test]
fn initial_overlay_kind_is_none_and_connect_failed_never_panics() {
    let mut state = State::new(vec![], App::Studio);
    assert_eq!(state.overlay_kind(), OverlayKind::None);

    let effects = update(
        &mut state,
        Message::ConnectFailed("synthetic error".to_owned()),
        Instant::now(),
    );
    assert!(effects.is_empty());
    assert_eq!(state.conn, Conn::Disconnected);
    let status = state
        .status
        .message
        .as_ref()
        .expect("status message should be set");
    assert_eq!(status.level, Level::Error);
    assert!(status.text.contains("synthetic error"));
}
