//! Pane search message, input, and navigation handlers.

use crate::effect::Effect;
use crate::input::{Key, KeyCode};
use crate::message::Message;
use crate::state::{Focus, PaneSearch, State};

pub(super) fn handle_pane_search_msg(state: &mut State, msg: &Message) -> Vec<Effect> {
    match msg {
        Message::PaneSearchOpen
            if matches!(
                state.focus,
                Focus::Connections | Focus::Schema | Focus::Grid
            ) =>
        {
            state.pane_search = Some(PaneSearch {
                focus: state.focus,
                pattern: String::new(),
                input_active: true,
                matches: Vec::new(),
                current: 0,
            });
        }
        Message::PaneSearchNext => step_pane_search(state, true),
        Message::PaneSearchPrev => step_pane_search(state, false),
        _ => {}
    }
    Vec::new()
}

pub(super) fn handle_pane_search_input(state: &mut State, key: Key) {
    if key.mods.ctrl {
        return;
    }
    match key.code {
        KeyCode::Esc => {
            state.pane_search = None;
        }
        KeyCode::Enter => {
            if let Some(ps) = &mut state.pane_search {
                ps.input_active = false;
            }
        }
        KeyCode::Backspace => {
            if let Some(ps) = &mut state.pane_search {
                ps.pattern.pop();
            }
            refresh_pane_search(state);
        }
        KeyCode::Char(ch) if !ch.is_control() => {
            if let Some(ps) = &mut state.pane_search {
                ps.pattern.push(ch);
            }
            refresh_pane_search(state);
        }
        _ => {}
    }
}

fn refresh_pane_search(state: &mut State) {
    let Some((focus, pattern)) = state
        .pane_search
        .as_ref()
        .map(|ps| (ps.focus, ps.pattern.to_lowercase()))
    else {
        return;
    };
    let matches = if pattern.is_empty() {
        Vec::new()
    } else {
        match focus {
            Focus::Connections => state
                .connections
                .profiles
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.name.to_lowercase().contains(&pattern).then_some(i))
                .collect(),
            Focus::Schema => state
                .schema
                .rows()
                .iter()
                .enumerate()
                .filter_map(|(i, r)| r.label.to_lowercase().contains(&pattern).then_some(i))
                .collect(),
            Focus::Grid => state.grid.matching_rows(&pattern),
            Focus::Editor => Vec::new(),
        }
    };
    let first = matches.first().copied();
    if let Some(ps) = &mut state.pane_search {
        ps.matches = matches;
        ps.current = 0;
    }
    if let Some(row) = first {
        jump_pane_row(state, focus, row);
    }
}

fn step_pane_search(state: &mut State, forward: bool) {
    let target = state.pane_search.as_mut().and_then(|ps| {
        if ps.focus != state.focus || ps.matches.is_empty() {
            return None;
        }
        ps.current = if forward {
            (ps.current + 1) % ps.matches.len()
        } else {
            ps.current.checked_sub(1).unwrap_or(ps.matches.len() - 1)
        };
        Some((ps.focus, ps.matches[ps.current]))
    });
    if let Some((focus, row)) = target {
        jump_pane_row(state, focus, row);
    }
}

fn jump_pane_row(state: &mut State, focus: Focus, row: usize) {
    match focus {
        Focus::Connections => {
            if !state.connections.profiles.is_empty() {
                state.connections.selected = row.min(state.connections.profiles.len() - 1);
            }
        }
        Focus::Schema => {
            let len = state.schema.rows().len();
            if len > 0 {
                state.schema.selected = row.min(len - 1);
            }
        }
        Focus::Grid => state.grid.jump_to_row(row),
        Focus::Editor => {}
    }
}
