//! Front-end-neutral color palette and semantic theme roles.
//!
//! All graphical front ends (TUI and future GUI) default to the Catppuccin
//! Mocha palette defined in [`mocha`] and mapped to semantic UI roles in
//! [`Theme`] and [`roles`].

use std::fmt;

use datagear::AccessMode;

use crate::state::Level;

/// An 8-bit-per-channel sRGB color `(r, g, b)`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Constructs an [`Rgb`] color from a 24-bit `0xRRGGBB` integer.
    #[must_use]
    pub const fn from_hex(hex: u32) -> Self {
        let [_, r, g, b] = hex.to_be_bytes();
        Self(r, g, b)
    }

    /// Packs this color into a 24-bit `0xRRGGBB` integer.
    #[must_use]
    pub const fn to_hex(self) -> u32 {
        u32::from_be_bytes([0, self.0, self.1, self.2])
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

/// Catppuccin Mocha color palette constants.
pub mod mocha {
    use super::Rgb;

    /// Crust (`#11111b`).
    pub const CRUST: Rgb = Rgb(17, 17, 27);
    /// Mantle (`#181825`).
    pub const MANTLE: Rgb = Rgb(24, 24, 37);
    /// Base (`#1e1e2e`).
    pub const BASE: Rgb = Rgb(30, 30, 46);
    /// Surface 0 (`#313244`).
    pub const SURFACE0: Rgb = Rgb(49, 50, 68);
    /// Surface 1 (`#45475a`).
    pub const SURFACE1: Rgb = Rgb(69, 71, 90);
    /// Surface 2 (`#585b70`).
    pub const SURFACE2: Rgb = Rgb(88, 91, 112);
    /// Text (`#cdd6f4`).
    pub const TEXT: Rgb = Rgb(205, 214, 244);
    /// Subtext 1 (`#bac2de`).
    pub const SUBTEXT1: Rgb = Rgb(186, 194, 222);
    /// Subtext 0 (`#a6adc8`).
    pub const SUBTEXT0: Rgb = Rgb(166, 173, 200);
    /// Overlay 0 (`#6c7086`).
    pub const OVERLAY0: Rgb = Rgb(108, 112, 134);
    /// Blue (`#89b4fa`).
    pub const BLUE: Rgb = Rgb(137, 180, 250);
    /// Lavender (`#b4befe`).
    pub const LAVENDER: Rgb = Rgb(180, 190, 254);
    /// Sapphire (`#74c7ec`).
    pub const SAPPHIRE: Rgb = Rgb(116, 199, 236);
    /// Teal (`#94e2d5`).
    pub const TEAL: Rgb = Rgb(148, 226, 213);
    /// Green (`#a6e3a1`).
    pub const GREEN: Rgb = Rgb(166, 227, 161);
    /// Yellow (`#f9e2af`).
    pub const YELLOW: Rgb = Rgb(249, 226, 175);
    /// Peach (`#fab387`).
    pub const PEACH: Rgb = Rgb(250, 179, 135);
    /// Mauve (`#cba6f7`).
    pub const MAUVE: Rgb = Rgb(203, 166, 247);
    /// Red (`#f38ba8`).
    pub const RED: Rgb = Rgb(243, 139, 168);
}

/// Semantic UI color roles shared across TUI and GUI front ends.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Theme {
    /// Primary workspace background (`Base`).
    pub canvas: Rgb,
    /// Pane header background (`Mantle`).
    pub header: Rgb,
    /// Modal overlay background (`Mantle`).
    pub overlay: Rgb,
    /// Bottom status-bar background (`Crust`).
    pub status_bar: Rgb,
    /// Primary foreground text (`Text`).
    pub text: Rgb,
    /// Secondary foreground text (`Subtext1`).
    pub subtext: Rgb,
    /// Muted/tertiary foreground text (`Subtext0`).
    pub muted_text: Rgb,
    /// Editor gutter line numbers (`Overlay0`).
    pub line_number: Rgb,
    /// SQL `NULL` cell foreground (`Overlay0`).
    pub null_text: Rgb,
    /// Highlighted list/tree/grid active row background (`Surface0`).
    pub active_row: Rgb,
    /// Highlighted editor text-selection background (`Surface1`).
    pub selection: Rgb,
    /// Unfocused pane border (`Surface0`).
    pub border_unfocused: Rgb,
    /// Focused pane border (`Blue`).
    pub border_focused: Rgb,
    /// Informational accent (`Sapphire`).
    pub info: Rgb,
    /// Warning accent (`Yellow`).
    pub warn: Rgb,
    /// Error accent (`Red`).
    pub error: Rgb,
    /// `(fg, bg)` badge colors for `Safe` / `VIEW` (`Crust` on `Green`).
    pub badge_safe: (Rgb, Rgb),
    /// `(fg, bg)` badge colors for `Caution` / `EDIT` (`Crust` on `Yellow`).
    pub badge_caution: (Rgb, Rgb),
    /// `(fg, bg)` badge colors for `Danger` / `MANAGE` (`Crust` on `Mauve`).
    pub badge_danger: (Rgb, Rgb),
    /// `(fg, bg)` badge colors for `Critical` / `ADMIN` (`Crust` on `Red`).
    pub badge_critical: (Rgb, Rgb),
}

