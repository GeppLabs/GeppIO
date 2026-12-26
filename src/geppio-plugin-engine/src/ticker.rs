//! The epoch ticker: while code of an instance runs, the engine's epoch goes forward once a
//! millisecond, so a deadline set as a number of ticks is a deadline in real time. While none
//! does, its thread sleeps on a condition and the epoch stands still, so an idle engine wakes
//! nothing, and the first run after any time finds nothing to make up for: a deadline counts from
//! the epoch of the moment it is set.
//!
//! Without the ticker no deadline would ever come, and code that loops would never give way. So a
//! defect on its thread is contained there: what runs then is past its deadline at once, no code
//! runs after it ([`Ticker::run`]), and the plugin host ends
//! ([`PluginRuntime::broken`](geppio_plugin_host::PluginRuntime::broken)). A panic hook runs before
//! the thread gets there, and one that writes a report may wait for the disk, so it calls
//! [`on_panic`] first.

use std::cell::OnceCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering, fence};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::instance::MAX_TIME_MS;

/// One tick of the epoch.
pub(crate) const TICK_MS: u64 = 1;

/// The name of the ticker's thread.
pub const TICKER_THREAD: &str = "geppio-plugin-epoch";

/// More ticks than any deadline is away: past them, whatever runs is over its own.
const PAST: u64 = MAX_TIME_MS / TICK_MS + 2;

thread_local! {
    /// What this thread ticks for, when it is a ticker's.
    static TICKS_FOR: OnceCell<Weak<Shared>> = const { OnceCell::new() };
}

/// What a panic hook does before all else, on the thread that panicked. On a ticker's thread it
/// stops the code that runs, and none runs after it; on any other it does nothing. It waits for
/// nothing.
pub fn on_panic() {
    let shared = TICKS_FOR.try_with(|ticks| ticks.get().and_then(Weak::upgrade));
    if let Ok(Some(shared)) = shared {
        shared.fail();
    }
}

struct Shared {
    engine: wasmtime::Engine,
    clock: Box<dyn Fn() -> Instant + Send + Sync>,
    ticks: Mutex<Ticks>,
    wake: Condvar,
    /// Its thread failed: no code runs any more.
    broken: AtomicBool,
}

/// What the ticker counts by.
#[derive(Debug)]
struct Ticks {
    /// How many runs are under way.
    busy: usize,
    /// The moment the epoch stands for.
    from: Instant,
    stop: bool,
}

impl Ticks {
    fn at(now: Instant) -> Ticks {
        Ticks {
            busy: 0,
            from: now,
            stop: false,
        }
    }

    /// Another run begins at `now`: how many ticks the epoch goes forward before its deadline is
    /// set. None after a rest: the epoch stands for `now` from here on.
    fn begin(&mut self, now: Instant) -> u64 {
        let due = if self.busy == 0 {
            self.from = now;
            0
        } else {
            self.pass(now)
        };
        self.busy += 1;
        due
    }

