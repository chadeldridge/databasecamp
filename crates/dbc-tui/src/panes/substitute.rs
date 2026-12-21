//! Interactive `:s/.../.../c` substitution confirmation overlay renderer.

use dbc_app::palette::ex::SubstituteConfirmState;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Widget, Wrap};

use crate::{panes, theme};

/// Renders the `:s/.../.../c` confirmation overlay into `frame`.
pub fn render(sub: &SubstituteConfirmState, frame: &mut Frame) {
    render_substitute_confirm(sub, frame.area(), frame.buffer_mut());
}

/// Renders the `:s/.../.../c` confirmation overlay centered inside `area` directly into `buf`.
pub fn render_substitute_confirm(sub: &SubstituteConfirmState, area: Rect, buf: &mut Buffer) {
    let Some(inner) = panes::modal_inner_buf(" Replace? ", 64, 5, area, buf) else {
        return;
    };
    let hint_style = theme::OVERLAY.fg(theme::MUTED.fg.unwrap_or_default());
    let lines = vec![
        Line::styled(
            format!(
                "Replace with \"{}\" at line {}, col {} ({} done)",
                sub.cmd.replacement,
                sub.line + 1,
                sub.byte + 1,
                sub.done
            ),
            theme::OVERLAY,
        ),
        Line::raw(""),
        Line::styled(
            "y = replace   n = skip   a = all   l = last   q/Esc = quit",
            hint_style,
        ),
    ];
    Paragraph::new(lines)
        .style(theme::OVERLAY)
        .wrap(Wrap { trim: false })
        .render(inner, buf);
}
