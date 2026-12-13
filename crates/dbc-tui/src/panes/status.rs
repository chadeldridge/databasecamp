//! Bottom status-line renderer.

use std::time::Instant;

use dbc_app::{State, theme::mocha};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::theme;

pub fn render(state: &State, frame: &mut Frame, area: Rect, now: Instant) {
    if area.is_empty() {
        return;
    }
    let v = state.status_view(now);
    let fg = |c| theme::STATUS.fg(theme::color(c));
    let mut s = Vec::new();
    if let Some(b) = v.mode {
        s.push(Span::styled(
            format!(" {} ", b.label),
            theme::mode_badge_style(b.tone),
        ));
    }
    if let Some(vim) = v.vim {
        s.push(Span::styled(format!(" {vim} "), fg(mocha::SUBTEXT1)));
    }
    match v.connection {
        Some(conn) => {
            s.push(Span::styled(format!(" {conn}"), theme::STATUS));
            if let Some(e) = v.environment.as_deref().filter(|e| !e.is_empty()) {
                s.push(Span::styled(format!(" [{e}]"), fg(mocha::SUBTEXT0)));
            }
        }
        None => s.push(Span::styled(" Disconnected", fg(mocha::SUBTEXT0))),
    }
    if let Some(d) = v.running {
        s.push(Span::styled(
            format!(" | Running {:.1}s", d.as_secs_f64()),
            fg(mocha::YELLOW),
        ));
    }
    if let Some(m) = v.message {
        s.push(Span::styled(" | ", theme::STATUS));
        s.push(Span::styled(m.text, theme::level_style(m.level)));
    }
    frame.render_widget(Paragraph::new(Line::from(s)).style(theme::STATUS), area);
}
