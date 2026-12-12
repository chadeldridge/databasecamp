//! Platform-appropriate application directories for DataBaseCamp (`dbc`).

use directories::ProjectDirs;

/// Returns the standard platform directories for `dbc`, or `None` if no home
/// directory could be determined.
#[must_use]
pub fn project_dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("", "", "dbc")
}
