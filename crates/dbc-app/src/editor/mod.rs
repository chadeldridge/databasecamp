//! SQL editor buffer, state, and tab management.

mod buffer;
mod cursor;
mod edit;
mod history;
mod selection;
mod tabs;

pub use buffer::Buffer;
pub use cursor::Cursor;
pub use edit::{Edit, EditorMsg, EditorState, Motion};
pub use history::{GroupHint, UndoRecord};
pub use selection::{Selection, SelectionKind};
pub use tabs::{EditorTabs, EditorTabsMsg, STALE_APPROVAL_SUFFIX, Tab, TabId, TabOrigin};
