//! Command palette and `:` command-line overlay renderer.

use dbc_app::command::{self, CommandContext};
use dbc_app::palette::{PaletteForm, PaletteItem, PaletteState};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget, Wrap};
use unicode_width::UnicodeWidthChar;

use crate::{panes, theme};

const MAX_ITEMS: usize = 12;

/// Renders the command palette overlay into `frame` and positions the input cursor.
pub fn render(p: &PaletteState, frame: &mut Frame) {
    let area = frame.area();
    if let Some(pos) = render_inner(p, area, frame.buffer_mut()) {
        frame.set_cursor_position(pos);
    }
}

/// Renders the command palette overlay centered inside `area` directly into `buf`.
pub fn render_palette(p: &PaletteState, area: Rect, buf: &mut Buffer) {
    let _ = render_inner(p, area, buf);
}

fn render_inner(p: &PaletteState, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
    if area.is_empty() {
        return None;
    }
    let w = u16::try_from(((u32::from(area.width) * 60) / 100).max(40))
        .unwrap_or(area.width)
        .min(area.width);
    let comp = p.completions.join("  ");
    let comp_rows = wrapped_height(&comp, w.saturating_sub(2));
    let item_rows = if p.form == PaletteForm::Fuzzy {
        u16::try_from(p.items.len().min(MAX_ITEMS)).unwrap_or(u16::MAX)
    } else {
        0
    };
    let h = 3_u16
        .saturating_add(u16::from(p.error.is_some()))
        .saturating_add(comp_rows)
        .saturating_add(item_rows);
    let title = match p.form {
        PaletteForm::Fuzzy => " Command Palette ",
        PaletteForm::CommandLine => " Command ",
    };
    let inner = panes::modal_inner_buf(title, w, h, area, buf)?;
    let (mut y, bottom) = (inner.y, inner.bottom());

    let cursor_pos = render_input(p, Rect::new(inner.x, y, inner.width, 1), buf);
    y += 1;
    if let Some(err) = &p.error
        && y < bottom
    {
        Paragraph::new(err.as_str())
            .style(theme::PALETTE_ERROR)
            .render(Rect::new(inner.x, y, inner.width, 1), buf);
        y += 1;
    }
    if !comp.is_empty() && y < bottom {
        let rows = comp_rows.min(bottom - y);
        let style = theme::OVERLAY.fg(theme::MUTED.fg.unwrap_or_default());
        Paragraph::new(comp)
            .style(style)
            .wrap(Wrap { trim: true })
            .render(Rect::new(inner.x, y, inner.width, rows), buf);
        y += rows;
    }
    if p.form == PaletteForm::Fuzzy && y < bottom {
        let vis = usize::from(bottom - y).min(MAX_ITEMS);
        let off = p.selected.saturating_add(1).saturating_sub(vis);
        for (i, item) in p.items.iter().enumerate().skip(off).take(vis) {
            render_item(
                item,
                i == p.selected,
                Rect::new(inner.x, y, inner.width, 1),
                buf,
            );
            y += 1;
        }
    }
    cursor_pos
}

fn render_input(p: &PaletteState, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
    let mut spans = Vec::new();
    let prefix_w = if p.form == PaletteForm::Fuzzy {
        spans.push(Span::styled("> ", theme::OVERLAY.patch(theme::SUBTEXT)));
        2_usize
    } else {
        0_usize
    };
    let avail = usize::from(area.width).saturating_sub(prefix_w);
    let cur_disp: usize = p
        .input
        .chars()
        .take(p.cursor)
        .map(|c| c.width().unwrap_or(0))
        .sum();
    let scroll = cur_disp.saturating_add(1).saturating_sub(avail);
    let mut disp = 0_usize;
    let visible: String = p
        .input
        .chars()
        .filter(|c| {
            disp += c.width().unwrap_or(0);
            disp > scroll
        })
        .collect();
    spans.push(Span::styled(visible, theme::OVERLAY));
    Paragraph::new(Line::from(spans))
        .style(theme::OVERLAY)
        .render(area, buf);
    let x = area.x
        + u16::try_from(prefix_w + (cur_disp - scroll).min(avail.saturating_sub(1))).unwrap_or(0);
    (x < area.right()).then_some((x, area.y))
}

fn render_item(item: &PaletteItem, selected: bool, area: Rect, buf: &mut Buffer) {
    let row_style = if selected {
        theme::ACTIVE_ROW
    } else {
        theme::OVERLAY
    };
    let bg = row_style.bg.unwrap_or_default();
    let unavail = theme::PALETTE_UNAVAILABLE.bg(bg);
    let (name_st, desc_st, match_st) = if item.available {
        (row_style, theme::MUTED.bg(bg), theme::PALETTE_MATCH.bg(bg))
    } else {
        (unavail, unavail, unavail)
    };
    let mut spans = Vec::new();
    push_highlighted(
        &mut spans,
        item.name,
        0,
        &item.match_indices,
        name_st,
        match_st,
    );
    spans.push(Span::styled("  ", name_st));
    if !item.available && selected {
        let reason = match command::spec(item.id).context {
            CommandContext::Connected => "requires connection",
            _ => "not available in this context",
        };
        spans.push(Span::styled(format!("— {reason}"), unavail));
    } else {
        let offset = item.name.chars().count() + 1;
        push_highlighted(
            &mut spans,
            item.description,
            offset,
            &item.match_indices,
            desc_st,
            match_st,
        );
    }
    Paragraph::new(Line::from(spans))
        .style(row_style)
        .render(area, buf);
}

fn push_highlighted(
    spans: &mut Vec<Span<'static>>,
    text: &str,
    offset: usize,
    indices: &[u32],
    base: Style,
    hi: Style,
) {
    let (mut run, mut cur) = (String::new(), None);
    for (i, ch) in text.chars().enumerate() {
        let st = if u32::try_from(offset + i).is_ok_and(|n| indices.binary_search(&n).is_ok()) {
            hi
        } else {
            base
        };
        if cur != Some(st) {
            if let Some(prev) = cur {
                spans.push(Span::styled(std::mem::take(&mut run), prev));
            }
            cur = Some(st);
        }
        run.push(ch);
    }
    if let Some(prev) = cur {
        spans.push(Span::styled(run, prev));
    }
}

fn wrapped_height(text: &str, width: u16) -> u16 {
    let w = usize::from(width);
    if w == 0 || text.is_empty() {
        return 0;
    }
    let (mut lines, mut col) = (1_u16, 0_usize);
    for word in text.split_whitespace() {
        let len: usize = word.chars().map(|c| c.width().unwrap_or(0)).sum();
        if col == 0 || col + 2 + len > w {
            if col > 0 {
                lines = lines.saturating_add(1);
            }
            col = len.min(w);
        } else {
            col += 2 + len;
        }
    }
    lines
}
