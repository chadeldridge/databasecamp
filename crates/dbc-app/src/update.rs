//! Pure TEA state transition function.

use std::time::Instant;

use crate::effect::Effect;
use crate::message::Message;
use crate::state::{Conn, RunState, State};

/// Applies `msg` to `state` at monotonic time `now` and returns any effects to run.
///
/// This function is pure: it performs no I/O and never reads the system clock.
#[must_use]
pub fn update(state: &mut State, msg: Message, now: Instant) -> Vec<Effect> {
    let _ = now;

    match msg {
        Message::Started => {
            if let Some(name) = state.initial_connection.clone() {
                connect_profile(state, &name)
            } else {
                Vec::new()
            }
        }
        Message::Quit => {
            state.quit = true;
            if matches!(state.run, RunState::Running { .. }) {
                vec![Effect::Cancel, Effect::Quit]
            } else {
                vec![Effect::Quit]
            }
        }
        Message::Focus(pane) => {
            state.focus = pane;
            Vec::new()
        }
        Message::Connect(name) => connect_profile(state, &name),
        Message::Disconnect => match state.conn {
            Conn::Disconnected => Vec::new(),
            Conn::Connecting { .. } | Conn::Connected(_) => vec![Effect::Disconnect],
        },
        Message::Connected(info) => {
            state.conn = Conn::Connected(info);
            state.status.clear();
            vec![Effect::LoadSchema]
        }
        Message::ConnectFailed(err) => {
            state.conn = Conn::Disconnected;
            state.status.set_error(err);
            Vec::new()
        }
        Message::Disconnected => {
            state.conn = Conn::Disconnected;
            state.run = RunState::Idle;
            Vec::new()
        }
        Message::Tick(_) => {
            if matches!(state.conn, Conn::Connected(_)) {
                vec![Effect::Tick]
            } else {
                Vec::new()
            }
        }
        Message::LoadSchema => {
            if matches!(state.conn, Conn::Connected(_)) {
                vec![Effect::LoadSchema]
            } else {
                Vec::new()
            }
        }
        Message::Editor(editor_msg) => {
            state.editor.current_mut().apply(editor_msg);
            Vec::new()
        }
        Message::Tabs(tabs_msg) => {
            state.editor.apply(tabs_msg);
            Vec::new()
        }
        Message::Key(_)
        | Message::Run
        | Message::RunAtCursor
        | Message::RunSelection
        | Message::ConfirmRunChoice(_)
        | Message::Cancel
        | Message::RequestMode(_)
        | Message::ConfirmYes
        | Message::ConfirmNo
        | Message::RunFinished(_)
        | Message::RunFailed(_)
        | Message::SchemaLoaded(_)
        | Message::SchemaFailed(_)
        | Message::ModeChanged { .. }
        | Message::ModeFailed(_)
        | Message::Grid(_)
        | Message::Connections(_)
        | Message::Schema(_) => Vec::new(),
    }
}

fn connect_profile(state: &mut State, name: &str) -> Vec<Effect> {
    let Some(profile) = state
        .connections
        .profiles
        .iter()
        .find(|p| p.name == name)
        .cloned()
    else {
        state
            .status
            .set_error(format!("connection profile `{name}` not found"));
        return Vec::new();
    };

    state.conn = Conn::Connecting {
        profile: profile.name.clone(),
    };
    state.status.clear();
    vec![Effect::Connect { profile }]
}
