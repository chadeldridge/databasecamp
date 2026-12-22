//! Script library trust-review diff overlay renderer.

use dbc_app::scripts::diff::DiffLine;
use dbc_app::scripts::trust::TrustReviewState;
use dbc_app::theme::mocha;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint as C, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Widget};

use crate::{panes, theme};

const ADDED_STYLE: Style = theme::OVERLAY.fg(theme::color(mocha::GREEN));
const REMOVED_STYLE: Style = theme::OVERLAY.fg(theme::color(mocha::RED));
const SAME_STYLE: Style = theme::OVERLAY.fg(theme::color(mocha::SUBTEXT0));

/// Renders the trust-review diff overlay into `frame`.
pub fn render(review: &TrustReviewState, frame: &mut Frame) {
    render_trust(review, frame.area(), frame.buffer_mut());
}

/// Renders the trust-review diff overlay centered inside `area` directly into `buf`.
pub fn render_trust(review: &TrustReviewState, area: Rect, buf: &mut Buffer) {
    if area.is_empty() {
        return;
    }
    let w = u16::try_from(((u32::from(area.width) * 80) / 100).max(48))
        .unwrap_or(area.width)
        .min(area.width);
    let h = u16::try_from(((u32::from(area.height) * 80) / 100).max(10))
        .unwrap_or(area.height)
        .min(area.height);
    let title = format!(" Trust Library: {} ", review.lib_label);
    let Some(inner) = panes::modal_inner_buf(&title, w, h, area, buf) else {
        return;
    };
    let [hdr, body, hint] = Layout::vertical([C::Length(1), C::Min(0), C::Length(1)]).areas(inner);
    let path_line = Line::styled(review.lib_dir.display().to_string(), SAME_STYLE);
    Paragraph::new(path_line).render(hdr, buf);
    let lines: Vec<Line<'_>> = review
        .diff
        .iter()
        .skip(review.scroll)
        .take(usize::from(body.height))
        .map(format_diff_line)
        .collect();
    Paragraph::new(lines)
        .style(theme::OVERLAY)
        .render(body, buf);
    let hint_text = "y / Enter = trust   n / Esc / q = cancel   Up/Down = scroll";
    let hint_style = theme::OVERLAY.fg(theme::color(mocha::OVERLAY0));
    Paragraph::new(Line::styled(hint_text, hint_style)).render(hint, buf);
}

fn format_diff_line(line: &DiffLine) -> Line<'_> {
    match line {
        DiffLine::Same(text) => Line::styled(format!(" {text}"), SAME_STYLE),
        DiffLine::Added(text) => Line::styled(format!("+{text}"), ADDED_STYLE),
        DiffLine::Removed(text) => Line::styled(format!("-{text}"), REMOVED_STYLE),
    }
}
