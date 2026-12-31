//! Connection profiles list pane renderer.

use dbc_app::{Conn, Focus, State};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use crate::{panes, theme};

pub fn render(state: &State, frame: &mut Frame, area: Rect, focused: bool) {
    let Some(inner) = panes::pane_inner(state, Focus::Connections, focused, frame, area) else {
        return;
    };
    if state.connections.profiles.is_empty() {
        let p = Paragraph::new(state.connections.empty_hint()).style(theme::MUTED);
        frame.render_widget(p.wrap(Wrap { trim: false }), inner);
        return;
    }
    let active = match &state.conn {
        Conn::Connected(i) => Some(i.profile.as_str()),
        Conn::Connecting { profile } => Some(profile.as_str()),
        Conn::Disconnected => None,
    };
    let lines = state.connections.profiles.iter().map(|p| {
        let m = if active == Some(p.name.as_str()) {
            "● "
        } else {
            "  "
        };
        let mut s = vec![Span::raw(m), Span::raw(p.name.as_str())];
        if let Some(env) = p.environment.as_deref().filter(|e| !e.is_empty()) {
            s.push(Span::styled(format!(" [{env}]"), theme::MUTED));
        }
        Line::from(s)
    });
    panes::render_list(lines.collect(), state.connections.selected, frame, inner);
}
