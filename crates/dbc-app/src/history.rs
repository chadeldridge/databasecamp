//! Query history overlay state, fuzzy matching, and key handling.

use datapack::history::HistoryEntry;

use crate::editor::TabOrigin;
use crate::input::{Key, KeyCode};
use crate::palette::fuzzy;
use crate::state::{Overlay, State};

/// Headless state for the query history browser overlay.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct HistoryOverlayState {
    pub entries: Vec<HistoryEntry>,
    pub query: String,
    pub selected: usize,
    pub matches: Vec<usize>,
}

impl HistoryOverlayState {
    /// Creates an overlay populated with `entries` (newest first).
    #[must_use]
    pub fn new(entries: Vec<HistoryEntry>) -> Self {
        let mut s = Self {
            entries,
            ..Self::default()
        };
        s.refresh();
        s
    }

    /// Recomputes [`Self::matches`] against [`Self::query`] and resets [`Self::selected`] to `0`.
    pub fn refresh(&mut self) {
        let hay: Vec<String> = self
            .entries
            .iter()
            .map(|e| match &e.script {
                Some(s) => format!("{} {s} {}", e.connection, e.sql),
                None => format!("{} {}", e.connection, e.sql),
            })
            .collect();
        let refs: Vec<&str> = hay.iter().map(String::as_str).collect();
        self.matches = fuzzy::rank(&self.query, &refs)
            .into_iter()
            .map(|(i, _)| i)
            .collect();
        self.selected = 0;
    }

    /// Moves selection up by one row, clamping at `0`.
    pub const fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Moves selection down by one row, clamping at the last match.
    pub fn move_down(&mut self) {
        if !self.matches.is_empty() {
            self.selected = (self.selected + 1).min(self.matches.len() - 1);
        }
    }

    /// Returns the currently highlighted history entry, if any.
    #[must_use]
    pub fn selected_entry(&self) -> Option<&HistoryEntry> {
        self.entries.get(*self.matches.get(self.selected)?)
    }
}

pub(crate) fn handle_key(state: &mut State, key: Key) {
    let printable = !key.mods.ctrl && !key.mods.alt && !key.mods.super_;
    if key.code == KeyCode::Esc {
        state.overlay = Overlay::None;
    } else if key.code == KeyCode::Up || key == Key::ctrl('p') {
        if let Overlay::History(ref mut h) = state.overlay {
            h.move_up();
        }
    } else if key.code == KeyCode::Down || key == Key::ctrl('n') {
        if let Overlay::History(ref mut h) = state.overlay {
            h.move_down();
        }
    } else if key.code == KeyCode::Enter {
        let sql = match &state.overlay {
            Overlay::History(h) => h.selected_entry().map(|e| e.sql.clone()),
            _ => None,
        };
        if let Some(sql) = sql {
            let _ = state.open_tab("History".into(), sql, TabOrigin::Scratch);
            state.overlay = Overlay::None;
        }
    } else if key.code == KeyCode::Backspace {
        if let Overlay::History(ref mut h) = state.overlay
            && h.query.pop().is_some()
        {
            h.refresh();
        }
    } else if let KeyCode::Char(ch) = key.code
        && printable
        && !ch.is_control()
        && let Overlay::History(ref mut h) = state.overlay
        && !(ch == '/' && h.query.is_empty())
    {
        h.query.push(ch);
        h.refresh();
    }
}
