//! Query history overlay state, fuzzy matching, and key handling.

use std::ops::{Deref, DerefMut};

use datapack::history::HistoryEntry;

use crate::editor::TabOrigin;
use crate::input::Key;
use crate::palette::fuzzy::{FuzzyKey, FuzzyList};
use crate::state::{Overlay, State};

/// Headless state for the query history browser overlay.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct HistoryOverlayState {
    pub entries: Vec<HistoryEntry>,
    pub list: FuzzyList,
}

impl Deref for HistoryOverlayState {
    type Target = FuzzyList;

    fn deref(&self) -> &Self::Target {
        &self.list
    }
}

impl DerefMut for HistoryOverlayState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.list
    }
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

    /// Recomputes `matches` against `query` and resets `selected` to `0`.
    pub fn refresh(&mut self) {
        let hay: Vec<String> = self
            .entries
            .iter()
            .map(|e| match &e.script {
                Some(s) => format!("{} {s} {}", e.connection, e.sql),
                None => format!("{} {}", e.connection, e.sql),
            })
            .collect();
        self.list.refresh(&hay);
    }

    /// Returns the currently highlighted history entry, if any.
    #[must_use]
    pub fn selected_entry(&self) -> Option<&HistoryEntry> {
        self.entries.get(self.list.selected_index()?)
    }
}

pub(crate) fn handle_key(state: &mut State, key: Key) {
    let Overlay::History(ref mut h) = state.overlay else {
        return;
    };
    match h.list.handle_key(key, true) {
        FuzzyKey::Close => state.overlay = Overlay::None,
        FuzzyKey::QueryChanged => h.refresh(),
        FuzzyKey::Submit => {
            if let Some(sql) = h.selected_entry().map(|e| e.sql.clone()) {
                let _ = state.open_tab("History".into(), sql, TabOrigin::Scratch);
                state.overlay = Overlay::None;
            }
        }
        FuzzyKey::Moved | FuzzyKey::Ignored => {}
    }
}
