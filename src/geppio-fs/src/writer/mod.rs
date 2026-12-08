//! The writer: one background thread that performs every write to the data folder, so that
//! no write runs on the thread that draws the interface.
//!
//! [`Writer::start`] binds the profile's writes to the writer's thread (a write through the
//! profile from any other thread is then refused, and a debug build fails an assertion
//! first), and its first act there
//! is [`Profile::clear_staging`]. Jobs are keyed by the file they write ([`WriteKey`]: a file of
//! the data folder, or a file in one of its folders) and run one at a time, in the order of
//! their places in the queue:
//! - [`Writer::submit`] (and [`Writer::write`]) queues a background job: a newer one for the
//!   same file replaces the last one still queued for it (the last content wins), never one in
//!   progress. The replacing job keeps the place of the one it replaces, so it may run before
//!   jobs for other files queued after that one. A failure is reported through [`Failures`],
//!   with the file it was for, before the job counts as done (so an idle writer has no failure
//!   still on its way).
//! - [`Writer::run`] queues a job its caller waits for, with its result: for callers already
//!   off the interface's thread that need the outcome (the remembered project, the copies of
//!   drafts). It is never replaced. From the writer's own thread it runs at once.
//!   [`Writer::run_within`] waits at most a given time, for a caller that cannot wait longer
//!   (the layout saves the user asks for): past it, a job that has not started is cancelled.
//! - [`Writer::flush`] waits, at most a given time, until every job queued at the moment of
//!   the call is done, and returns their failures.
//!
//! The thread sleeps on its queue while there is nothing to do. A job that panics is a failure
//! of that job; the thread goes on. A poisoned lock is recovered. Dropping the last handle
//! asks the thread to finish what is queued and joins it, waiting at most [`STOP_BOUND`]
//! (past it the thread is left to finish on its own).
mod failures;
mod queue;

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{JoinHandle, ThreadId};
use std::time::Duration;

pub use failures::{Failure, Failures, Next};
pub use queue::Flushed;

use crate::atomic::Expect;
use crate::disk::{Disk, RealDisk};
use crate::error::FsError;
use crate::name::FileName;
use crate::profile::{Profile, ProfileFile, ProfileFolder};
use queue::{Shared, Work};

/// The file a job of the writer writes: jobs for the same one coalesce, and a failure names
/// it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WriteKey {
    /// A file directly inside the data folder.
    File(ProfileFile),
    /// The file of that name inside a folder of the data folder.
    InFolder(ProfileFolder, FileName),
}

impl From<ProfileFile> for WriteKey {
    fn from(file: ProfileFile) -> WriteKey {
        WriteKey::File(file)
    }
}

/// How long dropping the last handle waits for the thread to finish its queue.
pub const STOP_BOUND: Duration = Duration::from_secs(5);

/// The writer's thread name.
pub const THREAD: &str = "geppio-writer";

/// The states of a job of [`Writer::run_within`]: queued, started, or cancelled before it
/// started.
const QUEUED: u8 = 0;
const STARTED: u8 = 1;
const CANCELLED: u8 = 2;

/// A handle to the writer (see the module documentation). Clones share one thread.
pub struct Writer<D: Disk = RealDisk> {
    inner: Arc<Inner<D>>,
}

impl<D: Disk> Clone for Writer<D> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<D: Disk> std::fmt::Debug for Writer<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writer")
            .field("profile", &self.inner.profile)
            .finish()
    }
}

struct Inner<D: Disk> {
    shared: Arc<Shared<D>>,
    profile: Profile<D>,
    thread: ThreadId,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl<D: Disk> Drop for Inner<D> {
    fn drop(&mut self) {
        // From the writer's own thread it cannot wait for itself: it only asks to stop.
        let own = std::thread::current().id() == self.thread;
        let stopped = self
            .shared
            .stop(if own { Duration::ZERO } else { STOP_BOUND });
        let join = self
            .join
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if stopped
            && !own
            && let Some(join) = join
        {
            let _ = join.join();
        }
    }
}

impl<D: Disk> Writer<D> {
    /// Starts the writer for `profile` and returns it with the receiver of its failures.
    /// Refused when another writer already serves this profile or the thread cannot start.
    pub fn start(profile: Profile<D>) -> Result<(Self, Failures), FsError> {
        let shared = Arc::new(Shared::new());
        let (sink, failures) = failures::channel();
        let (thread_shared, thread_profile) = (Arc::clone(&shared), profile.clone());
        let join = std::thread::Builder::new()
            .name(THREAD.to_owned())
            .spawn(move || queue::serve(&thread_shared, &thread_profile, &sink))
            .map_err(|_| FsError::Io)?;
        let thread = join.thread().id();
        if let Err(error) = profile.bind_writer(thread) {
            shared.stop(STOP_BOUND);
            let _ = join.join();
            return Err(error);
        }
        shared.open();
        let writer = Self {
            inner: Arc::new(Inner {
                shared,
                profile,
                thread,
                join: Mutex::new(Some(join)),
            }),
        };
        Ok((writer, failures))
    }

