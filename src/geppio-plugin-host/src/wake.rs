//! [`Wake`]: how a write that failed on the writer's thread reaches a host that sleeps.
//!
//! The host's thread sleeps until something is due (`PluginHost::next_due`), and a save it
//! queued may fail long after that, on another thread. The grants file and the store of
//! plugins' own data call this once they recorded such a failure, or that one the application was
//! told of is over, so the host looks again only when there is something to see, and never asks at
//! intervals whether a write is done.

use std::fmt;
use std::sync::Arc;

/// What a queued write that failed calls, from the writer's thread, after its failure was
/// recorded, and one that went through after a failure that was told
/// ([`OwnFiles`](crate::OwnFiles)). It must return at once and never wait for the host.
#[derive(Clone, Default)]
pub struct Wake(Option<Arc<dyn Fn() + Send + Sync>>);

impl Wake {
    /// Calls `call` after each queued write that failed, and after one that ended a failure.
    pub fn new(call: impl Fn() + Send + Sync + 'static) -> Wake {
        Wake(Some(Arc::new(call)))
    }

    /// Tells the host to look again; without a call, nothing.
    pub(crate) fn call(&self) {
        if let Some(call) = &self.0 {
            call();
        }
    }
}

impl fmt::Debug for Wake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Wake").field(&self.0.is_some()).finish()
    }
}
