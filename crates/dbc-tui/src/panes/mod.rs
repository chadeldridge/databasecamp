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

use std::borrow::Cow;

use datagear::template::VarDecl;
use dbc_app::theme::{Rgb, mocha};
use dbc_app::{Focus, State};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, Paragraph, Widget};
use unicode_width::UnicodeWidthChar;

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
    buf: &mut Buffer,
) -> Option<Rect> {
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

pub(crate) fn scaled_dim(avail: u16, pct: u32, min: u32) -> u16 {
    u16::try_from(((u32::from(avail) * pct) / 100).max(min))
        .unwrap_or(avail)
        .min(avail)
}

pub(crate) const fn scroll_offset(selected: usize, visible: usize) -> usize {
    selected.saturating_add(1).saturating_sub(visible)
}

pub(crate) fn hint_line(text: &str, fg: Rgb) -> Line<'_> {
    Line::styled(text, theme::OVERLAY.fg(theme::color(fg)))
}

pub(crate) fn render_hint(text: &str, fg: Rgb, area: Rect, buf: &mut Buffer) {
    Paragraph::new(hint_line(text, fg)).render(area, buf);
}

pub(crate) fn render_text_input(
    prefix: &str,
    text: &str,
    cursor_chars: Option<usize>,
    row_style: Style,
    text_style: Style,
    area: Rect,
    buf: &mut Buffer,
) -> Option<(u16, u16)> {
    let prefix_w = prefix.len();
    let avail = usize::from(area.width).saturating_sub(prefix_w);
    let cur_disp: usize = text
        .chars()
        .take(cursor_chars.unwrap_or(usize::MAX))
        .map(|c| c.width().unwrap_or(0))
        .sum();
    let scroll = cur_disp.saturating_add(1).saturating_sub(avail);
    let visible: Cow<'_, str> = if scroll == 0 {
        Cow::Borrowed(text)
    } else {
        let mut disp = 0_usize;
        Cow::Owned(
            text.chars()
                .filter(|c| {
                    disp += c.width().unwrap_or(0);
                    disp > scroll
                })
                .collect(),
        )
    };
    let mut spans = Vec::with_capacity(2);
    if !prefix.is_empty() {
        spans.push(Span::styled(prefix, row_style.patch(theme::SUBTEXT)));
    }
    spans.push(Span::styled(visible, text_style));
    Paragraph::new(Line::from(spans))
        .style(row_style)
        .render(area, buf);
    let col = prefix_w + cur_disp.saturating_sub(scroll).min(avail.saturating_sub(1));
    let x = area.x + u16::try_from(col).unwrap_or(0);
    (x < area.right()).then_some((x, area.y))
}

pub(crate) fn format_var_meta(decl: &VarDecl, include_default: bool) -> String {
    let ty = format!("{:?}", decl.ty).to_ascii_lowercase();
    let nu = if decl.nullable { ", nullable" } else { "" };
    let se = if decl.secret { ", secret" } else { "" };
    if include_default && let Some(v) = decl.default.as_deref() {
        format!("{ty}{nu}{se}, default = {v:?}")
    } else {
        format!("{ty}{nu}{se}")
    }
}

pub(crate) fn render_tabs<'a>(
    tabs: impl IntoIterator<Item = (&'a str, Option<(&'a str, Rgb)>)>,
    active: usize,
    f: &mut Frame,
    area: Rect,
) {
    let off = theme::HEADER.fg(theme::color(mocha::SUBTEXT0));
    let on = theme::ACTIVE_ROW.add_modifier(Modifier::BOLD);
    let mut sp = Vec::new();
    for (i, (title, suffix)) in tabs.into_iter().enumerate() {
        if i > 0 {
            sp.push(Span::styled(" ", theme::HEADER));
        }
        let st = if i == active { on } else { off };
        if let Some((suf, fg)) = suffix {
            sp.push(Span::styled(format!(" {title}"), st));
            sp.push(Span::styled(format!("{suf} "), st.fg(theme::color(fg))));
        } else {
            sp.push(Span::styled(format!(" {title} "), st));
        }
    }
    f.render_widget(Paragraph::new(Line::from(sp)).style(theme::HEADER), area);
}

pub(crate) fn render_list(lines: Vec<Line<'_>>, sel: usize, f: &mut Frame, area: Rect) {
    let vis = usize::from(area.height);
    let off = scroll_offset(sel, vis);
    let mut items = Vec::with_capacity(vis);
    let (a, c) = (theme::ACTIVE_ROW, theme::CANVAS);
    for (i, l) in lines.into_iter().enumerate().skip(off).take(vis) {
        let st = if i == sel { a } else { c };
        items.push(ListItem::new(l).style(st));
    }
    f.render_widget(List::new(items).style(theme::CANVAS), area);
}
