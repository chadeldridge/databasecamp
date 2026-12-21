//! Configuration options for the Vim editing engine.

use serde::{Deserialize, Serialize};

/// Policy governing synchronization between Vim registers and the system clipboard.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardPolicy {
    /// Sync every yank and delete to the system clipboard, and read it on unnamed put.
    Always,
    /// Only touch the system clipboard when the `"+` register is named explicitly.
    Never,
    /// Sync yanks (not deletes) to the system clipboard; unnamed put reads the unnamed register.
    #[default]
    OnYank,
}

/// User-configurable Vim behaviour options.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct VimOptions {
    /// System clipboard synchronization policy.
    pub use_system_clipboard: ClipboardPolicy,
    /// Show relative line numbers in the editor gutter.
    pub relative_line_numbers: bool,
    /// Ignore search case unless the pattern contains an uppercase letter.
    pub smartcase_search: bool,
}

impl Default for VimOptions {
    fn default() -> Self {
        Self {
            use_system_clipboard: ClipboardPolicy::OnYank,
            relative_line_numbers: true,
            smartcase_search: true,
        }
    }
}
