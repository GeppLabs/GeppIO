//! [`Problems`]: what went wrong with the grants file, as typed values for the application to
//! show (with its own texts): a file that could not be read, so no grant counts and the file
//! is never written over, and each save that did not reach the disk, from the caller's thread
//! or the writer's.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::error::HostError;

/// The most problems kept unread; an older one is dropped for a newer one.
pub const KEPT: usize = 64;

/// A problem with the grants file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileProblem {
    /// The file could not be read: it is kept as it is, no grant in it counts, and nothing is
    /// written over it while the host runs.
    Unreadable(HostError),
    /// A save did not reach the disk: the change is in effect for this run only.
    NotSaved(HostError),
}

/// The receiving side of the grants file's problems; clones share one queue.
#[derive(Clone, Debug, Default)]
pub struct Problems {
    queue: Arc<Mutex<VecDeque<FileProblem>>>,
}

impl Problems {
    fn queue(&self) -> MutexGuard<'_, VecDeque<FileProblem>> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes every problem not read yet, the oldest first.
    pub fn take(&self) -> Vec<FileProblem> {
        self.queue().drain(..).collect()
    }

    /// Adds a problem, dropping the oldest beyond [`KEPT`].
    pub(crate) fn push(&self, problem: FileProblem) {
        let mut queue = self.queue();
        if queue.len() >= KEPT {
            queue.pop_front();
        }
        queue.push_back(problem);
    }
}
