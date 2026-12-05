//! Which thread may write through a data folder: once a [`crate::writer::Writer`] serves it,
//! only the writer's thread. A profile made for tests that drive a disk directly
//! ([`super::Profile::unbound`]) and the diagnostics folder's handle the crash report writes
//! through ([`super::Diagnostics`]) may write from any thread.
use std::sync::{Arc, OnceLock};
use std::thread::ThreadId;

use crate::error::FsError;

#[derive(Clone, Debug)]
pub(super) enum Writes {
    /// Only the thread of the writer bound to it, shared by every clone; none before a writer
    /// is bound.
    Bound(Arc<OnceLock<ThreadId>>),
    /// Any thread.
    Anywhere,
}

impl Writes {
    pub(super) fn bound() -> Self {
        Writes::Bound(Arc::new(OnceLock::new()))
    }

    /// Records the writer's thread; refused when another writer already serves this folder,
    /// or when writes are not bound to a writer at all.
    pub(super) fn bind(&self, thread: ThreadId) -> Result<(), FsError> {
        match self {
            Writes::Bound(writer) => writer.set(thread).map_err(|_| FsError::Refused),
            Writes::Anywhere => Ok(()),
        }
    }

    /// Whether the current thread may write.
    pub(super) fn allowed(&self) -> bool {
        match self {
            Writes::Bound(writer) => writer
                .get()
                .is_some_and(|thread| *thread == std::thread::current().id()),
            Writes::Anywhere => true,
        }
    }
}
