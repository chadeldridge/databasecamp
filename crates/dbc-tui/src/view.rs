//! Top-level pure TUI view function.

use std::time::Instant;

use dbc_app::{Focus, Overlay, OverlayKind, State};
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::widgets::{Block, Paragraph, Wrap};

use crate::layout::{self, LayoutKind};
use crate::{panes, theme};

/// Renders the entire application `state` into `frame` at monotonic timestamp `now`.
pub fn view(state: &State, frame: &mut Frame, now: Instant) {
    let area = frame.area();
    if area.is_empty() {
        return;
    }
    frame.render_widget(Block::new().style(theme::CANVAS), area);
    match layout::layout(area, state.focus) {
        LayoutKind::TooSmall { status } => {
            let nh = area.height.saturating_sub(status.height);
            if nh > 0 {
                let p = Paragraph::new("Terminal too small").alignment(Alignment::Center);
                let r = Rect::new(area.x, area.y, area.width, nh);
                frame.render_widget(p.wrap(Wrap { trim: true }).style(theme::MUTED), r);
            }
            panes::status::render(state, frame, status, now);
        }
        LayoutKind::Narrow(a) | LayoutKind::Full(a) => {
            let foc = |f| state.overlay_kind() == OverlayKind::None && state.focus == f;
            if let Some(r) = a.connections {
                panes::connections::render(state, frame, r, foc(Focus::Connections));
            }
            if let Some(r) = a.schema {
                panes::schema::render(state, frame, r, foc(Focus::Schema));
            }
            if !a.editor.is_empty() {
                panes::editor::render(state, frame, a.editor, foc(Focus::Editor));
            }
            if !a.grid.is_empty() {
                panes::grid::render(state, frame, a.grid, foc(Focus::Grid));
            }
            panes::status::render(state, frame, a.status, now);
            match &state.overlay {
                Overlay::Confirm(c) => panes::confirm::render(state, c, frame),
                Overlay::RunChoice(rc) => panes::run_choice::render(rc, frame),
                Overlay::Palette(p) => panes::palette::render(p, frame),
                Overlay::SubstituteConfirm(sub) => panes::substitute::render(sub, frame),
                Overlay::Info { title, body } => panes::info::render(title, body, frame),
                Overlay::ScriptBrowser(b) => panes::scripts::render(state, b, frame),
                Overlay::Trust(t) => panes::trust::render(t, frame),
                Overlay::VarForm(v) => panes::varform::render(v, frame),
                Overlay::History(h) => panes::history::render(h, frame),
                Overlay::Approve(a) => panes::approve::render(a, frame),
                Overlay::None => {}
            }
        }
    }
}
