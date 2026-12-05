//! The failures of the writer's background jobs, as typed values for the application to show:
//! read at once ([`Failures::try_next`]) or awaited ([`Failures::next`]), which wakes the
//! awaiting task when the writer's thread records one. Standard library only.
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use crate::error::FsError;
use crate::profile::ProfileFile;

/// The most failures kept unread; an older one is dropped for a newer one.
const KEPT: usize = 64;

/// A background write that failed: the file it was for and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure {
    pub key: ProfileFile,
    pub error: FsError,
}

#[derive(Default)]
struct State {
    items: VecDeque<Failure>,
    waker: Option<Waker>,
    /// The writer has stopped: nothing more will come.
    closed: bool,
}

/// The receiving side, held by the application.
pub struct Failures {
    shared: Arc<Mutex<State>>,
}

/// The writer's side.
#[derive(Clone)]
pub(super) struct Sink {
    shared: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn channel() -> (Sink, Failures) {
    let shared = Arc::new(Mutex::new(State::default()));
    (
        Sink {
            shared: Arc::clone(&shared),
        },
        Failures { shared },
    )
}

impl Sink {
    pub(super) fn send(&self, failure: Failure) {
        let waker = {
            let mut state = lock(&self.shared);
            if state.items.len() == KEPT {
                state.items.pop_front();
            }
            state.items.push_back(failure);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    pub(super) fn close(&self) {
        let waker = {
            let mut state = lock(&self.shared);
            state.closed = true;
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl Failures {
    /// The oldest failure not read yet, if any.
    pub fn try_next(&self) -> Option<Failure> {
        lock(&self.shared).items.pop_front()
    }

    /// The next failure, once there is one; `None` once the writer has stopped and every
    /// failure was read.
    pub fn next(&self) -> Next<'_> {
        Next { failures: self }
    }
}

/// The future of [`Failures::next`].
pub struct Next<'a> {
    failures: &'a Failures,
}

impl Future for Next<'_> {
    type Output = Option<Failure>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Failure>> {
        let mut state = lock(&self.failures.shared);
        if let Some(failure) = state.items.pop_front() {
            return Poll::Ready(Some(failure));
        }
        if state.closed {
            return Poll::Ready(None);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}
