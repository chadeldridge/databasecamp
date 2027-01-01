//! Browser-style SQL editor tab collection with closed-tab reopen stack.

use std::borrow::Cow;
use std::path::PathBuf;
use std::time::Instant;

use datapack::script::Fingerprint;

use crate::editor::edit::EditorState;
use crate::state::ScriptCheck;

const MAX_CLOSED_TABS: usize = 20;

/// Suffix appended to script tab titles when edits invalidate their opening approvals.
pub const STALE_APPROVAL_SUFFIX: &str = " — approval no longer applies";

/// Unique identifier for an open or recently closed editor tab.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TabId(pub u32);

/// Origin of an editor tab's contents.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub enum TabOrigin {
    /// Unsaved scratch buffer.
    #[default]
    Scratch,
    /// Buffer opened from or associated with a filesystem path.
    File(PathBuf),
    /// Buffer opened from a saved library script.
    Script {
        /// Script id (`<label>/<relative path without .sql>`).
        id: String,
        /// Full path to the `.sql` file on disk.
        path: PathBuf,
        /// Fingerprints of effective approvals matching the file when opened.
        approved_fps: Vec<Fingerprint>,
    },
}

/// A single SQL editor tab.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tab {
    /// Unique tab identifier.
    pub id: TabId,
    /// Display title shown in the tab bar.
    pub title: String,
    /// Source origin of the tab.
    pub origin: TabOrigin,
    /// Buffer, clipboard, and scroll state for this tab.
    pub editor: EditorState,
    /// Monotonic timestamp of the latest un-checked edit on a `Script` tab.
    pub dirty_since: Option<Instant>,
    /// Result of the latest background approval-fingerprint check.
    pub check: ScriptCheck,
}

impl Tab {
    /// Returns the tab title with `" — approval no longer applies"` when [`Self::check`] is stale.
    #[must_use]
    pub fn display_title(&self) -> Cow<'_, str> {
        if self.check == ScriptCheck::NoLongerApplies {
            Cow::Owned(format!("{}{STALE_APPROVAL_SUFFIX}", self.title))
        } else {
            Cow::Borrowed(&self.title)
        }
    }
}

/// Tab management intents routed to [`EditorTabs`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditorTabsMsg {
    New,
    Close,
    ReopenClosed,
    Next,
    Prev,
    Select(usize),
    SelectLast,
}

/// Collection of open editor tabs (never empty) plus a bounded closed-tab stack.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EditorTabs {
    /// Currently open tabs (always contains at least one tab).
    pub tabs: Vec<Tab>,
    /// Index of the active tab in `tabs`.
    pub active: usize,
    /// Recently closed tabs available for reopen, capped at 20.
    pub closed: Vec<Tab>,
    next_id: u32,
}

impl Default for EditorTabs {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorTabs {
    /// Creates a tab bar initialized with a single empty Scratch tab.
    #[must_use]
    pub fn new() -> Self {
        Self {
            tabs: vec![Tab {
                id: TabId(1),
                title: "Scratch 1".to_string(),
                origin: TabOrigin::Scratch,
                editor: EditorState::new(),
                dirty_since: None,
                check: ScriptCheck::NoApprovals,
            }],
            active: 0,
            closed: Vec::new(),
            next_id: 2,
        }
    }

    /// Opens a new tab with the given title, text, and origin, focusing it and returning its id.
    pub fn open_tab(&mut self, title: String, text: &str, origin: TabOrigin) -> TabId {
        let id = self.alloc_id();
        self.tabs.push(Tab {
            id,
            title,
            origin,
            editor: EditorState::from_text(text),
            dirty_since: None,
            check: ScriptCheck::NoApprovals,
        });
        self.active = self.tabs.len() - 1;
        id
    }

    /// Returns a shared reference to the active tab.
    #[must_use]
    pub fn active_tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    /// Returns a mutable reference to the active tab.
    pub fn active_tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    /// Returns a mutable reference to the open tab with `id`, if present.
    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    /// Returns a shared reference to the active tab's [`EditorState`].
    #[must_use]
    pub fn current(&self) -> &EditorState {
        &self.tabs[self.active].editor
    }

    /// Returns a mutable reference to the active tab's [`EditorState`].
    pub fn current_mut(&mut self) -> &mut EditorState {
        &mut self.tabs[self.active].editor
    }

    /// Returns the display title of the active tab.
    #[must_use]
    pub fn current_title(&self) -> &str {
        &self.tabs[self.active].title
    }

    /// Applies a tab navigation or lifecycle message.
    pub fn apply(&mut self, msg: EditorTabsMsg) {
        match msg {
            EditorTabsMsg::New => {
                let tab = self.new_scratch_tab();
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
            }
            EditorTabsMsg::Close => {
                if self.tabs.len() == 1 {
                    let removed = self.tabs.remove(0);
                    if !removed.editor.buffer.is_empty() || removed.origin != TabOrigin::Scratch {
                        self.push_closed(removed);
                    }
                    let fresh = self.new_scratch_tab();
                    self.tabs.push(fresh);
                    self.active = 0;
                } else {
                    let removed = self.tabs.remove(self.active);
                    self.push_closed(removed);
                    if self.active >= self.tabs.len() {
                        self.active = self.tabs.len() - 1;
                    }
                }
            }
            EditorTabsMsg::ReopenClosed => {
                if let Some(tab) = self.closed.pop() {
                    self.tabs.push(tab);
                    self.active = self.tabs.len() - 1;
                }
            }
            EditorTabsMsg::Next => {
                self.active = (self.active + 1) % self.tabs.len();
            }
            EditorTabsMsg::Prev => {
                self.active = if self.active == 0 {
                    self.tabs.len() - 1
                } else {
                    self.active - 1
                };
            }
            EditorTabsMsg::Select(idx) => {
                self.active = idx.min(self.tabs.len() - 1);
            }
            EditorTabsMsg::SelectLast => {
                self.active = self.tabs.len() - 1;
            }
        }
    }

    fn alloc_id(&mut self) -> TabId {
        let id = TabId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn new_scratch_tab(&mut self) -> Tab {
        let id = self.alloc_id();
        Tab {
            id,
            title: format!("Scratch {}", id.0),
            origin: TabOrigin::Scratch,
            editor: EditorState::new(),
            dirty_since: None,
            check: ScriptCheck::NoApprovals,
        }
    }

    fn push_closed(&mut self, tab: Tab) {
        if self.closed.len() >= MAX_CLOSED_TABS {
            self.closed.remove(0);
        }
        self.closed.push(tab);
    }
}
