//! Access-mode escalation confirmation overlay renderer.

use datagear::AccessMode;
use dbc_app::{ConfirmState, Conn, State, mode::confirm_prompt};
use ratatui::{
    Frame,
    widgets::{Paragraph, Wrap},
};

use crate::{panes, theme};

pub fn render(state: &State, confirm: &ConfirmState, frame: &mut Frame) {
    let from = if let Conn::Connected(i) = &state.conn {
        i.mode
    } else {
        AccessMode::View
    };
    if let Some(inner) = panes::modal_inner(" Confirm Mode Escalation ", 74, 9, frame) {
        let p = Paragraph::new(confirm_prompt(confirm, from)).style(theme::OVERLAY);
        frame.render_widget(p.wrap(Wrap { trim: false }), inner);
    }
}