impl Theme {
    /// Default Catppuccin Mocha semantic theme.
    pub const MOCHA: Self = Self {
        canvas: mocha::BASE,
        header: mocha::MANTLE,
        overlay: mocha::MANTLE,
        status_bar: mocha::CRUST,
        text: mocha::TEXT,
        subtext: mocha::SUBTEXT1,
        muted_text: mocha::SUBTEXT0,
        line_number: mocha::OVERLAY0,
        null_text: mocha::OVERLAY0,
        active_row: mocha::SURFACE0,
        selection: mocha::SURFACE1,
        border_unfocused: mocha::SURFACE0,
        border_focused: mocha::BLUE,
        info: mocha::SAPPHIRE,
        warn: mocha::YELLOW,
        error: mocha::RED,
        badge_safe: (mocha::CRUST, mocha::GREEN),
        badge_caution: (mocha::CRUST, mocha::YELLOW),
        badge_danger: (mocha::CRUST, mocha::MAUVE),
        badge_critical: (mocha::CRUST, mocha::RED),
    };

    /// Returns the accent color for a status-line [`Level`].
    #[must_use]
    pub const fn level_color(&self, level: Level) -> Rgb {
        match level {
            Level::Info => self.info,
            Level::Warn => self.warn,
            Level::Error => self.error,
        }
    }

    /// Returns the `(fg, bg)` badge colors for an [`AccessMode`].
    #[must_use]
    pub const fn mode_badge_colors(&self, mode: AccessMode) -> (Rgb, Rgb) {
        match mode {
            AccessMode::View => self.badge_safe,
            AccessMode::Edit => self.badge_caution,
            AccessMode::Manage => self.badge_danger,
            AccessMode::Admin => self.badge_critical,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::MOCHA
    }
}

/// Default Catppuccin Mocha semantic role constants.
pub mod roles {
    use super::{Rgb, Theme};

