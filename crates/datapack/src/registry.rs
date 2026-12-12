//! Registry of available database drivers (gears).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use datagear::Driver;

/// Lookup table of registered database [`Driver`]s keyed by [`Driver::id`].
#[derive(Default, Clone)]
pub struct GearRegistry {
    drivers: BTreeMap<&'static str, Arc<dyn Driver>>,
}

impl GearRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `driver`, replacing any previous driver with the same id.
    pub fn register(&mut self, driver: Arc<dyn Driver>) {
        self.drivers.insert(driver.id(), driver);
    }

    /// Looks up a registered driver by id.
    #[must_use]
    pub fn driver(&self, id: &str) -> Option<Arc<dyn Driver>> {
        self.drivers.get(id).cloned()
    }

    /// Returns the registered driver ids in sorted order.
    #[must_use]
    pub fn ids(&self) -> Vec<&'static str> {
        self.drivers.keys().copied().collect()
    }
}

impl fmt::Debug for GearRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GearRegistry")
            .field("ids", &self.ids())
            .finish()
    }
}
