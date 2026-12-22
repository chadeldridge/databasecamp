//! Headless state for loaded script libraries and effective approvals.

use datapack::script::{Approval, LibraryScript, LoadedLibrary};

/// Loaded script libraries, aggregated effective approvals, and loading status.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ScriptsState {
    /// Personal and shared libraries loaded from disk.
    pub libraries: Vec<LoadedLibrary>,
    /// Effective approvals from personal and trusted libraries, in library order.
    pub approvals: Vec<Approval>,
    /// `true` while a library scan is in flight.
    pub loading: bool,
}

impl ScriptsState {
    /// Finds a loaded script and its owning library by script id.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<(&LoadedLibrary, &LibraryScript)> {
        self.libraries.iter().find_map(|lib| {
            lib.scripts
                .iter()
                .find(|script| script.id == id)
                .map(|script| (lib, script))
        })
    }
}
