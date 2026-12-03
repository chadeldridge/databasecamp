//! Pure access-mode state machine; time is passed in by the caller.

use std::time::{Duration, Instant};

use datagear::AccessMode;
use thiserror::Error;

/// How long a session may sit idle in a raised mode before reverting.
pub const DEFAULT_IDLE_REVERT: Duration = Duration::from_mins(15);

/// Why a mode change was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
pub enum ModeError {
    /// The requested mode permits more than the connection's ceiling.
    #[error("{requested} exceeds this connection's {ceiling} ceiling")]
    AboveCeiling {
        /// The mode that was asked for.
        requested: AccessMode,
        /// The connection's ceiling.
        ceiling: AccessMode,
    },
    /// The session is locked and cannot change mode.
    #[error("this session is locked to {0}")]
    Locked(AccessMode),
    /// The default mode permits more than the ceiling.
    #[error("default mode {default} exceeds ceiling {ceiling}")]
    DefaultAboveCeiling {
        /// The configured default mode.
        default: AccessMode,
        /// The configured ceiling.
        ceiling: AccessMode,
    },
}

/// The current access mode of a session and the rules for changing it.
#[derive(Clone, Debug)]
pub struct ModeState {
    current: AccessMode,
    default: AccessMode,
    ceiling: AccessMode,
    locked: bool,
    last_activity: Option<Instant>,
}

impl ModeState {
    /// Starts in `default`, never allowing a mode above `ceiling`.
    ///
    /// # Errors
    ///
    /// Returns [`ModeError::DefaultAboveCeiling`] if `default` is not within
    /// `ceiling`.
    pub fn new(default: AccessMode, ceiling: AccessMode) -> Result<Self, ModeError> {
        if !default.within(ceiling) {
            return Err(ModeError::DefaultAboveCeiling { default, ceiling });
        }
        Ok(Self {
            current: default,
            default,
            ceiling,
            locked: false,
            last_activity: None,
        })
    }

    /// A session fixed to `mode` that refuses every change.
    #[must_use]
    pub fn locked(mode: AccessMode) -> Self {
        Self {
            current: mode,
            default: mode,
            ceiling: mode,
            locked: true,
            last_activity: None,
        }
    }

    /// The mode statements are currently checked against.
    #[must_use]
    pub fn current(&self) -> AccessMode {
        self.current
    }

    /// Whether switching to `to` would permit something `current` does not.
    #[must_use]
    pub fn needs_confirmation(&self, to: AccessMode) -> bool {
        !to.within(self.current)
    }

    /// Switches to `to`, recording activity at `now`. The caller confirms
    /// with the user first when [`needs_confirmation`](Self::needs_confirmation).
    ///
    /// # Errors
    ///
    /// Returns [`ModeError::Locked`] for a locked session (unless `to` is its
    /// own mode) and [`ModeError::AboveCeiling`] if `to` is not within the
    /// ceiling.
    pub fn switch(mut self, to: AccessMode, now: Instant) -> Result<Self, ModeError> {
        if self.locked {
            if to == self.current {
                return Ok(self);
            }
            return Err(ModeError::Locked(self.current));
        }
        if !to.within(self.ceiling) {
            return Err(ModeError::AboveCeiling {
                requested: to,
                ceiling: self.ceiling,
            });
        }
        self.current = to;
        self.last_activity = Some(now);
        Ok(self)
    }

    /// Records activity at `now`, postponing any idle revert.
    ///
    /// If `idle` has already passed since the last activity, the session
    /// first reverts to its default mode (as [`revert_if_idle`](Self::revert_if_idle)
    /// does), so activity after expiry cannot keep a raised mode alive.
    #[must_use]
    pub fn touch(self, now: Instant, idle: Duration) -> Self {
        let mut s = self.revert_if_idle(now, idle);
        s.last_activity = Some(now);
        s
    }

