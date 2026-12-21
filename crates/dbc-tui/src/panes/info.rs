//! Informational modal overlay renderer (for example `:help`).

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint as C, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Widget, Wrap};

use crate::{panes, theme};

/// Renders an informational overlay with `title` and `body` into `frame`.
pub fn render(title: &str, body: &str, frame: &mut Frame) {
    render_info(title, body, frame.area(), frame.buffer_mut());
}

/// Renders an informational overlay centered inside `area` directly into `buf`.
pub fn render_info(title: &str, body: &str, area: Rect, buf: &mut Buffer) {
    if area.is_empty() {
        return;
    }
    let w = u16::try_from(((u32::from(area.width) * 70) / 100).max(40))
        .unwrap_or(area.width)
        .min(area.width);
    let inner_w = usize::from(w.saturating_sub(2)).max(1);
    let body_rows: usize = body
        .lines()
        .map(|l| l.chars().count().max(1).div_ceil(inner_w))
        .sum();
    let h = u16::try_from(body_rows.max(1).saturating_add(4)).unwrap_or(area.height);
    let Some(inner) = panes::modal_inner_buf(&format!(" {title} "), w, h, area, buf) else {
        return;
    };
    if inner.height >= 2 {
        let [body_area, hint_area] = Layout::vertical([C::Min(0), C::Length(1)]).areas(inner);
        Paragraph::new(body)
            .style(theme::OVERLAY)
            .wrap(Wrap { trim: false })
            .render(body_area, buf);
        let hint_style = theme::OVERLAY.fg(theme::MUTED.fg.unwrap_or_default());
        Paragraph::new(Line::styled("Esc / Enter / q = close", hint_style)).render(hint_area, buf);
    } else {
        Paragraph::new(body)
            .style(theme::OVERLAY)
            .wrap(Wrap { trim: false })
            .render(inner, buf);
    }
}
