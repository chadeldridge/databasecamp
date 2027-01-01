//! Saved-script variable input form overlay renderer.

use dbc_app::scripts::varform::{VarField, VarFormState};
use dbc_app::theme::mocha;
use ratatui::buffer::Buffer;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};
use ratatui::{Frame, layout::Rect, style::Modifier};

use crate::{panes, theme};

const HINT: &str = "Tab/Up/Down = move   Enter/Ctrl+Enter = run   Esc = cancel";

/// Renders the variable input form overlay into `frame` and positions the cursor.
pub fn render(form: &VarFormState, frame: &mut Frame) {
    if let Some(pos) = render_inner(form, frame.area(), frame.buffer_mut()) {
        frame.set_cursor_position(pos);
    }
}

fn render_inner(form: &VarFormState, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
    if area.is_empty() {
        return None;
    }
    let width = panes::scaled_dim(area.width, 70, 52);
    let frows = |f: &VarField| 2 + usize::from(f.error.is_some());
    let height = u16::try_from(form.fields.iter().map(frows).sum::<usize>() + 3)
        .unwrap_or(area.height)
        .min(area.height);
    let title = format!(" Run Script: {} ", form.script_id);
    let inner = panes::modal_inner_buf(&title, width, height, area, buf)?;
    let hint_y = inner.bottom().saturating_sub(1);
    let bottom = if inner.height > 1 {
        hint_y
    } else {
        inner.bottom()
    };
    let avail = usize::from(bottom.saturating_sub(inner.y));
    let focus = form.focus.min(form.fields.len().saturating_sub(1));
    let (mut used, mut start) = (0, focus);
    for idx in (0..=focus).rev() {
        let Some(field) = form.fields.get(idx) else {
            break;
        };
        if used + frows(field) > avail && idx < focus {
            break;
        }
        (used, start) = (used + frows(field), idx);
    }
    let (mut y, mut cursor) = (inner.y, None);
    let row = |y| Rect::new(inner.x, y, inner.width, 1);
    for (idx, field) in form.fields.iter().enumerate().skip(start) {
        if y >= bottom {
            break;
        }
        let foc = idx == form.focus;
        let fg = theme::color(if foc { mocha::BLUE } else { mocha::TEXT });
        let st = theme::OVERLAY.add_modifier(Modifier::BOLD).fg(fg);
        let sub = theme::OVERLAY.patch(theme::SUBTEXT);
        let lbl = Line::from(vec![
            Span::styled(&field.name, st),
            Span::styled(
                format!(" ({})", panes::format_var_meta(&field.decl, false)),
                sub,
            ),
        ]);
        Paragraph::new(lbl)
            .style(theme::OVERLAY)
            .render(row(y), buf);
        y += 1;
        if y >= bottom {
            break;
        }
        let pos = render_input(field, foc, row(y), buf);
        if foc {
            cursor = pos;
        }
        y += 1;
        if let Some(err) = &field.error
            && y < bottom
        {
            let err_p = Paragraph::new(format!("  {err}")).style(theme::PALETTE_ERROR);
            err_p.render(row(y), buf);
            y += 1;
        }
    }
    if inner.height > 1 {
        panes::render_hint(HINT, mocha::OVERLAY0, row(hint_y), buf);
    }
    cursor
}

fn render_input(f: &VarField, foc: bool, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
    let row = if foc {
        theme::ACTIVE_ROW
    } else {
        theme::OVERLAY
    };
    if !f.dirty
        && f.input.is_empty()
        && let Some(ph) = &f.decl.default
    {
        let st = theme::MUTED.bg(row.bg.unwrap_or_default());
        panes::render_text_input("> ", ph, Some(0), row, st, area, buf)
    } else {
        let val = f.display_value();
        panes::render_text_input("> ", &val, None, row, row, area, buf)
    }
}
