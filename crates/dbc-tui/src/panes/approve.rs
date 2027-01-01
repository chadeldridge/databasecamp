//! Saved-script approval review overlay renderer.

use crate::{panes, theme};
use datagear::AccessMode;
use dbc_app::{ApproveField as F, ApproveState, SAFEGUARD_NOTICE, theme::mocha};
use ratatui::layout::{Constraint as C, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget, Wrap};
use ratatui::{Frame, style::Modifier};

const HINT: &str = "Tab/Up/Down = move   v/e/m/a = modes   y + Enter = confirm   Esc = cancel";

fn modal_dim(dim: u16, min: u32) -> u16 {
    u16::try_from(((u32::from(dim) * 92) / 100).max(min))
        .unwrap_or(dim)
        .min(dim)
}

/// Renders the script approval review overlay into `frame`.
pub fn render(ap: &ApproveState, frame: &mut Frame) {
    let area = frame.area();
    let (mw, mh) = (modal_dim(area.width, 60), modal_dim(area.height, 20));
    let Some(r) = panes::modal_inner_buf(
        &format!(" Approve Script: {} ", ap.script_id),
        mw,
        mh,
        area,
        frame.buffer_mut(),
    ) else {
        return;
    };
    let buf = frame.buffer_mut();
    let cols = usize::from(r.width.saturating_sub(8).max(1));
    let nh = u16::try_from(SAFEGUARD_NOTICE.len().div_ceil(cols)).unwrap_or(3);
    let layout = [
        C::Min(0),
        C::Length(6),
        C::Length(1),
        C::Length(nh),
        C::Length(1),
    ];
    let [body, flds, _, notice, hint] = Layout::vertical(layout).areas(r);
    let blue = theme::color(mocha::BLUE);
    let hdr = theme::OVERLAY.fg(blue).add_modifier(Modifier::BOLD);
    let sub = theme::OVERLAY.patch(theme::SUBTEXT);
    let mut ls = vec![Line::styled("SQL:", hdr)];
    for l in ap.sql.lines() {
        ls.push(Line::styled(format!("  {l}"), theme::OVERLAY));
    }
    ls.push(Line::styled("Statements:", hdr));
    for s in &ap.statements {
        ls.push(Line::styled(format!("  {} · {:?}", s.index, s.kind), sub));
    }
    ls.push(Line::styled("Variables:", hdr));
    if ap.vars.is_empty() {
        ls.push(Line::styled("  (none)", sub));
    }
    for (n, d) in &ap.vars {
        let ty = format!("{:?}", d.ty).to_ascii_lowercase();
        let nu = if d.nullable { ", nullable" } else { "" };
        let se = if d.secret { ", secret" } else { "" };
        let df = d
            .default
            .as_deref()
            .map_or(String::new(), |v| format!(", default = {v:?}"));
        ls.push(Line::styled(format!("  {n}: {ty}{nu}{se}{df}"), sub));
    }
    Paragraph::new(ls).style(theme::OVERLAY).render(body, buf);
    let ms = AccessMode::ALL
        .map(|m| format!("[{}] {m}", if ap.modes.contains(&m) { "x" } else { " " }))
        .join("  ");
    let cfm = if ap.confirm {
        "[x] y — press Enter to write approval"
    } else {
        "[ ] type y then Enter to write approval"
    };
    let rows = [
        (F::Modes, "Modes:        ", ms),
        (F::Connections, "Connections:  ", ap.connections.join(", ")),
        (
            F::Environments,
            "Environments: ",
            ap.environments.join(", "),
        ),
        (F::ApprovedBy, "Approved by:  ", ap.approved_by.clone()),
        (F::Note, "Note:         ", ap.note.clone()),
        (F::Confirm, "Confirm:      ", cfm.into()),
    ];
    for (i, (f, l, v)) in rows.into_iter().enumerate() {
        let y = flds.y + u16::try_from(i).unwrap_or(0);
        if y >= flds.bottom() {
            break;
        }
        let foc = ap.focus == f;
        let (row, ls) = if foc {
            (
                theme::ACTIVE_ROW,
                theme::ACTIVE_ROW.fg(blue).add_modifier(Modifier::BOLD),
            )
        } else {
            (
                theme::OVERLAY,
                theme::SUBTEXT.bg(theme::OVERLAY.bg.unwrap_or_default()),
            )
        };
        let rect = Rect::new(flds.x, y, flds.width, 1);
        Paragraph::new(Line::from(vec![Span::styled(l, ls), Span::styled(v, row)]))
            .style(row)
            .render(rect, buf);
    }
    let peach = theme::OVERLAY.fg(theme::color(mocha::PEACH));
    Paragraph::new(SAFEGUARD_NOTICE)
        .style(peach)
        .wrap(Wrap { trim: true })
        .render(notice, buf);
    let ov = theme::OVERLAY.fg(theme::color(mocha::OVERLAY0));
    Paragraph::new(Line::styled(HINT, ov)).render(hint, buf);
}
