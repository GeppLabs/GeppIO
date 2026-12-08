//! The writer's queue and its thread's loop. Jobs run one at a time in the order their slot
//! was taken; a newer background job for a key replaces the last one still queued for it
//! (keeping that slot), never one in progress. Slots complete in order, so "everything queued
//! up to slot n is done" is one number.
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use super::WriteKey;
use super::failures::{Failure, Sink};
use crate::disk::Disk;
use crate::error::FsError;
use crate::profile::Profile;

/// A background job: its failure goes to the application.
pub(super) type Background<D> = Box<dyn FnOnce(&Profile<D>) -> Result<(), FsError> + Send>;
/// A job its caller waits for: it hands its result back itself.
pub(super) type Waited<D> = Box<dyn FnOnce(&Profile<D>) + Send>;

pub(super) enum Work<D: Disk> {
    Background(Background<D>),
    Waited(Waited<D>),
}

struct Queued<D: Disk> {
    slot: u64,
    key: WriteKey,
    work: Work<D>,
}

/// The first slot: the thread clears what an interrupted process left before any job.
const CLEARING: u64 = 1;

/// The most failures kept for [`Shared::flush`] to report.
const RECENT: usize = 64;

struct State<D: Disk> {
    queue: VecDeque<Queued<D>>,
    /// The slot in progress.
    running: Option<u64>,
    /// The last slot taken (slots start at 1).
    taken: u64,
    /// Every slot up to this one is done.
    done: u64,
    /// Failures of done slots, the newest last.
    recent: VecDeque<(u64, Failure)>,
    /// The thread may start (the profile's writes are bound to it).
    open: bool,
    stopping: bool,
    stopped: bool,
}

/// The state the handles and the thread share.
pub(super) struct Shared<D: Disk> {
    state: Mutex<State<D>>,
    /// Wakes the thread: a job, the opening or the stop.
    work: Condvar,
    /// Wakes those waiting for progress (flushes, the stop).
    progress: Condvar,
}

/// What a flush saw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flushed {
    /// Everything queued when the flush began is done.
    pub complete: bool,
    /// The failures of the jobs the flush waited for.
    pub failures: Vec<Failure>,
}

