//! Bottom status-line renderer.

use std::time::Instant;

use dbc_app::vim::SearchDir;
use dbc_app::{ApprovalBadge, OverlayKind, State, theme::mocha};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr;

use crate::theme;

fn active_search_prompt(state: &State) -> Option<(char, &str)> {
    if let Some((dir, pat)) = state.vim.search_prompt() {
        let prefix = match dir {
            SearchDir::Forward => '/',
            SearchDir::Backward => '?',
        };
        return Some((prefix, pat));
    }
    state
        .pane_search
        .as_ref()
        .filter(|ps| ps.input_active)
        .map(|ps| ('/', ps.pattern.as_str()))
}

pub fn render(state: &State, frame: &mut Frame, area: Rect, now: Instant) {
    if area.is_empty() {
        return;
    }
    if let Some((prefix, pat)) = active_search_prompt(state) {
        let prompt = format!("{prefix}{pat}");
        frame.render_widget(Paragraph::new(prompt.as_str()).style(theme::STATUS), area);
        if state.overlay_kind() == OverlayKind::None {
            let w = u16::try_from(prompt.width()).unwrap_or(u16::MAX);
            let cx = area.x.saturating_add(w).min(area.right().saturating_sub(1));
            frame.set_cursor_position((cx, area.y));
        }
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
        if !s.is_empty() {
            s.push(Span::styled(" ", theme::STATUS));
        }
        s.push(Span::styled(format!(" {vim} "), theme::VIM_BADGE));
    }
    if let Some(approval) = v.approval {
        if !s.is_empty() {
            s.push(Span::styled(" ", theme::STATUS));
        }
        let bg = match approval {
            ApprovalBadge::Approved => mocha::SAPPHIRE,
            ApprovalBadge::ApprovedUnverified => mocha::PEACH,
        };
        let style = Style::new()
            .fg(theme::color(mocha::CRUST))
            .bg(theme::color(bg))
            .add_modifier(Modifier::BOLD);
        s.push(Span::styled(format!(" {} ", approval.label()), style));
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