    /// Queues `job` for `key` in the background (see the module documentation); whether it
    /// was taken (not once the writer is stopping).
    pub fn submit(
        &self,
        key: impl Into<WriteKey>,
        job: impl FnOnce(&Profile<D>) -> Result<(), FsError> + Send + 'static,
    ) -> bool {
        self.inner
            .shared
            .enqueue(key.into(), Work::Background(Box::new(job)))
    }

    /// Queues the atomic replacement of `key` with `bytes` ([`Profile::write`]).
    pub fn write(&self, key: ProfileFile, bytes: Vec<u8>, expect: Expect, limit: usize) -> bool {
        self.submit(key, move |profile| {
            profile.write(key, &bytes, &expect, limit).map(|_| ())
        })
    }

    /// Runs `job` for `key` on the writer's thread and waits for its result; at once when
    /// called from that thread. [`FsError::Io`] when the writer has stopped or the job
    /// panicked.
    pub fn run<T: Send + 'static>(
        &self,
        key: impl Into<WriteKey>,
        job: impl FnOnce(&Profile<D>) -> T + Send + 'static,
    ) -> Result<T, FsError> {
        if self.on_writer_thread() {
            return Ok(job(&self.inner.profile));
        }
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let taken = self.inner.shared.enqueue(
            key.into(),
            Work::Waited(Box::new(move |profile| {
                let _ = sender.send(job(profile));
            })),
        );
        if !taken {
            return Err(FsError::Io);
        }
        receiver.recv().map_err(|_| FsError::Io)
    }

    /// As [`Writer::run`], waiting at most `bound`. Past it the caller gets
    /// [`FsError::Unconfirmed`] and the job is cancelled if it has not started: it then never
    /// runs. A job that had started runs to its end; its effects are its own, and its result is
    /// dropped.
    pub fn run_within<T: Send + 'static>(
        &self,
        key: impl Into<WriteKey>,
        bound: Duration,
        job: impl FnOnce(&Profile<D>) -> T + Send + 'static,
    ) -> Result<T, FsError> {
        if self.on_writer_thread() {
            return Ok(job(&self.inner.profile));
        }
        let state = Arc::new(AtomicU8::new(QUEUED));
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let starting = Arc::clone(&state);
        let taken = self.inner.shared.enqueue(
            key.into(),
            Work::Waited(Box::new(move |profile| {
                if starting
                    .compare_exchange(QUEUED, STARTED, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    let _ = sender.send(job(profile));
                }
            })),
        );
        if !taken {
            return Err(FsError::Io);
        }
        match receiver.recv_timeout(bound) {
            Ok(result) => Ok(result),
            Err(RecvTimeoutError::Timeout) => {
                // Not started yet: it never will. Started: it runs on, unseen.
                let _ =
                    state.compare_exchange(QUEUED, CANCELLED, Ordering::AcqRel, Ordering::Acquire);
                Err(FsError::Unconfirmed)
            }
            Err(RecvTimeoutError::Disconnected) => Err(FsError::Io),
        }
    }

    /// Waits until every job queued now is done, at most `bound`; at once (incomplete) from
    /// the writer's own thread, which cannot wait for itself.
    pub fn flush(&self, bound: Duration) -> Flushed {
        if self.on_writer_thread() {
            return Flushed {
                complete: !self.busy(),
                failures: Vec::new(),
            };
        }
        self.inner.shared.flush(bound)
    }

    /// As [`Writer::flush`], for a process that is failing (the crash report): `None`, without
    /// waiting, when the queue's lock is held at the moment, since the thread holding it may
    /// be the failing one and never let it go.
    /// From the writer's own thread it does not wait.
    pub fn try_flush(&self, bound: Duration) -> Option<Flushed> {
        let bound = if self.on_writer_thread() {
            Duration::ZERO
        } else {
            bound
        };
        self.inner.shared.try_flush(bound)
    }

    /// Whether a job is queued or in progress.
    pub fn busy(&self) -> bool {
        self.inner.shared.busy()
    }

    /// Whether the current thread is the writer's.
    pub fn on_writer_thread(&self) -> bool {
        std::thread::current().id() == self.inner.thread
    }

    /// The profile the writer serves.
    pub fn profile(&self) -> &Profile<D> {
        &self.inner.profile
    }
}

#[cfg(test)]
mod tests;
