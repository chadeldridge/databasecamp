//! Catppuccin Mocha theme mapping from [`dbc_app::theme`] to `ratatui` styles.

use dbc_app::theme::{Rgb, Theme, mocha};
use dbc_app::{ApprovalBadge, Level, Tone};
use ratatui::style::{Color, Modifier, Style};

const T: Theme = Theme::MOCHA;
const BOLD: Modifier = Modifier::BOLD;
#[must_use]
pub const fn color(c: Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}
const fn pair(fg: Rgb, bg: Rgb) -> Style {
    Style::new().fg(color(fg)).bg(color(bg))
}
pub const CANVAS: Style = pair(T.text, T.canvas);
pub const HEADER: Style = pair(T.text, T.header);
pub const OVERLAY: Style = pair(T.text, T.overlay);
pub const STATUS: Style = pair(T.text, T.status_bar);
pub const LINE_NUM: Style = pair(T.line_number, T.canvas);
pub const LINE_NUM_CURRENT: Style = pair(mocha::BLUE, T.canvas);
pub const VIM_BADGE: Style = pair(mocha::CRUST, mocha::LAVENDER).add_modifier(BOLD);
pub const SEARCH_MATCH: Style = pair(mocha::CRUST, mocha::TEAL);
pub const PALETTE_MATCH: Style = Style::new().fg(color(mocha::TEAL)).add_modifier(BOLD);
pub const PALETTE_UNAVAILABLE: Style = Style::new().fg(color(mocha::OVERLAY0));
pub const PALETTE_ERROR: Style = pair(mocha::RED, T.overlay);
pub const ACTIVE_ROW: Style = pair(T.text, T.active_row);
pub const SELECTION: Style = pair(T.text, T.selection);
pub const SUBTEXT: Style = Style::new().fg(color(T.subtext));
pub const MUTED: Style = Style::new().fg(color(T.muted_text));
pub const NULL_FG: Color = color(T.null_text);

#[must_use]
pub const fn border(focused: bool) -> Style {
    let fg = if focused {
        T.border_focused
    } else {
        T.border_unfocused
    };
    let st = Style::new().fg(color(fg));
    if focused { st.add_modifier(BOLD) } else { st }
}

#[must_use]
pub const fn level_style(l: Level) -> Style {
    pair(T.level_color(l), T.status_bar)
}

#[must_use]
pub const fn mode_badge_style(t: Tone) -> Style {
    let (fg, bg) = match t {
        Tone::Safe => T.badge_safe,
        Tone::Caution => T.badge_caution,
        Tone::Danger => T.badge_danger,
        Tone::Critical => T.badge_critical,
    };
    pair(fg, bg).add_modifier(BOLD)
}

#[must_use]
pub const fn approval_badge_style(badge: ApprovalBadge) -> Style {
    let bg = match badge {
        ApprovalBadge::Approved => mocha::SAPPHIRE,
        ApprovalBadge::ApprovedUnverified => mocha::PEACH,
    };
    pair(mocha::CRUST, bg).add_modifier(BOLD)
}
