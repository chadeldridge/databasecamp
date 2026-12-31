//! Query history browser overlay renderer.

use datapack::history::{HistoryEntry, HistoryOutcome};
use dbc_app::theme::mocha;
use dbc_app::{HistoryOverlayState, mode_badge};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};
use unicode_width::UnicodeWidthChar;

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
    let w = u16::try_from(((u32::from(area.width) * 92) / 100).max(60))
        .unwrap_or(area.width)
        .min(area.width);
    let rows = u16::try_from(h.matches.len().clamp(1, MAX_ITEMS)).unwrap_or(1);
    let height = 3_u16.saturating_add(rows).min(area.height);
    let inner = panes::modal_inner_buf(" History ", w, height, area, buf)?;
    let (mut y, bottom) = (inner.y, inner.bottom());
    let cursor = render_query(&h.query, Rect::new(inner.x, y, inner.width, 1), buf);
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
    let off = h.selected.saturating_add(1).saturating_sub(vis);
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

fn render_query(query: &str, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
    let avail = usize::from(area.width).saturating_sub(2);
    let cur: usize = query.chars().map(|c| c.width().unwrap_or(0)).sum();
    let scroll = cur.saturating_add(1).saturating_sub(avail);
    let mut disp = 0_usize;
    let vis: String = query
        .chars()
        .filter(|c| {
            disp += c.width().unwrap_or(0);
            disp > scroll
        })
        .collect();
    let line = Line::from(vec![
        Span::styled("/ ", theme::OVERLAY.patch(theme::SUBTEXT)),
        Span::styled(vis, theme::OVERLAY),
    ]);
    Paragraph::new(line).style(theme::OVERLAY).render(area, buf);
    let col = 2 + (cur - scroll).min(avail.saturating_sub(1));
    let x = area.x + u16::try_from(col).unwrap_or(0);
    (x < area.right()).then_some((x, area.y))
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
        let (tag, col) = match e.verified {
            Some(true) => ("APPROVED", mocha::SAPPHIRE),
            _ => ("APPROVED · UNVERIFIED", mocha::PEACH),
        };
        let tst = Style::new()
            .fg(theme::color(mocha::CRUST))
            .bg(theme::color(col))
            .add_modifier(Modifier::BOLD);
        spans.extend([sp.clone(), Span::styled(tag, tst)]);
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
