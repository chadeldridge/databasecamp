//! Forwarding canceller that always targets the currently active connection.

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};

use datagear::{Canceller, DriverError};

/// A [`Canceller`] proxy whose underlying target can be swapped on reconnect.
pub(crate) struct ProxyCanceller {
    inner: RwLock<Arc<dyn Canceller>>,
}

impl ProxyCanceller {
    /// Creates a proxy initially targeting `initial`.
    pub(crate) fn new(initial: Arc<dyn Canceller>) -> Self {
        Self {
            inner: RwLock::new(initial),
        }
    }

    /// Replaces the target canceller for future cancel requests.
    pub(crate) fn swap(&self, next: Arc<dyn Canceller>) {
        let mut guard = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        *guard = next;
    }
}

impl fmt::Debug for ProxyCanceller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyCanceller").finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
impl Canceller for ProxyCanceller {
    async fn cancel(&self) -> Result<(), DriverError> {
        let target = {
            let guard = self.inner.read().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(&*guard)
        };
        target.cancel().await
    }
}