    /// Primary workspace background (`Base`).
    pub const CANVAS: Rgb = Theme::MOCHA.canvas;
    /// Pane header background (`Mantle`).
    pub const HEADER: Rgb = Theme::MOCHA.header;
    /// Modal overlay background (`Mantle`).
    pub const OVERLAY: Rgb = Theme::MOCHA.overlay;
    /// Bottom status-bar background (`Crust`).
    pub const STATUS_BAR: Rgb = Theme::MOCHA.status_bar;
    /// Primary foreground text (`Text`).
    pub const TEXT: Rgb = Theme::MOCHA.text;
    /// Secondary foreground text (`Subtext1`).
    pub const SUBTEXT: Rgb = Theme::MOCHA.subtext;
    /// Muted/tertiary foreground text (`Subtext0`).
    pub const MUTED_TEXT: Rgb = Theme::MOCHA.muted_text;
    /// Editor gutter line numbers (`Overlay0`).
    pub const LINE_NUMBER: Rgb = Theme::MOCHA.line_number;
    /// SQL `NULL` cell foreground (`Overlay0`).
    pub const NULL_TEXT: Rgb = Theme::MOCHA.null_text;
    /// Highlighted list/tree/grid active row background (`Surface0`).
    pub const ACTIVE_ROW: Rgb = Theme::MOCHA.active_row;
    /// Highlighted editor text-selection background (`Surface1`).
    pub const SELECTION: Rgb = Theme::MOCHA.selection;
    /// Unfocused pane border (`Surface0`).
    pub const BORDER_UNFOCUSED: Rgb = Theme::MOCHA.border_unfocused;
    /// Focused pane border (`Blue`).
    pub const BORDER_FOCUSED: Rgb = Theme::MOCHA.border_focused;
    /// Informational accent (`Sapphire`).
    pub const INFO: Rgb = Theme::MOCHA.info;
    /// Warning accent (`Yellow`).
    pub const WARN: Rgb = Theme::MOCHA.warn;
    /// Error accent (`Red`).
    pub const ERROR: Rgb = Theme::MOCHA.error;
    /// `(fg, bg)` badge colors for `Safe` / `VIEW` (`Crust` on `Green`).
    pub const BADGE_SAFE: (Rgb, Rgb) = Theme::MOCHA.badge_safe;
    /// `(fg, bg)` badge colors for `Caution` / `EDIT` (`Crust` on `Yellow`).
    pub const BADGE_CAUTION: (Rgb, Rgb) = Theme::MOCHA.badge_caution;
    /// `(fg, bg)` badge colors for `Danger` / `MANAGE` (`Crust` on `Mauve`).
    pub const BADGE_DANGER: (Rgb, Rgb) = Theme::MOCHA.badge_danger;
    /// `(fg, bg)` badge colors for `Critical` / `ADMIN` (`Crust` on `Red`).
    pub const BADGE_CRITICAL: (Rgb, Rgb) = Theme::MOCHA.badge_critical;
}

#[cfg(test)]
mod tests {
    use datagear::AccessMode;

    use super::{Rgb, Theme, mocha, roles};
    use crate::state::Level;

    fn assert_color(name: &str, actual: Rgb, rgb: Rgb, hex: u32, display: &str) {
        assert_eq!(actual, rgb, "{name} RGB mismatch");
        assert_eq!(actual, Rgb::from_hex(hex), "{name} from_hex mismatch");
        assert_eq!(actual.to_hex(), hex, "{name} to_hex mismatch");
        assert_eq!(actual.to_string(), display, "{name} Display mismatch");
    }

    #[test]
    fn mocha_surfaces_and_text_match_catppuccin_hex_values() {
        assert_color(
            "CRUST",
            mocha::CRUST,
            Rgb(17, 17, 27),
            0x11_11_1b,
            "#11111b",
        );
        assert_color(
            "MANTLE",
            mocha::MANTLE,
            Rgb(24, 24, 37),
            0x18_18_25,
            "#181825",
        );
        assert_color("BASE", mocha::BASE, Rgb(30, 30, 46), 0x1e_1e_2e, "#1e1e2e");
        assert_color(
            "SURFACE0",
            mocha::SURFACE0,
            Rgb(49, 50, 68),
            0x31_32_44,
            "#313244",
        );
        assert_color(
            "SURFACE1",
            mocha::SURFACE1,
            Rgb(69, 71, 90),
            0x45_47_5a,
            "#45475a",
        );
        assert_color(
            "SURFACE2",
            mocha::SURFACE2,
            Rgb(88, 91, 112),
            0x58_5b_70,
            "#585b70",
        );
        assert_color(
            "TEXT",
            mocha::TEXT,
            Rgb(205, 214, 244),
            0xcd_d6_f4,
            "#cdd6f4",
        );
        assert_color(
            "SUBTEXT1",
            mocha::SUBTEXT1,
            Rgb(186, 194, 222),
            0xba_c2_de,
            "#bac2de",
        );
        assert_color(
            "SUBTEXT0",
            mocha::SUBTEXT0,
            Rgb(166, 173, 200),
            0xa6_ad_c8,
            "#a6adc8",
        );
        assert_color(
            "OVERLAY0",
            mocha::OVERLAY0,
            Rgb(108, 112, 134),
            0x6c_70_86,
            "#6c7086",
        );
    }

