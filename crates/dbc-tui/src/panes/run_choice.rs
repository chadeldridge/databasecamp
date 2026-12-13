//! Single-statement vs. full-sequence execution choice overlay renderer.

use dbc_app::RunChoiceState;
use ratatui::{Frame, style::Modifier, text::Line, widgets::Paragraph};

use crate::{panes, theme};

pub fn render(c: &RunChoiceState, frame: &mut Frame) {
    let Some(inner) = panes::modal_inner(" Run SQL ", 68, 9, frame) else {
        return;
    };
    let max_c = usize::from(inner.width).saturating_sub(6);
    let single = c.single.split_whitespace().collect::<Vec<_>>().join(" ");
    let preview: String = single.chars().take(max_c).collect();
    let st = |i| {
        if c.selected == i {
            theme::ACTIVE_ROW.add_modifier(Modifier::BOLD)
        } else {
            theme::OVERLAY
        }
    };
    let lines = vec![
        Line::styled(
            format!(
                "1. Run statement {} of {}",
                c.single_index + 1,
                c.total_statements
            ),
            st(0),
        ),
        Line::styled(format!("   {preview}"), theme::SUBTEXT),
        Line::raw(""),
        Line::styled(
            format!("2. Run all {} statements", c.total_statements),
            st(1),
        ),
        Line::raw(""),
        Line::styled("Enter = run   1/2 = choose   Esc = cancel", theme::MUTED),
    ];
    frame.render_widget(Paragraph::new(lines).style(theme::OVERLAY), inner);
}
