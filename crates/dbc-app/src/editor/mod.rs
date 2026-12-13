//! SQL editor buffer, state, and tab management.

/// Open editor tabs and tab navigation state.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct EditorTabs;

/// Editing intents routed to the active editor buffer.
#[derive(Clone, Debug)]
pub enum EditorMsg {}

/// Tab management intents routed to [`EditorTabs`].
#[derive(Clone, Debug)]
pub enum EditorTabsMsg {}
