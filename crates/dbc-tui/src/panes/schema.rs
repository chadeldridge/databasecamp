//! Introspected schema tree pane renderer.

use dbc_app::{Conn, Focus, State};
use ratatui::{Frame, layout::Rect, text::Line, widgets::Paragraph};

use crate::{panes, theme};

pub fn render(state: &State, frame: &mut Frame, area: Rect, focused: bool) {
    let Some(inner) = panes::pane_inner(state, Focus::Schema, focused, frame, area) else {
        return;
    };
    let rows = state.schema.rows();
    let disconnected = matches!(state.conn, Conn::Disconnected);
    let msg = if state.schema.loading {
        Some("Loading schema...")
    } else if state.schema.tree.is_none() {
        Some(if disconnected {
            "Not connected"
        } else {
            "No schema"
        })
    } else if rows.is_empty() {
        Some("Empty schema")
    } else {
        None
    };
    if let Some(m) = msg {
        frame.render_widget(Paragraph::new(m).style(theme::MUTED), inner);
        return;
    }
    let lines = rows.iter().map(|r| {
        let pad = " ".repeat(usize::from(r.depth) * 2);
        let mark = match r.expanded {
            Some(true) => "▾ ",
            Some(false) => "▸ ",
            None => "  ",
        };
        Line::from(format!("{pad}{mark}{}", r.label))
    });
    panes::render_list(lines.collect(), state.schema.selected, frame, inner);
}
