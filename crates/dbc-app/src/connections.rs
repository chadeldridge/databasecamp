//! Connection profile list state and navigation.

use std::path::PathBuf;

use datapack::config::{ConnectionProfile, default_profiles_path};

use crate::message::ListMsg;

const HALF_PAGE: i64 = 10;

/// Connection list pane state.
#[derive(Clone, PartialEq, Debug)]
pub struct ConnectionsState {
    /// Configured connection profiles in display order.
    pub profiles: Vec<ConnectionProfile>,
    /// Index of the currently selected profile.
    pub selected: usize,
    /// Path to the connection profiles file used for empty-state hints.
    pub profiles_path: Option<PathBuf>,
}

impl Default for ConnectionsState {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl ConnectionsState {
    /// Creates a connection list initialized with `profiles` and the default profiles path.
    #[must_use]
    pub fn new(profiles: Vec<ConnectionProfile>) -> Self {
        Self {
            profiles,
            selected: 0,
            profiles_path: default_profiles_path(),
        }
    }

    /// Returns guidance explaining where to create the profiles file when no profiles are configured.
    #[must_use]
    pub fn empty_hint(&self) -> String {
        let path = self.profiles_path.as_deref().map_or_else(
            || "connections.toml".to_owned(),
            |p| p.display().to_string(),
        );
        format!(
            "No connection profiles configured.\n\
             Create {path} with an entry such as:\n\n\
             [[profiles]]\n\
             name = \"local\"\n\
             driver = \"postgres\"\n\
             host = \"localhost\"\n\
             port = 5432\n\
             database = \"postgres\"\n\
             user = \"postgres\"\n\
             credential = {{ kind = \"none\" }}"
        )
    }

    /// Applies a list intent, returning the selected profile name on [`ListMsg::Activate`].
    pub fn apply(&mut self, msg: ListMsg) -> Option<String> {
        let len = self.profiles.len();
        match msg {
            ListMsg::Move(delta) => {
                self.selected = move_selection(self.selected, len, delta);
                None
            }
            ListMsg::First => {
                self.selected = 0;
                None
            }
            ListMsg::Last => {
                self.selected = len.saturating_sub(1);
                None
            }
            ListMsg::HalfPageDown => {
                self.selected = move_selection(self.selected, len, HALF_PAGE);
                None
            }
            ListMsg::HalfPageUp => {
                self.selected = move_selection(self.selected, len, -HALF_PAGE);
                None
            }
            ListMsg::Activate => self.profiles.get(self.selected).map(|p| p.name.clone()),
        }
    }
}

pub(crate) fn move_selection(selected: usize, len: usize, delta: i64) -> usize {
    if len == 0 {
        return 0;
    }
    if delta >= 0 {
        let step = usize::try_from(delta).unwrap_or(usize::MAX);
        selected.saturating_add(step).min(len - 1)
    } else {
        let step = usize::try_from(delta.unsigned_abs()).unwrap_or(usize::MAX);
        selected.saturating_sub(step)
    }
}
