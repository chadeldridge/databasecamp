//! Access-mode indicator badges, confirmation copy, and status-line projection.

use std::time::Duration;

use datagear::AccessMode;

use crate::state::{ApprovalBadge, ConfirmState, StatusMessage};

/// Mandatory disclaimer displayed wherever access modes are explained.
pub const MODE_DISCLAIMER: &str =
    "Access modes are an application safeguard, not a database permission.";

/// Semantic severity tone for an access-mode indicator badge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    /// Read-only mode (`VIEW`).
    Safe,
    /// Data-writing mode (`EDIT`).
    Caution,
    /// Schema-changing mode (`MANAGE`).
    Danger,
    /// Unrestricted mode (`ADMIN`).
    Critical,
}

/// Front-end-neutral display descriptor for an [`AccessMode`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ModeBadge {
    /// Uppercase mode name matching [`AccessMode`]'s `Display` output.
    pub label: &'static str,
    /// Visual severity tone mapped to theme colours by front ends.
    pub tone: Tone,
}

/// Maps an [`AccessMode`] to its [`ModeBadge`].
#[must_use]
pub const fn mode_badge(mode: AccessMode) -> ModeBadge {
    match mode {
        AccessMode::View => ModeBadge {
            label: "VIEW",
            tone: Tone::Safe,
        },
        AccessMode::Edit => ModeBadge {
            label: "EDIT",
            tone: Tone::Caution,
        },
        AccessMode::Manage => ModeBadge {
            label: "MANAGE",
            tone: Tone::Danger,
        },
        AccessMode::Admin => ModeBadge {
            label: "ADMIN",
            tone: Tone::Critical,
        },
    }
}

/// Snapshot of status-line elements rendered by front ends at a point in time.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StatusView {
    /// Active connection access-mode badge, if connected.
    pub mode: Option<ModeBadge>,
    /// Reserved Vim mode slot (`None` while non-modal editing is active).
    pub vim: Option<&'static str>,
    /// Approval indicator badge for the currently shown run results, if any.
    pub approval: Option<ApprovalBadge>,
    /// Active or connecting profile name, if any.
    pub connection: Option<String>,
    /// Active connection environment label, if configured.
    pub environment: Option<String>,
    /// Elapsed runtime of an in-flight query, if running.
    pub running: Option<Duration>,
    /// Current status-line notification message, if any.
    pub message: Option<StatusMessage>,
}

/// Formats the confirmation overlay text for an access-mode escalation prompt.
#[must_use]
pub fn confirm_prompt(confirm: &ConfirmState, from: AccessMode) -> String {
    let heading = match confirm.environment.as_deref() {
        Some(env) if !env.is_empty() => format!(
            "Switch {} [{env}] from {from} to {}?",
            confirm.connection, confirm.to
        ),
        _ => format!(
            "Switch {} from {from} to {}?",
            confirm.connection, confirm.to
        ),
    };
    format!("{heading}\n\n{MODE_DISCLAIMER}\n\ny = yes   n = no")
}

pub(crate) fn format_idle_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs >= 60 && secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else if secs >= 60 {
        format!("{} min {} s", secs / 60, secs % 60)
    } else {
        format!("{secs} s")
    }
}
