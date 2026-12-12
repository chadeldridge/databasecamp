//! Access-mode enforcement: the statement guard and the mode state machine.

mod authorize;
mod classify;
mod run;
mod state;

pub use authorize::{Denial, Denied, authorize};
pub use classify::classify_checked;
pub use run::{App, ApprovedBy, RunDenied, RunPlan, plan_adhoc, plan_script, required_mode};
pub use state::{DEFAULT_IDLE_REVERT, ModeError, ModeState};
