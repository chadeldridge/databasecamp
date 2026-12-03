//! Access-mode enforcement: the statement guard and the mode state machine.

mod authorize;
mod state;

pub use authorize::{Denial, Denied, authorize};
pub use state::{DEFAULT_IDLE_REVERT, ModeError, ModeState};
