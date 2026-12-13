//! Responsive terminal layout calculation (R1).

use dbc_app::Focus;
use ratatui::layout::{Constraint as C, Layout, Rect};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Areas {
    pub connections: Option<Rect>,
    pub schema: Option<Rect>,
    pub editor: Rect,
    pub grid: Rect,
    pub status: Rect,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LayoutKind {
    Full(Areas),
    Narrow(Areas),
    TooSmall { status: Rect },
}

#[must_use]
pub fn layout(area: Rect, focus: Focus) -> LayoutKind {
    let sh = area.height.min(1);
    let [main, status] = Layout::vertical([C::Min(0), C::Length(sh)]).areas(area);
    if area.width < 20 || area.height < 5 {
        return LayoutKind::TooSmall { status };
    }
    if area.width < 60 || area.height < 12 {
        let is_g = focus == Focus::Grid;
        let (editor, grid) = if is_g {
            (Rect::ZERO, main)
        } else {
            (main, Rect::ZERO)
        };
        return LayoutKind::Narrow(Areas {
            connections: None,
            schema: None,
            editor,
            grid,
            status,
        });
    }
    let pct = u16::try_from((u32::from(main.width) * 30) / 100)
        .unwrap_or(24)
        .max(24);
    let [lc, rc] = Layout::horizontal([C::Length(pct.min(main.width - 1)), C::Min(0)]).areas(main);
    let [c, s] = Layout::vertical([C::Percentage(40), C::Min(0)]).areas(lc);
    let [editor, grid] = Layout::vertical([C::Percentage(55), C::Min(0)]).areas(rc);
    LayoutKind::Full(Areas {
        connections: Some(c),
        schema: Some(s),
        editor,
        grid,
        status,
    })
}

#[must_use]
pub fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let (w, h) = (width.min(area.width), height.min(area.height));
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    Rect::new(x, y, w, h)
}
