//! SQL editor pane renderer (tab bar, line-number gutter, selection, wide-char cursor).

use dbc_app::editor::{STALE_APPROVAL_SUFFIX, Selection};
use dbc_app::vim::search;
use dbc_app::{Focus, OverlayKind, ScriptCheck, State, theme::mocha};
use ratatui::Frame;
use ratatui::layout::{Constraint as C, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthChar;

use crate::{panes, theme};

pub fn render(state: &State, frame: &mut Frame, area: Rect, focused: bool) {
    let Some(inner) = panes::pane_inner(state, Focus::Editor, focused, frame, area) else {
        return;
    };
    let [tab_r, body] = Layout::vertical([C::Length(1), C::Min(0)]).areas(inner);
    let tabs = state.editor.tabs.iter().map(|t| {
        let suffix = (t.check == ScriptCheck::NoLongerApplies)
            .then_some((STALE_APPROVAL_SUFFIX, mocha::PEACH));
        (t.title.as_str(), suffix)
    });
    panes::render_tabs(tabs, state.editor.active, frame, tab_r);
    if body.is_empty() {
        return;
    }
    let ed = state.editor.current();
    let buf = &ed.buffer;
    let total = buf.line_count();
    let d = total.to_string().len().max(2);
    let gw = u16::try_from(d + 1).unwrap_or(u16::MAX);
    let (cl, _) = buf.line_col(buf.cursor());
    let cd = buf.display_col(buf.cursor());
    let bh = usize::from(body.height);
    let sr = ed.scroll.0.clamp((cl + 1).saturating_sub(bh), cl);
    let tw = usize::from(body.width.saturating_sub(gw));
    let sc = if tw == 0 {
        0
    } else {
        ed.scroll.1.clamp((cd + 1).saturating_sub(tw), cd)
    };
    let sel = buf
        .selection()
        .map(Selection::range)
        .filter(|r| !r.is_empty());
    let rel = state.vim_mode() && state.vim_options.relative_line_numbers;
    let vis_end = (sr + bh).min(total);
    let matches = state
        .vim
        .search()
        .map(|s| search::matches_in(buf, s, sr..vis_end))
        .unwrap_or_default();
    let mut mi = 0;
    let mut lines = Vec::with_capacity(bh);
    for i in sr..vis_end {
        let num = if rel && i != cl {
            cl.abs_diff(i)
        } else {
            i + 1
        };
        let g_style = if i == cl {
            theme::LINE_NUM_CURRENT
        } else {
            theme::LINE_NUM
        };
        let mut sp = vec![Span::styled(format!("{num:>d$} "), g_style)];
        let (start, mut disp, mut run, mut cur) = (buf.line_to_char(i), 0, String::new(), None);
        for (off, ch) in buf.line_text(i).chars().enumerate() {
            disp += ch.width().unwrap_or(0);
            if disp <= sc {
                continue;
            }
            let idx = start + off;
            while mi < matches.len() && matches[mi].end <= idx {
                mi += 1;
            }
            let cell = if sel.as_ref().is_some_and(|r| r.contains(&idx)) {
                theme::SELECTION
            } else if matches.get(mi).is_some_and(|r| r.contains(&idx)) {
                theme::SEARCH_MATCH
            } else {
                theme::CANVAS
            };
            if cur != Some(cell) {
                if let Some(p) = cur {
                    sp.push(Span::styled(std::mem::take(&mut run), p));
                }
                cur = Some(cell);
            }
            run.push(ch);
        }
        if let Some(p) = cur {
            sp.push(Span::styled(run, p));
        }
        lines.push(Line::from(sp));
    }
    frame.render_widget(Paragraph::new(lines).style(theme::CANVAS), body);
    if focused && state.overlay_kind() == OverlayKind::None && cl >= sr && cd >= sc {
        let cx = body.x + gw + u16::try_from(cd - sc).unwrap_or(u16::MAX);
        let cy = body.y + u16::try_from(cl - sr).unwrap_or(u16::MAX);
        if cx < body.right() && cy < body.bottom() {
            frame.set_cursor_position((cx, cy));
        }
    }
}
