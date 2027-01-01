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
    let w = panes::scaled_dim(area.width, 90, 50);
    let item_rows = u16::try_from(browser.matches.len().clamp(1, MAX_ITEMS)).unwrap_or(1);
    let h = 3_u16.saturating_add(item_rows).min(area.height);
    let inner = panes::modal_inner_buf(" Scripts ", w, h, area, buf)?;
    let (mut y, bottom) = (inner.y, inner.bottom());

    let cursor_pos = panes::render_text_input(
        "> ",
        &browser.query,
        None,
        theme::OVERLAY,
        theme::OVERLAY,
        Rect::new(inner.x, y, inner.width, 1),
        buf,
    );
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
    let off = panes::scroll_offset(browser.selected, vis);
    for (row_idx, &entry_idx) in browser.matches.iter().enumerate().skip(off).take(vis) {
        if let Some(&entry) = all.get(entry_idx) {
            let row = Rect::new(inner.x, y, inner.width, 1);
            render_row(entry, state, row_idx == browser.selected, row, buf);
            y += 1;
        }
    }
    cursor_pos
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
