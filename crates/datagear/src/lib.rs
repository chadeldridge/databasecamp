//! DataGear: extension API for DataBaseCamp drivers, dialects and cloud providers.

mod dialect;
mod error;
mod mode;
mod statement;

#[cfg(feature = "sql")]
pub mod sql;

pub use dialect::{Classified, Dialect};
pub use error::ParseModeError;
pub use mode::AccessMode;
pub use statement::StatementKind;
