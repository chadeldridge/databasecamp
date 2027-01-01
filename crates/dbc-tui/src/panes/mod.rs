//! Individual workspace pane and overlay renderers.

pub mod approve;
pub mod confirm;
pub mod connections;
pub mod editor;
pub mod grid;
pub mod history;
pub mod info;
pub mod palette;
pub mod run_choice;
pub mod schema;
pub mod scripts;
pub mod status;
pub mod substitute;
pub mod trust;
pub mod varform;

use dbc_app::{Focus, State, theme::mocha};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, Paragraph};

use crate::{layout, theme};

pub(crate) fn pane_inner(
    state: &State,
    pane: Focus,
    foc: bool,
    f: &mut Frame,
    area: Rect,
) -> Option<Rect> {
    let ts = if foc {
        theme::border(true)
    } else {
        theme::SUBTEXT
    };
    let title = format!(" {} ", state.pane_title(pane));
    let b = Block::bordered().title(title).title_style(ts);
    let b = b.border_style(theme::border(foc)).style(theme::CANVAS);
    let inner = b.inner(area);
    f.render_widget(b, area);
    (!inner.is_empty()).then_some(inner)
}

pub(crate) fn modal_inner(title: &str, w: u16, h: u16, f: &mut Frame) -> Option<Rect> {
    modal_inner_buf(title, w, h, f.area(), f.buffer_mut())
}

pub(crate) fn modal_inner_buf(
    title: &str,
    w: u16,
    h: u16,
    area: Rect,
    buf: &mut ratatui::buffer::Buffer,
) -> Option<Rect> {
    use ratatui::widgets::Widget;
    let rect = layout::centered_rect(area, w, h);
    if rect.is_empty() {
        return None;
    }
    Clear.render(rect, buf);
    let b = Block::bordered()
        .title(title)
        .border_style(theme::border(true))
        .style(theme::OVERLAY);
    let inner = b.inner(rect);
    b.render(rect, buf);
    (!inner.is_empty()).then_some(inner)
}

pub(crate) fn render_tabs<'a>(
    titles: impl IntoIterator<Item = &'a str>,
    active: usize,
    f: &mut Frame,
    area: Rect,
) {
    let off = theme::HEADER.fg(theme::color(mocha::SUBTEXT0));
    let on = theme::ACTIVE_ROW.add_modifier(Modifier::BOLD);
    let mut sp = Vec::new();
    for (i, t) in titles.into_iter().enumerate() {
        if i > 0 {
            sp.push(Span::styled(" ", theme::HEADER));
        }
        let st = if i == active { on } else { off };
        sp.push(Span::styled(format!(" {t} "), st));
    }
    f.render_widget(Paragraph::new(Line::from(sp)).style(theme::HEADER), area);
}

pub(crate) fn render_list(lines: Vec<Line<'_>>, sel: usize, f: &mut Frame, area: Rect) {
    let vis = usize::from(area.height);
    let off = sel.saturating_add(1).saturating_sub(vis);
    let mut items = Vec::with_capacity(vis);
    let (a, c) = (theme::ACTIVE_ROW, theme::CANVAS);
    for (i, l) in lines.into_iter().enumerate().skip(off).take(vis) {
        let st = if i == sel { a } else { c };
        items.push(ListItem::new(l).style(st));
    }
    f.render_widget(List::new(items).style(theme::CANVAS), area);
}
