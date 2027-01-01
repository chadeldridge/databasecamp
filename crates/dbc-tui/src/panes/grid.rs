//! Query result grid pane renderer.

use datagear::Value;
use dbc_app::grid::cell_text;
use dbc_app::{Focus, State, theme::mocha};
use ratatui::Frame;
use ratatui::layout::{Constraint as C, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::widgets::{Cell, Paragraph, Row, Table, Wrap};

use crate::{panes, theme};

pub fn render(state: &State, frame: &mut Frame, area: Rect, focused: bool) {
    let Some(mut area) = panes::pane_inner(state, Focus::Grid, focused, frame, area) else {
        return;
    };
    if let Some(err) = &state.grid.error {
        let p = Paragraph::new(err.as_str()).style(theme::CANVAS.fg(theme::color(mocha::RED)));
        if state.grid.results.is_empty() {
            frame.render_widget(p.wrap(Wrap { trim: false }), area);
            return;
        }
        let [ban, rest] = Layout::vertical([C::Length(1), C::Min(0)]).areas(area);
        frame.render_widget(p, ban);
        area = rest;
    }
    if area.is_empty() {
        return;
    }
    let Some(tab) = state.grid.results.get(state.grid.active) else {
        frame.render_widget(Paragraph::new("No results").style(theme::MUTED), area);
        return;
    };
    let sh = u16::from(area.height > 1);
    let [tr, br, sr] = Layout::vertical([C::Length(1), C::Min(0), C::Length(sh)]).areas(area);
    let titles = state.grid.results.iter().map(|t| (t.title.as_str(), None));
    panes::render_tabs(titles, state.grid.active, frame, tr);
    if !sr.is_empty() {
        let st = theme::HEADER.fg(theme::color(mocha::SUBTEXT1));
        frame.render_widget(Paragraph::new(tab.summary()).style(st), sr);
    }
    if br.is_empty() {
        return;
    }
    if tab.result.columns.is_empty() {
        frame.render_widget(Paragraph::new(tab.summary()).style(theme::CANVAS), br);
        return;
    }
    let (mut cols, mut used, max_w) = (Vec::new(), 0usize, usize::from(br.width));
    for c in tab.scroll.1..tab.result.columns.len() {
        let w = tab.widths.get(c).copied().unwrap_or(3);
        let need = usize::from(!cols.is_empty()) + usize::from(w);
        if used + need > max_w && !cols.is_empty() {
            break;
        }
        cols.push((c, w));
        used += need;
    }
    let hst = theme::HEADER.add_modifier(Modifier::BOLD);
    let hdr = Row::new(cols.iter().map(|&(c, w)| {
        let n = tab
            .result
            .columns
            .get(c)
            .map_or("", |col| col.name.as_str());
        Cell::from(cell_text(&Value::Text(n.to_owned()), w)).style(hst)
    }));
    let sel = theme::SELECTION.add_modifier(Modifier::BOLD);
    let rh = usize::from(br.height.saturating_sub(1));
    let rows = tab
        .result
        .rows
        .iter()
        .skip(tab.scroll.0)
        .take(rh)
        .enumerate()
        .map(|(o, r)| {
            let cur = tab.scroll.0 + o == tab.cursor.0;
            let rst = if cur {
                theme::ACTIVE_ROW
            } else {
                theme::CANVAS
            };
            let cells = cols.iter().map(|&(c, w)| {
                let v = r.get(c).unwrap_or(&Value::Null);
                let st = if cur && c == tab.cursor.1 { sel } else { rst };
                let st = if matches!(v, Value::Null) {
                    st.fg(theme::NULL_FG)
                } else {
                    st
                };
                Cell::from(cell_text(v, w)).style(st)
            });
            Row::new(cells).style(rst)
        });
    let ws = cols.iter().map(|&(_, w)| C::Length(w));
    let tbl = Table::new(rows, ws)
        .header(hdr.style(hst))
        .column_spacing(1);
    frame.render_widget(tbl.style(theme::CANVAS), br);
}
