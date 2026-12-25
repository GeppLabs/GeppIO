//! The life of the plugins' thread, from the runtime it makes to the word that it is over.
//!
//! It first waits for the writes of an earlier host, then makes the runtime (without either, no
//! file is read), then the host over the stored grants and data, then installs the plugins; from
//! there it only runs cycles ([`Cycle`]) and sleeps between them, on its inbox alone: a letter
//! wakes it, or the first moment something is due, if any. Nothing else does: no interval, no
//! question asked again and again.
//!
//! It ends when it is asked to, before anything else a cycle does, or on a panic. Either way
//! the host is dropped first (its plugins stopped, their data handed to the writer), and only
//! then does the thread say it is over, together with how it ended: whoever hears that finds
//! the host gone.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvError, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use geppio_fs::Disk;
use geppio_plugin_host::broker::Numbers;
use geppio_plugin_host::{Clock, PluginRuntime, Wake};

use super::cycle::{Cycle, Next};
use super::message::Installed;
use super::report::{Out, Over};
use super::waiting::Asked;
use super::{LOAD_BOUND, RuntimeProblem, Start};

/// What reaches the thread.
#[derive(Debug)]
pub(super) enum Letter {
    /// A message of the application.
    Message(Asked),
    /// Look again: the end was asked, a write failed, or what changed in the interface can be told.
    Wake,
}

/// The end of one thread, asked by the handle and told by the thread.
#[derive(Debug, Default)]
pub(super) struct Fate {
    asked: AtomicBool,
    over: Mutex<bool>,
    told: Condvar,
}

impl Fate {
    fn state(&self) -> MutexGuard<'_, bool> {
        self.over.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for the end; whether it was asked before.
    pub(super) fn ask(&self) -> bool {
        self.asked.swap(true, Ordering::AcqRel)
    }

    /// Whether the end was asked.
    pub(super) fn asked(&self) -> bool {
        self.asked.load(Ordering::Acquire)
    }

    /// Whether the thread is over.
    pub(super) fn over(&self) -> bool {
        *self.state()
    }

    fn tell(&self) {
        *self.state() = true;
        self.told.notify_all();
    }

    /// Waits until the thread is over, at most `bound`; whether it is.
    pub(super) fn wait(&self, bound: Duration) -> bool {
        let waited = self
            .told
            .wait_timeout_while(self.state(), bound, |over| !*over);
        *waited.unwrap_or_else(PoisonError::into_inner).0
    }
}

/// What the thread works with.
pub(super) struct Seat {
    pub(super) inbox: Receiver<Letter>,
    pub(super) out: Arc<Out>,
    pub(super) fate: Arc<Fate>,
    /// Where its host's numbers come from: no two hosts of one handle give the same.
    pub(super) numbers: Arc<Numbers>,
}

/// The thread's body: does `work`, which leaves nothing of the host behind, and says how it
/// ended, a panic (of the caller's runtime being made) included.
pub(super) fn live(seat: &Seat, work: impl FnOnce(&Seat) -> Over) {
    let over = catch_unwind(AssertUnwindSafe(|| work(seat))).unwrap_or(Over::Panicked);
    seat.out.end(over, || seat.fate.tell());
}

/// Makes the runtime, opens the host over `start` and drives it to its end; or none of it while
/// what an earlier host left to be written is not on the disk.
pub(super) fn host<R: PluginRuntime, D: Disk>(
    seat: &Seat,
    start: Start<D>,
    wake: Wake,
    runtime: impl FnOnce() -> Result<(R, Box<dyn Clock>), RuntimeProblem>,
) -> Over {
    if let Some((_, writer)) = &start.folder
        && !writer.flush(LOAD_BOUND).complete
    {
        return Over::WritesLate;
    }
    match runtime() {
        Ok((runtime, clock)) => {
            let numbers = Arc::clone(&seat.numbers);
            let (cycle, installed) = Cycle::open(start, (wake, numbers), runtime, clock);
            drive(cycle, installed, seat)
        }
        Err(problem) => Over::NoRuntime(problem),
    }
}

/// Installs `installed` and runs cycles until the end is asked, then drops the host.
fn drive<R: PluginRuntime, D: Disk>(
    mut cycle: Cycle<R, D>,
    installed: Vec<Installed>,
    seat: &Seat,
) -> Over {
    let ran = catch_unwind(AssertUnwindSafe(|| {
        cycle.install(installed, &seat.out);
        rounds(&mut cycle, seat);
    }));
    // Dropped here, never while unwinding: the drop hands plugins' data over, and a second
    // panic there would then abort the process.
    let dropped = catch_unwind(AssertUnwindSafe(move || drop(cycle)));
    if ran.is_ok() && dropped.is_ok() {
        Over::Ended
    } else {
        Over::Panicked
    }
}

fn rounds<R: PluginRuntime, D: Disk>(cycle: &mut Cycle<R, D>, seat: &Seat) {
    let mut first = None;
    while !seat.fate.asked() {
        let next = cycle.turn(first.take(), seat);
        #[cfg(test)]
        seat.out.rests(next);
        match sleep(next, &seat.inbox) {
            Ok(letter) => first = letter,
            // Nobody is left to send anything.
            Err(RecvError) => break,
        }
    }
    cycle.close(first, seat);
}

/// Waits as `next` says; the letter that ended the wait, if one did.
fn sleep(next: Next, inbox: &Receiver<Letter>) -> Result<Option<Letter>, RecvError> {
    match next {
        Next::Again => Ok(None),
        Next::After(time) => match inbox.recv_timeout(time) {
            Ok(letter) => Ok(Some(letter)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(RecvError),
        },
        Next::Wait => inbox.recv().map(Some),
    }
}
