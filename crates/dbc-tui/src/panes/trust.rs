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
    let w = panes::scaled_dim(area.width, 80, 48);
    let h = panes::scaled_dim(area.height, 80, 10);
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
    panes::render_hint(
        "y / Enter = trust   n / Esc / q = cancel   Up/Down = scroll",
        mocha::OVERLAY0,
        hint,
        buf,
    );
}

fn format_diff_line(line: &DiffLine) -> Line<'_> {
    match line {
        DiffLine::Same(text) => Line::styled(format!(" {text}"), SAME_STYLE),
        DiffLine::Added(text) => Line::styled(format!("+{text}"), ADDED_STYLE),
        DiffLine::Removed(text) => Line::styled(format!("-{text}"), REMOVED_STYLE),
    }
}
