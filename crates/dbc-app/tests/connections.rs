use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use datagear::{AccessMode, TlsMode};
use datapack::config::{ConnectionProfile, CredentialRef};
use datapack::guard::App;
use dbc_app::connections::ConnectionsState;
use dbc_app::input::Key;
use dbc_app::message::ListMsg;
use dbc_app::{Conn, Effect, Focus, Message, State, update};

fn profile(name: &str) -> ConnectionProfile {
    ConnectionProfile {
        name: name.to_owned(),
        driver: "postgres".to_owned(),
        host: Some("localhost".to_owned()),
        port: Some(5432),
        database: Some("app".to_owned()),
        user: Some("reader".to_owned()),
        environment: Some("dev".to_owned()),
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

fn key(spec: &str) -> Key {
    Key::parse(spec).unwrap_or_else(|e| panic!("invalid test key {spec:?}: {e}"))
}

#[test]
fn move_clamps_at_bounds() {
    let mut state = State::new(vec![profile("dev"), profile("prod")], App::Studio);
    let now = Instant::now();

    assert!(update(&mut state, Message::Connections(ListMsg::Move(-1)), now).is_empty());
    assert_eq!(state.connections.selected, 0);

    let _ = update(&mut state, Message::Connections(ListMsg::Move(1)), now);
    assert_eq!(state.connections.selected, 1);
    let _ = update(&mut state, Message::Connections(ListMsg::Move(1)), now);
    assert_eq!(state.connections.selected, 1);

    let _ = update(&mut state, Message::Connections(ListMsg::First), now);
    assert_eq!(state.connections.selected, 0);
    let _ = update(&mut state, Message::Connections(ListMsg::Last), now);
    assert_eq!(state.connections.selected, 1);
}

#[test]
fn activate_emits_connect_effect_and_empty_list_is_noop() {
    let prod = profile("prod");
    let mut state = State::new(vec![profile("dev"), prod.clone()], App::Studio);
    let now = Instant::now();

    let _ = update(&mut state, Message::Connections(ListMsg::Move(1)), now);
    let effects = update(&mut state, Message::Connections(ListMsg::Activate), now);
    assert_eq!(
        state.conn,
        Conn::Connecting {
            profile: "prod".into()
        }
    );
    assert_eq!(effects, vec![Effect::Connect { profile: prod }]);

    let mut empty = State::new(vec![], App::Studio);
    assert!(update(&mut empty, Message::Connections(ListMsg::Activate), now).is_empty());
    assert_eq!(empty.conn, Conn::Disconnected);
}

#[test]
fn key_routing_down_then_enter_connects_second_profile() {
    let prod = profile("prod");
    let mut state = State::new(vec![profile("dev"), prod.clone()], App::Studio);
    state.focus = Focus::Connections;
    let now = Instant::now();

    assert!(update(&mut state, Message::Key(key("down")), now).is_empty());
    assert_eq!(state.connections.selected, 1);

    let effects = update(&mut state, Message::Key(key("enter")), now);
    assert_eq!(
        state.conn,
        Conn::Connecting {
            profile: "prod".into()
        }
    );
    assert_eq!(effects, vec![Effect::Connect { profile: prod }]);
}

#[test]
fn empty_hint_includes_profiles_path_and_creation_instructions() {
    let mut connections = ConnectionsState::new(vec![]);
    let custom_path = PathBuf::from("/tmp/dbc-test/connections.toml");
    connections.profiles_path = Some(custom_path.clone());

    let hint = connections.empty_hint();
    assert!(hint.contains(&custom_path.display().to_string()), "{hint}");
    assert!(hint.contains("[[profiles]]"), "{hint}");
}
