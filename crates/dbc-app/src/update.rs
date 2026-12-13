//! Pure TEA state transition function.

use std::time::Instant;

use crate::effect::Effect;
use crate::input::Key;
use crate::keymap::{self, Args, CommandId, Context, KEY_SEQUENCE_TIMEOUT, Resolution};
use crate::message::Message;
use crate::state::{Conn, Focus, Overlay, OverlayKind, RunChoice, RunState, State};

/// Applies `msg` to `state` at monotonic time `now` and returns any effects to run.
///
/// This function is pure: it performs no I/O and never reads the system clock.
#[must_use]
pub fn update(state: &mut State, msg: Message, now: Instant) -> Vec<Effect> {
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
            state.schema.loading = true;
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
            state.schema.clear();
            Vec::new()
        }
        Message::Key(key) => handle_key(state, key, now),
        Message::Tick(tick_now) => {
            let mut effects = flush_expired_pending(state, tick_now);
            if !state.quit && matches!(state.conn, Conn::Connected(_)) {
                effects.push(Effect::Tick);
            }
            effects
        }
        Message::LoadSchema | Message::SchemaLoaded(_) | Message::SchemaFailed(_) => {
            handle_schema_lifecycle(state, msg)
        }
        Message::Connections(list_msg) => state
            .connections
            .apply(list_msg)
            .map_or_else(Vec::new, |name| connect_profile(state, &name)),
        Message::Schema(tree_msg) => {
            state.schema.apply(tree_msg);
            Vec::new()
        }
        Message::ConfirmNo => {
            if matches!(state.overlay, Overlay::Confirm(_)) {
                state.overlay = Overlay::None;
            }
            Vec::new()
        }
        Message::Editor(editor_msg) => {
            state.editor.current_mut().apply(editor_msg);
            Vec::new()
        }
        Message::Tabs(tabs_msg) => {
            state.editor.apply(tabs_msg);
            Vec::new()
        }
        Message::Run
        | Message::RunAtCursor
        | Message::RunSelection
        | Message::ConfirmRunChoice(_)
        | Message::Cancel
        | Message::RequestMode(_)
        | Message::ConfirmYes
        | Message::RunFinished(_)
        | Message::RunFailed(_)
        | Message::ModeChanged { .. }
        | Message::ModeFailed(_)
        | Message::Grid(_) => Vec::new(),
    }
}

fn clear_pending(state: &mut State) -> Option<(CommandId, Args)> {
    state.pending_keys.clear();
    state.pending_since = None;
    state.pending_fallback.take()
}

fn flush_expired_pending(state: &mut State, now: Instant) -> Vec<Effect> {
    let expired = state
        .pending_since
        .is_some_and(|since| now.saturating_duration_since(since) >= KEY_SEQUENCE_TIMEOUT);
    if !expired {
        return Vec::new();
    }
    clear_pending(state).map_or_else(Vec::new, |(cmd, args)| {
        dispatch_command(state, cmd, &args, now)
    })
}

fn apply_resolution(
    state: &mut State,
    seq: &[Key],
    key: Key,
    now: Instant,
    effects: &mut Vec<Effect>,
) -> bool {
    let ctx = Context {
        focus: state.focus,
        overlay: state.overlay_kind(),
        vim: None,
        connected: matches!(state.conn, Conn::Connected(_)),
    };
    match state.keymap.resolve(&ctx, seq) {
        Resolution::Command(cmd, args) => {
            let _ = clear_pending(state);
            effects.extend(dispatch_command(state, cmd, &args, now));
        }
        Resolution::Ambiguous(cmd, args) => {
            state.pending_keys.push(key);
            state.pending_since = Some(now);
            state.pending_fallback = Some((cmd, args));
        }
        Resolution::Pending => {
            state.pending_keys.push(key);
            state.pending_since = Some(now);
        }
        Resolution::Unbound => return false,
    }
    true
}

fn handle_key(state: &mut State, key: Key, now: Instant) -> Vec<Effect> {
    let mut effects = flush_expired_pending(state, now);
    if !state.pending_keys.is_empty() {
        let mut seq = state.pending_keys.clone();
        seq.push(key);
        if apply_resolution(state, &seq, key, now, &mut effects) {
            return effects;
        }
        if let Some((cmd, args)) = clear_pending(state) {
            effects.extend(dispatch_command(state, cmd, &args, now));
        }
    }
    if !apply_resolution(state, &[key], key, now, &mut effects)
        && state.overlay_kind() == OverlayKind::None
        && state.focus == Focus::Editor
        && let Some(editor_msg) = keymap::editor_key(key)
    {
        effects.extend(update(state, Message::Editor(editor_msg), now));
    }
    effects
}

fn dispatch_command(state: &mut State, cmd: CommandId, args: &Args, now: Instant) -> Vec<Effect> {
    if let Some(msg) = keymap::default_message(&cmd, args) {
        return update(state, msg, now);
    }
    if let Overlay::RunChoice(ref mut choice) = state.overlay {
        match cmd.0 {
            "run-choice-prev" | "run-choice-next" => choice.selected = (choice.selected + 1) % 2,
            "run-choice-confirm" => {
                let c = if choice.selected == 0 {
                    RunChoice::Single
                } else {
                    RunChoice::Sequence
                };
                return update(state, Message::ConfirmRunChoice(c), now);
            }
            "run-choice-cancel" => state.overlay = Overlay::None,
            _ => {}
        }
    }
    Vec::new()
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

fn handle_schema_lifecycle(state: &mut State, msg: Message) -> Vec<Effect> {
    match msg {
        Message::LoadSchema if matches!(state.conn, Conn::Connected(_)) => {
            state.schema.loading = true;
            vec![Effect::LoadSchema]
        }
        Message::SchemaLoaded(tree) => {
            state.schema.set_tree(tree);
            Vec::new()
        }
        Message::SchemaFailed(err) => {
            state.schema.loading = false;
            state.status.set_error(err);
            Vec::new()
        }
        _ => Vec::new(),
    }
}