    /// How many ticks the epoch goes forward at `now`: those since the last time, and never more
    /// than whatever runs is stopped by, however long the computer slept meanwhile.
    fn pass(&mut self, now: Instant) -> u64 {
        let gone = now.saturating_duration_since(self.from).as_millis();
        let gone = u64::try_from(gone).unwrap_or(u64::MAX) / TICK_MS;
        if gone > PAST {
            self.from = now;
            return PAST;
        }
        self.from += Duration::from_millis(gone * TICK_MS);
        gone
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Ticks> {
        self.ticks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn advance(&self, ticks: u64) {
        for _ in 0..ticks {
            self.engine.increment_epoch();
        }
    }

    /// The ticker's thread failed. Nothing is locked for it: the thread may be in the middle of its
    /// panic. The mark comes first, so whoever sees a tick of these sees it too
    /// ([`Shared::failed`]).
    fn fail(&self) {
        self.broken.store(true, Ordering::Relaxed);
        fence(Ordering::Release);
        self.advance(PAST);
    }

    /// Whether it failed. When it did not, a failure yet to come puts the epoch past any deadline
    /// that this thread set before it asked.
    fn failed(&self) -> bool {
        fence(Ordering::Acquire);
        self.broken.load(Ordering::Relaxed)
    }
}

/// The ticker of one engine (see the module documentation). Dropping it stops its thread.
pub(crate) struct Ticker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Ticker {
    /// Starts the ticker's thread for `engine`, by `clock`.
    pub(crate) fn start(
        engine: wasmtime::Engine,
        clock: impl Fn() -> Instant + Send + Sync + 'static,
    ) -> std::io::Result<Ticker> {
        let shared = Arc::new(Shared {
            engine,
            ticks: Mutex::new(Ticks::at(clock())),
            clock: Box::new(clock),
            wake: Condvar::new(),
            broken: AtomicBool::new(false),
        });
        let running = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name(TICKER_THREAD.into())
            .spawn(move || {
                let _ = TICKS_FOR.with(|ticks| ticks.set(Arc::downgrade(&running)));
                if catch_unwind(AssertUnwindSafe(|| tick(&running))).is_err() {
                    // Whatever hook there is, or none.
                    running.fail();
                }
            })?;
        Ok(Ticker {
            shared,
            thread: Some(thread),
        })
    }

    /// A run of code: `set` sets its deadline, with the epoch up to date, and the epoch goes
    /// forward until the run ends. `None` once the ticker is [`broken`](Ticker::broken): nothing is
    /// to run then.
    pub(crate) fn run(&self, set: impl FnOnce()) -> Option<Run<'_>> {
        let mut ticks = self.shared.lock();
        let due = ticks.begin((self.shared.clock)());
        self.shared.advance(due);
        set();
        // Asked with the deadline set: a failure from here on is past it.
        if self.shared.failed() {
            ticks.busy -= 1;
            return None;
        }
        drop(ticks);
        self.shared.wake.notify_all();
        Some(Run {
            shared: &self.shared,
        })
    }

    /// Whether its thread failed: no code runs any more.
    pub(crate) fn broken(&self) -> bool {
        self.shared.failed()
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A run under way; it ends when dropped.
pub(crate) struct Run<'a> {
    shared: &'a Shared,
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        let mut ticks = self.shared.lock();
        ticks.busy = ticks.busy.saturating_sub(1);
    }
}

fn tick(shared: &Shared) {
    loop {
        let mut ticks = shared.lock();
        while ticks.busy == 0 && !ticks.stop {
            ticks = shared
                .wake
                .wait(ticks)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if ticks.stop {
            return;
        }
        drop(ticks);
        // With nothing held: whoever ends a run meanwhile waits for no defect of this.
        let now = (shared.clock)();
        let mut ticks = shared.lock();
        let due = ticks.pass(now);
        shared.advance(due);
        drop(ticks);
        std::thread::sleep(Duration::from_millis(TICK_MS));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use super::*;

    const DAY: Duration = Duration::from_secs(86_400);

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// After a rest of any length a run begins at once and its deadline counts from there; while
    /// one runs, the epoch goes forward by what passed.
    #[test]
    fn a_run_after_a_long_rest_makes_up_for_nothing() {
        let start = Instant::now();
        let mut ticks = Ticks::at(start);
        assert_eq!(ticks.begin(start + 10 * DAY), 0);
        assert_eq!(ticks.pass(start + 10 * DAY + ms(3)), 3);
        // Another beside it finds the epoch up to date.
        let half = Duration::from_micros(500);
        assert_eq!(ticks.begin(start + 10 * DAY + ms(5) + half), 2);
        assert_eq!(ticks.pass(start + 10 * DAY + ms(6)), 1, "no tick is lost");
        ticks.busy = 0;
        assert_eq!(ticks.begin(start + 20 * DAY), 0);
    }

    /// The ticker fails as a run begins, before its deadline is set, which then would never come.
    #[test]
    fn a_run_that_begins_as_the_ticker_fails_does_not_run() {
        let fails: Arc<OnceLock<Weak<Shared>>> = Arc::default();
        let told = Arc::clone(&fails);
        let clock = move || {
            if let Some(shared) = told.get().and_then(Weak::upgrade) {
                shared.fail();
            }
            Instant::now()
        };
        let ticker = Ticker::start(wasmtime::Engine::default(), clock).expect("a thread");
        assert!(!ticker.broken());
        assert!(fails.set(Arc::downgrade(&ticker.shared)).is_ok());
        assert!(ticker.run(|| {}).is_none());
        assert!(ticker.broken());
    }

    /// The computer slept while code ran: it is stopped, and the lock is not held to count what
    /// passed.
    #[test]
    fn code_that_ran_over_a_long_sleep_is_past_its_deadline_and_no_more() {
        let start = Instant::now();
        let mut ticks = Ticks::at(start);
        assert_eq!(ticks.begin(start), 0);
        assert_eq!(ticks.pass(start + 10 * DAY), PAST);
        // Past the deadline of the longest run.
        const { assert!(PAST > MAX_TIME_MS + 1) };
        assert_eq!(ticks.pass(start + 10 * DAY + ms(1)), 1);
    }
}