    /// Returns to the default mode once `idle` has passed since the last
    /// activity, if the session is not already there.
    #[must_use]
    pub fn revert_if_idle(mut self, now: Instant, idle: Duration) -> Self {
        if self.current != self.default
            && let Some(last) = self.last_activity
            && now.saturating_duration_since(last) >= idle
        {
            self.current = self.default;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AccessMode::{Admin, Edit, Manage, View};

    #[test]
    fn new_rejects_default_above_ceiling() {
        assert_eq!(
            ModeState::new(Edit, View).unwrap_err(),
            ModeError::DefaultAboveCeiling {
                default: Edit,
                ceiling: View
            }
        );
    }

    #[test]
    fn switch_above_ceiling_fails() {
        let now = Instant::now();
        let s = ModeState::new(View, Edit).unwrap();
        assert_eq!(
            s.clone().switch(Admin, now).unwrap_err(),
            ModeError::AboveCeiling {
                requested: Admin,
                ceiling: Edit
            }
        );
        assert_eq!(
            s.switch(Manage, now).unwrap_err(),
            ModeError::AboveCeiling {
                requested: Manage,
                ceiling: Edit
            }
        );
    }

    #[test]
    fn locked_never_switches() {
        let now = Instant::now();
        assert_eq!(
            ModeState::locked(View).switch(Edit, now).unwrap_err(),
            ModeError::Locked(View)
        );
        assert_eq!(
            ModeState::locked(View).switch(View, now).unwrap().current(),
            View
        );
    }

    #[test]
    fn escalation_needs_confirmation_deescalation_does_not() {
        let s = ModeState::new(View, Admin).unwrap();
        assert!(s.needs_confirmation(Edit));
        let a = ModeState::new(Admin, Admin).unwrap();
        assert!(!a.needs_confirmation(View));
    }

    #[test]
    fn idle_revert() {
        let t0 = Instant::now();
        let m = Duration::from_mins(1);
        let s = ModeState::new(View, Admin)
            .unwrap()
            .switch(Edit, t0)
            .unwrap();
        let idle = DEFAULT_IDLE_REVERT;
        assert_eq!(
            s.clone()
                .revert_if_idle(t0 + Duration::from_secs(14 * 60 + 59), idle)
                .current(),
            Edit
        );
        assert_eq!(s.clone().revert_if_idle(t0 + 15 * m, idle).current(), View);
        let touched = s.touch(t0 + 10 * m, idle);
        assert_eq!(
            touched
                .clone()
                .revert_if_idle(t0 + Duration::from_secs(25 * 60 - 1), idle)
                .current(),
            Edit
        );
        assert_eq!(touched.revert_if_idle(t0 + 25 * m, idle).current(), View);
    }

    #[test]
    fn touch_after_expiry_reverts_to_default() {
        let t0 = Instant::now();
        let idle = DEFAULT_IDLE_REVERT;
        let s = ModeState::new(View, Admin)
            .unwrap()
            .switch(Edit, t0)
            .unwrap()
            .touch(t0 + idle, idle);
        assert_eq!(s.current(), View);
        // Later activity does not bring the elevated mode back.
        assert_eq!(s.touch(t0 + idle + idle, idle).current(), View);
    }

    #[test]
    fn new_starts_in_default() {
        let s = ModeState::new(View, Admin).unwrap();
        assert_eq!(s.current(), View);
        assert_eq!(ModeState::new(Edit, Edit).unwrap().current(), Edit);
    }

    #[test]
    fn switch_within_ceiling_succeeds() {
        let now = Instant::now();
        let s = ModeState::new(View, Edit).unwrap();
        assert_eq!(s.switch(Edit, now).unwrap().current(), Edit);
        let s = ModeState::new(View, Admin).unwrap();
        assert_eq!(s.clone().switch(Manage, now).unwrap().current(), Manage);
        assert_eq!(s.switch(Admin, now).unwrap().current(), Admin);
    }

    #[test]
    fn locked_same_mode_switch_is_a_no_op() {
        let now = Instant::now();
        let s = ModeState::locked(Edit).switch(Edit, now).unwrap();
        assert_eq!(s.current(), Edit);
        assert_eq!(s.switch(View, now).unwrap_err(), ModeError::Locked(Edit));
    }

    #[test]
    fn revert_if_idle_at_default_is_a_no_op() {
        let t0 = Instant::now();
        let idle = DEFAULT_IDLE_REVERT;
        let s = ModeState::new(Edit, Admin).unwrap();
        assert_eq!(
            s.clone().revert_if_idle(t0 + 2 * idle, idle).current(),
            Edit
        );
        let back = s.switch(Edit, t0).unwrap();
        assert_eq!(back.revert_if_idle(t0 + 2 * idle, idle).current(), Edit);
    }
}