impl<D: Disk> Shared<D> {
    pub(super) fn new() -> Self {
        Self {
            // Slot 1 is the clearing of staging leftovers the thread does first.
            state: Mutex::new(State {
                queue: VecDeque::new(),
                running: Some(CLEARING),
                taken: CLEARING,
                done: 0,
                recent: VecDeque::new(),
                open: false,
                stopping: false,
                stopped: false,
            }),
            work: Condvar::new(),
            progress: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<D>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets the thread start.
    pub(super) fn open(&self) {
        self.lock().open = true;
        self.work.notify_all();
    }

    /// Queues `work` for `key`; whether it was taken (not after a stop). A background job
    /// replaces the last job queued for the same key when that one is a background job too.
    pub(super) fn enqueue(&self, key: WriteKey, work: Work<D>) -> bool {
        let mut state = self.lock();
        if state.stopping {
            return false;
        }
        let last = state
            .queue
            .iter_mut()
            .rev()
            .find(|queued| queued.key == key);
        match (last, work) {
            (Some(queued), Work::Background(job)) if matches!(queued.work, Work::Background(_)) => {
                queued.work = Work::Background(job);
            }
            (_, work) => {
                state.taken += 1;
                let slot = state.taken;
                state.queue.push_back(Queued { slot, key, work });
            }
        }
        drop(state);
        self.work.notify_one();
        true
    }

    /// Whether a job is queued or in progress.
    pub(super) fn busy(&self) -> bool {
        let state = self.lock();
        !state.queue.is_empty() || state.running.is_some()
    }

    /// Waits until every job queued now is done, at most `bound`.
    pub(super) fn flush(&self, bound: Duration) -> Flushed {
        self.flush_from(self.lock(), bound)
    }

    /// As [`Shared::flush`], unless the queue's lock is held at the moment: then nothing is
    /// waited for (`None`), as the thread holding it may be the one failing.
    pub(super) fn try_flush(&self, bound: Duration) -> Option<Flushed> {
        let state = match self.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        Some(self.flush_from(state, bound))
    }

    fn flush_from(&self, mut state: MutexGuard<'_, State<D>>, bound: Duration) -> Flushed {
        let deadline = Instant::now() + bound;
        let (from, target) = (state.done, state.taken);
        while state.done < target && !state.stopped {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .progress
                .wait_timeout(state, left)
                .map(|(state, _)| state)
                .unwrap_or_else(|poisoned| poisoned.into_inner().0);
        }
        Flushed {
            complete: state.done >= target,
            failures: state
                .recent
                .iter()
                .filter(|(slot, _)| *slot > from && *slot <= target)
                .map(|(_, failure)| failure.clone())
                .collect(),
        }
    }

    /// Asks the thread to stop once the queue is empty; waits for that at most `bound`.
    /// Whether it stopped.
    pub(super) fn stop(&self, bound: Duration) -> bool {
        let deadline = Instant::now() + bound;
        let mut state = self.lock();
        state.stopping = true;
        self.work.notify_all();
        while !state.stopped {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self
                .progress
                .wait_timeout(state, left)
                .map(|(state, _)| state)
                .unwrap_or_else(|poisoned| poisoned.into_inner().0);
        }
        true
    }

    /// Waits until the thread may start; `false` when it is stopped before that.
    fn opened(&self) -> bool {
        let mut state = self.lock();
        while !state.open {
            if state.stopping {
                return false;
            }
            state = self
                .work
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        true
    }

    /// The next job; `None` once stopping with nothing queued.
    fn next(&self) -> Option<Queued<D>> {
        let mut state = self.lock();
        loop {
            if let Some(job) = state.queue.pop_front() {
                state.running = Some(job.slot);
                return Some(job);
            }
            if state.stopping {
                return None;
            }
            state = self
                .work
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn finished(&self, slot: u64, failure: Option<Failure>) {
        let mut state = self.lock();
        state.running = None;
        state.done = slot;
        if let Some(failure) = failure {
            if state.recent.len() == RECENT {
                state.recent.pop_front();
            }
            state.recent.push_back((slot, failure));
        }
        drop(state);
        self.progress.notify_all();
    }

    /// Runs `f` while this thread holds the queue's lock.
    #[cfg(test)]
    pub(super) fn while_locked(&self, f: impl FnOnce()) {
        let _held = self.lock();
        f();
    }

    fn stopped(&self) {
        self.lock().stopped = true;
        self.progress.notify_all();
    }
}

/// The thread's loop: once open, it clears what an interrupted process left, then runs each
/// job, a panic in a job becoming that job's failure; it ends when asked to stop and the
/// queue is empty.
pub(super) fn serve<D: Disk>(shared: &Shared<D>, profile: &Profile<D>, sink: &Sink) {
    if shared.opened() {
        let _ = catch_unwind(AssertUnwindSafe(|| profile.clear_staging()));
        shared.finished(CLEARING, None);
    }
    while let Some(job) = shared.next() {
        let failure = match job.work {
            Work::Background(work) => match catch_unwind(AssertUnwindSafe(|| work(profile))) {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error),
                Err(_) => Some(FsError::Io),
            },
            // A waited job hands its result back; a panic drops its sender, which its caller
            // sees as a failure.
            Work::Waited(work) => {
                let _ = catch_unwind(AssertUnwindSafe(|| work(profile)));
                None
            }
        };
        let failure = failure.map(|error| Failure {
            key: job.key,
            error,
        });
        // The failure is on its way before the job counts as done: whoever sees the writer
        // idle can already read it.
        if let Some(failure) = &failure {
            sink.send(failure.clone());
        }
        shared.finished(job.slot, failure);
    }
    shared.stopped();
    sink.close();
}
