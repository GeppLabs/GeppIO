//! One scan as its thread and the window share it ([`Job`]), how it ends and what it says of
//! itself ([`Progress`]), and the one scan of a kind that a window has at a time ([`Slot`]).
//!
//! The walk asks [`Job::running`] before every step, for each entry of a project of any size, so
//! the question takes no lock. The lock is for what the two sides exchange: the scan gives what
//! it counted and found in blocks ([`super::Visit::due`]), in a search by its readers, and the
//! window takes it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use super::Halt;
use crate::git::left_out::LeftOut;
use crate::search::{Msg, SearchLimits, Status, reason};

/// Milliseconds since the job started.
pub trait Clock: Send + Sync {
    fn elapsed_ms(&self) -> u64;
}

/// The monotonic clock.
pub struct SystemClock(std::time::Instant);

impl SystemClock {
    pub fn start() -> Self {
        Self(std::time::Instant::now())
    }
}

impl Clock for SystemClock {
    fn elapsed_ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }
}

/// How far the walk went, as it last told, and how the scan ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub status: Status,
    pub reason: Option<Msg>,
    pub visited: usize,
    pub skipped: usize,
}

/// A job and what it found, shared by the scan's threads and the window.
pub struct Job<S> {
    pub id: u64,
    pub limits: SearchLimits,
    /// The folders that the walk goes to after everything else.
    pub(super) last: Arc<LeftOut>,
    state: Mutex<(Progress, S)>,
    revoked: AtomicBool,
    /// Whether the status is a final one: changed with it, under the lock ([`Self::end`]).
    ended: AtomicBool,
    clock: Box<dyn Clock>,
}

impl<S> Job<S> {
    pub(super) fn new(id: u64, limits: SearchLimits, data: S, clock: Box<dyn Clock>) -> Self {
        Self {
            id,
            limits,
            last: Arc::default(),
            state: Mutex::new((
                Progress {
                    status: Status::Running,
                    reason: None,
                    visited: 0,
                    skipped: 0,
                },
                data,
            )),
            revoked: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            clock,
        }
    }

    /// The same job, going to the folders that Git ignores after everything else. `folders` are
    /// the ones that are known when it starts: it asks for no others.
    pub fn ignored_last(mut self, folders: Arc<LeftOut>) -> Self {
        self.last = folders;
        self
    }

    /// The progress and the data, locked.
    pub fn lock(&self) -> MutexGuard<'_, (Progress, S)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The job no longer belongs to the window; the walker stops at its next check and nothing
    /// it found may be used.
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::SeqCst);
    }

    /// Whether the job still belongs to the window.
    pub fn current(&self) -> bool {
        !self.revoked.load(Ordering::SeqCst)
    }

    /// Ends a running job with `status`, for the reason `why`; one that ended keeps how it did.
    pub(super) fn end(&self, progress: &mut Progress, status: Status, why: Option<Msg>) {
        if progress.status == Status::Running {
            progress.status = status;
            progress.reason = why;
            self.ended.store(true, Ordering::SeqCst);
        }
    }

    /// Milliseconds since the job started.
    pub(super) fn now(&self) -> u64 {
        self.clock.elapsed_ms()
    }

    /// Whether the job's time is over.
    fn late(&self) -> bool {
        self.now() >= self.limits.deadline_ms
    }

    /// A running job past its deadline becomes partial.
    pub(super) fn deadline(&self, progress: &mut Progress) {
        if self.late() {
            self.end(progress, Status::Partial, Some(reason::TIME));
        }
    }

    /// Whether the scan goes on: the job belongs to the window, did not end and has time left.
    pub fn running(&self) -> Result<(), Halt> {
        if !self.current() || self.ended.load(Ordering::SeqCst) {
            return Err(Halt::Stop);
        }
        if self.late() {
            self.deadline(&mut self.lock().0);
            return Err(Halt::Stop);
        }
        Ok(())
    }

    /// Ends the job as partial for the reason `why` (a job that ended meanwhile keeps how).
    pub(super) fn stop(&self, why: Msg) -> Halt {
        self.end(&mut self.lock().0, Status::Partial, Some(why));
        Halt::Stop
    }

    /// The progress, after the deadline is looked at.
    pub fn progress(&self) -> Progress {
        let mut state = self.lock();
        self.deadline(&mut state.0);
        state.0.clone()
    }
}

/// What a revoked job lets go of at once (its matches or its inventory).
pub trait Release {
    fn release(&mut self);
}

impl<S: Release> Job<S> {
    /// [`Job::revoke`] and the retained results dropped.
    pub fn revoke_all(&self) {
        self.revoke();
        self.lock().1.release();
    }
}

/// One window's scanner of a kind (one drain loop per store): the
/// current job and whether a scan task, the current one or a revoked one still returning,
/// runs. A new scan begins only after the previous task returned; dropping the slot (the
/// window closes) revokes the job.
pub struct Slot<S: Release> {
    job: Option<Arc<Job<S>>>,
    scanning: bool,
}

impl<S: Release> Default for Slot<S> {
    fn default() -> Self {
        Self {
            job: None,
            scanning: false,
        }
    }
}

impl<S: Release> Slot<S> {
    /// The current job.
    pub fn current(&self) -> Option<Arc<Job<S>>> {
        self.job.clone()
    }
    /// A scan task still runs (a new one must wait).
    pub fn scanning(&self) -> bool {
        self.scanning
    }
    /// Revokes and drops the current job; its task stops at its next check.
    pub fn revoke(&mut self) {
        if let Some(job) = self.job.take() {
            job.revoke_all();
        }
    }
    /// [`Self::revoke`] for a job that may hold much: what it retains is for the caller to drop
    /// ([`Job::revoke_all`]) where that keeps nobody waiting.
    pub fn let_go(&mut self) -> Option<Arc<Job<S>>> {
        let job = self.job.take()?;
        job.revoke();
        Some(job)
    }
    /// Takes `job` as the current one with its scan running; `false` (nothing changes) while
    /// a previous scan task still runs.
    pub fn begin(&mut self, job: Arc<Job<S>>) -> bool {
        if self.scanning {
            return false;
        }
        self.revoke();
        self.job = Some(job);
        self.scanning = true;
        true
    }
    /// The scan task returned.
    pub fn finished(&mut self) {
        self.scanning = false;
    }
}

impl<S: Release> Drop for Slot<S> {
    fn drop(&mut self) {
        self.revoke();
    }
}
