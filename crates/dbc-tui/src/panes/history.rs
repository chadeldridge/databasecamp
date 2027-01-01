//! Query history browser overlay renderer.

use datapack::history::{HistoryEntry, HistoryOutcome};
use dbc_app::theme::mocha;
use dbc_app::{ApprovalBadge, HistoryOverlayState, mode_badge};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

use crate::{panes, theme};

const MAX_ITEMS: usize = 14;

/// Renders the query history overlay into `frame` and positions the filter cursor.
pub fn render(history: &HistoryOverlayState, frame: &mut Frame) {
    if let Some(pos) = render_inner(history, frame.area(), frame.buffer_mut()) {
        frame.set_cursor_position(pos);
    }
}

fn render_inner(h: &HistoryOverlayState, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
    if area.is_empty() {
        return None;
    }
    let w = panes::scaled_dim(area.width, 92, 60);
    let rows = u16::try_from(h.matches.len().clamp(1, MAX_ITEMS)).unwrap_or(1);
    let height = 3_u16.saturating_add(rows).min(area.height);
    let inner = panes::modal_inner_buf(" History ", w, height, area, buf)?;
    let (mut y, bottom) = (inner.y, inner.bottom());
    let cursor = panes::render_text_input(
        "/ ",
        &h.query,
        None,
        theme::OVERLAY,
        theme::OVERLAY,
        Rect::new(inner.x, y, inner.width, 1),
        buf,
    );
    y += 1;
    if y >= bottom {
        return cursor;
    }
    if h.matches.is_empty() {
        let msg = if h.entries.is_empty() {
            "No history entries"
        } else {
            "No matching history"
        };
        let st = theme::OVERLAY.fg(theme::color(mocha::SUBTEXT0));
        let r = Rect::new(inner.x, y, inner.width, 1);
        Paragraph::new(msg).style(st).render(r, buf);
        return cursor;
    }
    let vis = usize::from(bottom - y).min(MAX_ITEMS);
    let off = panes::scroll_offset(h.selected, vis);
    for (idx, &entry_idx) in h.matches.iter().enumerate().skip(off).take(vis) {
        if let Some(entry) = h.entries.get(entry_idx) {
            render_row(
                entry,
                idx == h.selected,
                Rect::new(inner.x, y, inner.width, 1),
                buf,
            );
            y += 1;
        }
    }
    cursor
}

fn render_row(e: &HistoryEntry, selected: bool, area: Rect, buf: &mut Buffer) {
    let st = if selected {
        theme::ACTIVE_ROW
    } else {
        theme::OVERLAY
    };
    let bg = st.bg.unwrap_or_default();
    let sp = Span::styled(" ", st);
    let badge = mode_badge(e.login_mode);
    let mut spans = vec![
        Span::styled(&e.at, theme::SUBTEXT.bg(bg)),
        sp.clone(),
        Span::styled(&e.connection, st),
        sp.clone(),
        Span::styled(badge.label, theme::mode_badge_style(badge.tone)),
    ];
    if e.approved_by.is_some() {
        let approval = if e.verified == Some(true) {
            ApprovalBadge::Approved
        } else {
            ApprovalBadge::ApprovedUnverified
        };
        spans.extend([
            sp.clone(),
            Span::styled(approval.label(), theme::approval_badge_style(approval)),
        ]);
    }
    let (out, fg) = match &e.outcome {
        HistoryOutcome::Ok { rows: 1 } => ("ok 1 row".into(), mocha::GREEN),
        HistoryOutcome::Ok { rows } => (format!("ok {rows} rows"), mocha::GREEN),
        HistoryOutcome::Error { .. } => ("error".into(), mocha::RED),
        HistoryOutcome::Denied { .. } => ("denied".into(), mocha::PEACH),
    };
    let first = e.sql.lines().next().unwrap_or("").trim();
    let ost = Style::new().fg(theme::color(fg)).bg(bg);
    spans.extend([
        sp.clone(),
        Span::styled(out, ost),
        sp,
        Span::styled(first, st),
    ]);
    Paragraph::new(Line::from(spans))
        .style(st)
        .render(area, buf);
}