    #[test]
    fn mocha_accents_match_catppuccin_hex_values() {
        assert_color(
            "BLUE",
            mocha::BLUE,
            Rgb(137, 180, 250),
            0x89_b4_fa,
            "#89b4fa",
        );
        assert_color(
            "LAVENDER",
            mocha::LAVENDER,
            Rgb(180, 190, 254),
            0xb4_be_fe,
            "#b4befe",
        );
        assert_color(
            "SAPPHIRE",
            mocha::SAPPHIRE,
            Rgb(116, 199, 236),
            0x74_c7_ec,
            "#74c7ec",
        );
        assert_color(
            "TEAL",
            mocha::TEAL,
            Rgb(148, 226, 213),
            0x94_e2_d5,
            "#94e2d5",
        );
        assert_color(
            "GREEN",
            mocha::GREEN,
            Rgb(166, 227, 161),
            0xa6_e3_a1,
            "#a6e3a1",
        );
        assert_color(
            "YELLOW",
            mocha::YELLOW,
            Rgb(249, 226, 175),
            0xf9_e2_af,
            "#f9e2af",
        );
        assert_color(
            "PEACH",
            mocha::PEACH,
            Rgb(250, 179, 135),
            0xfa_b3_87,
            "#fab387",
        );
        assert_color(
            "MAUVE",
            mocha::MAUVE,
            Rgb(203, 166, 247),
            0xcb_a6_f7,
            "#cba6f7",
        );
        assert_color("RED", mocha::RED, Rgb(243, 139, 168), 0xf3_8b_a8, "#f38ba8");
    }

    #[test]
    fn semantic_roles_map_to_expected_mocha_colors() {
        let theme = Theme::default();
        assert_eq!(theme, Theme::MOCHA);

        assert_eq!(theme.canvas, mocha::BASE);
        assert_eq!(roles::CANVAS, mocha::BASE);
        assert_eq!(theme.header, mocha::MANTLE);
        assert_eq!(theme.overlay, mocha::MANTLE);
        assert_eq!(roles::OVERLAY, mocha::MANTLE);
        assert_eq!(theme.status_bar, mocha::CRUST);
        assert_eq!(roles::STATUS_BAR, mocha::CRUST);

        assert_eq!(theme.text, mocha::TEXT);
        assert_eq!(theme.subtext, mocha::SUBTEXT1);
        assert_eq!(theme.muted_text, mocha::SUBTEXT0);
        assert_eq!(theme.line_number, mocha::OVERLAY0);
        assert_eq!(theme.null_text, mocha::OVERLAY0);

        assert_eq!(theme.active_row, mocha::SURFACE0);
        assert_eq!(roles::ACTIVE_ROW, mocha::SURFACE0);
        assert_eq!(theme.selection, mocha::SURFACE1);
        assert_eq!(roles::SELECTION, mocha::SURFACE1);

        assert_eq!(theme.border_unfocused, mocha::SURFACE0);
        assert_eq!(theme.border_focused, mocha::BLUE);

        assert_eq!(theme.level_color(Level::Info), mocha::SAPPHIRE);
        assert_eq!(theme.level_color(Level::Warn), mocha::YELLOW);
        assert_eq!(theme.level_color(Level::Error), mocha::RED);
    }

    #[test]
    fn mode_badges_use_crust_foreground_on_tone_backgrounds() {
        let theme = Theme::MOCHA;
        assert_eq!(theme.badge_safe, (mocha::CRUST, mocha::GREEN));
        assert_eq!(theme.badge_caution, (mocha::CRUST, mocha::YELLOW));
        assert_eq!(theme.badge_danger, (mocha::CRUST, mocha::MAUVE));
        assert_eq!(theme.badge_critical, (mocha::CRUST, mocha::RED));

        assert_eq!(roles::BADGE_SAFE, (Rgb(17, 17, 27), Rgb(166, 227, 161)));
        assert_eq!(roles::BADGE_CAUTION, (Rgb(17, 17, 27), Rgb(249, 226, 175)));
        assert_eq!(roles::BADGE_DANGER, (Rgb(17, 17, 27), Rgb(203, 166, 247)));
        assert_eq!(roles::BADGE_CRITICAL, (Rgb(17, 17, 27), Rgb(243, 139, 168)));

        assert_eq!(theme.mode_badge_colors(AccessMode::View), roles::BADGE_SAFE);
        assert_eq!(
            theme.mode_badge_colors(AccessMode::Edit),
            roles::BADGE_CAUTION
        );
        assert_eq!(
            theme.mode_badge_colors(AccessMode::Manage),
            roles::BADGE_DANGER
        );
        assert_eq!(
            theme.mode_badge_colors(AccessMode::Admin),
            roles::BADGE_CRITICAL
        );
    }
}
