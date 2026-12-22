//! Trust-review overlay state and handlers for shared script libraries.

use std::path::PathBuf;

use datapack::script::TrustState;

use crate::effect::Effect;
use crate::input::{Key, KeyCode};
use crate::scripts::diff::{DiffLine, line_diff};
use crate::state::{Overlay, State};

const SCROLL_PAGE_LINES: usize = 10;

/// State for the library trust-review diff overlay.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TrustReviewState {
    /// Display label of the library being reviewed.
    pub lib_label: String,
    /// Directory of the library on disk.
    pub lib_dir: PathBuf,
    /// Exact `approvals.toml` text displayed to the user and pinned on confirm.
    pub approvals_src: String,
    /// Computed line diff from the previously trusted snapshot (or empty).
    pub diff: Vec<DiffLine>,
    /// Vertical scroll offset into `diff`.
    pub scroll: usize,
}

/// Opens the trust-review overlay for the loaded library named `label`, or sets
/// a status notice when it needs no trust or has no `approvals.toml`.
pub(crate) fn open_trust_review(state: &mut State, label: &str) {
    let Some(lib) = state
        .scripts
        .libraries
        .iter()
        .find(|l| l.lib.label == label)
    else {
        state.status.set_error(format!("unknown library `{label}`"));
        return;
    };

    match &lib.trust {
        TrustState::Personal => {
            state.status.set_info(format!(
                "library `{label}` is personal and does not need trust"
            ));
        }
        TrustState::Trusted => {
            state
                .status
                .set_info(format!("library `{label}` is already trusted"));
        }
        TrustState::Untrusted | TrustState::Changed { .. } => {
            let Some(src) = &lib.approvals_src else {
                state.status.set_info("this library has no approvals.toml");
                return;
            };
            let previous = match &lib.trust {
                TrustState::Changed { previous } => previous.as_str(),
                TrustState::Personal | TrustState::Trusted | TrustState::Untrusted => "",
            };
            let diff = line_diff(previous, src);
            state.overlay = Overlay::Trust(TrustReviewState {
                lib_label: lib.lib.label.clone(),
                lib_dir: lib.lib.dir.clone(),
                approvals_src: src.clone(),
                diff,
                scroll: 0,
            });
        }
    }
}

/// Handles keyboard input while [`Overlay::Trust`] is active.
pub(crate) fn handle_trust_key(state: &mut State, key: Key) -> Vec<Effect> {
    let Overlay::Trust(mut review) = std::mem::take(&mut state.overlay) else {
        return Vec::new();
    };
    let max_scroll = review.diff.len().saturating_sub(1);
    match key.code {
        KeyCode::Enter | KeyCode::Char('y') => {
            return vec![Effect::Trust {
                lib_dir: review.lib_dir,
                approvals_src: review.approvals_src,
            }];
        }
        KeyCode::Esc | KeyCode::Char('n' | 'q') => return Vec::new(),
        KeyCode::Up | KeyCode::Char('k') => review.scroll = review.scroll.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => {
            review.scroll = (review.scroll + 1).min(max_scroll);
        }
        KeyCode::PageUp => review.scroll = review.scroll.saturating_sub(SCROLL_PAGE_LINES),
        KeyCode::PageDown => review.scroll = (review.scroll + SCROLL_PAGE_LINES).min(max_scroll),
        KeyCode::Home | KeyCode::Char('g') => review.scroll = 0,
        KeyCode::End | KeyCode::Char('G') => review.scroll = max_scroll,
        _ => {}
    }
    state.overlay = Overlay::Trust(review);
    Vec::new()
}

/// Resolves `target` as a loaded library label or raw path and emits [`Effect::Untrust`].
pub(crate) fn request_untrust(state: &State, target: &str) -> Vec<Effect> {
    let lib_dir = state
        .scripts
        .libraries
        .iter()
        .find(|l| l.lib.label == target)
        .map_or_else(|| PathBuf::from(target), |l| l.lib.dir.clone());
    vec![Effect::Untrust { lib_dir }]
}
