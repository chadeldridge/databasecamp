//! Saved-scripts browser overlay renderer.

use datapack::script::TrustState;
use dbc_app::State;
use dbc_app::scripts::browser::{self, ScriptBrowserState, ScriptEntry};
use dbc_app::theme::mocha;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};
use unicode_width::UnicodeWidthChar;

use crate::{panes, theme};

const MAX_ITEMS: usize = 12;

/// Renders the saved-scripts browser overlay into `frame` and positions the query cursor.
pub fn render(state: &State, browser: &ScriptBrowserState, frame: &mut Frame) {
    if let Some(pos) = render_inner(state, browser, frame.area(), frame.buffer_mut()) {
        frame.set_cursor_position(pos);
    }
}

fn render_inner(
    state: &State,
    browser: &ScriptBrowserState,
    area: Rect,
    buf: &mut Buffer,
) -> Option<(u16, u16)> {
    if area.is_empty() {
        return None;
    }
    let w = u16::try_from(((u32::from(area.width) * 90) / 100).max(50))
        .unwrap_or(area.width)
        .min(area.width);
    let item_rows = u16::try_from(browser.matches.len().clamp(1, MAX_ITEMS)).unwrap_or(1);
    let h = 3_u16.saturating_add(item_rows).min(area.height);
    let inner = panes::modal_inner_buf(" Scripts ", w, h, area, buf)?;
    let (mut y, bottom) = (inner.y, inner.bottom());

    let cursor_pos = render_query(browser, Rect::new(inner.x, y, inner.width, 1), buf);
    y += 1;
    if y >= bottom {
        return cursor_pos;
    }
    if browser.matches.is_empty() {
        let msg = if state.scripts.loading {
            "Loading script libraries…"
        } else {
            "No matching scripts"
        };
        Paragraph::new(msg)
            .style(theme::OVERLAY.fg(theme::color(mocha::SUBTEXT0)))
            .render(Rect::new(inner.x, y, inner.width, 1), buf);
        return cursor_pos;
    }
    let all = browser::entries(state);
    let vis = usize::from(bottom - y).min(MAX_ITEMS);
    let off = browser.selected.saturating_add(1).saturating_sub(vis);
    for (row_idx, &entry_idx) in browser.matches.iter().enumerate().skip(off).take(vis) {
        if let Some(&entry) = all.get(entry_idx) {
            let row = Rect::new(inner.x, y, inner.width, 1);
            render_row(entry, state, row_idx == browser.selected, row, buf);
            y += 1;
        }
    }
    cursor_pos
}

fn render_query(browser: &ScriptBrowserState, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
    let prefix = "> ";
    let avail = usize::from(area.width).saturating_sub(prefix.len());
    let cur_disp: usize = browser.query.chars().map(|c| c.width().unwrap_or(0)).sum();
    let scroll = cur_disp.saturating_add(1).saturating_sub(avail);
    let mut disp = 0_usize;
    let visible: String = browser
        .query
        .chars()
        .filter(|c| {
            disp += c.width().unwrap_or(0);
            disp > scroll
        })
        .collect();
    let line = Line::from(vec![
        Span::styled(prefix, theme::OVERLAY.patch(theme::SUBTEXT)),
        Span::styled(visible, theme::OVERLAY),
    ]);
    Paragraph::new(line).style(theme::OVERLAY).render(area, buf);
    let x = area.x
        + u16::try_from(prefix.len() + (cur_disp - scroll).min(avail.saturating_sub(1)))
            .unwrap_or(0);
    (x < area.right()).then_some((x, area.y))
}

fn render_row(entry: ScriptEntry<'_>, state: &State, selected: bool, area: Rect, buf: &mut Buffer) {
    let row_style = if selected {
        theme::ACTIVE_ROW
    } else {
        theme::OVERLAY
    };
    let bg = row_style.bg.unwrap_or_default();
    let badge = browser::trust_badge(&entry.library.trust);
    let badge_color = match entry.library.trust {
        TrustState::Personal => mocha::SAPPHIRE,
        TrustState::Trusted => mocha::GREEN,
        TrustState::Untrusted => mocha::PEACH,
        TrustState::Changed { .. } => mocha::RED,
    };
    let count = browser::approval_count(entry, &state.conn);
    let count_st = if count > 0 {
        Style::new().fg(theme::color(mocha::SAPPHIRE)).bg(bg)
    } else {
        theme::MUTED.bg(bg)
    };
    let sep = Span::styled("  ", row_style);
    let mut spans = vec![Span::styled(entry.script.id.clone(), row_style)];
    if let Ok(file) = &entry.script.file
        && !file.name.is_empty()
    {
        spans.extend([
            sep.clone(),
            Span::styled(file.name.clone(), theme::SUBTEXT.bg(bg)),
        ]);
    }
    let badge_st = Style::new()
        .fg(theme::color(badge_color))
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    spans.extend([
        sep.clone(),
        Span::styled(format!("[{badge}]"), badge_st),
        sep.clone(),
        Span::styled(count.to_string(), count_st),
    ]);
    if let Err(err) = &entry.script.file {
        let err_st = Style::new().fg(theme::color(mocha::RED)).bg(bg);
        spans.extend([sep, Span::styled(format!("! {err}"), err_st)]);
    }
    Paragraph::new(Line::from(spans))
        .style(row_style)
        .render(area, buf);
}
