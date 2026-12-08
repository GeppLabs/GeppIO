//! The epoch ticker: the engine's epoch counts the milliseconds since the ticker started, so a
//! deadline set as a number of ticks is a deadline in real time. A thread advances it while
//! code of an instance runs and sleeps on a condition while none does, so an idle engine wakes
//! nothing; a run brings the epoch up to the time before it sets its deadline.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// One tick of the epoch.
pub(crate) const TICK_MS: u64 = 1;

struct Shared {
    engine: wasmtime::Engine,
    origin: Instant,
    ticks: Mutex<Ticks>,
    wake: Condvar,
}

struct Ticks {
    /// How many runs are under way.
    busy: usize,
    /// The epoch as this ticker advanced it.
    epoch: u64,
    stop: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Ticks> {
        self.ticks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Advances the epoch to the ticks elapsed since the origin.
    fn catch_up(&self, ticks: &mut Ticks) {
        let elapsed = u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        let target = elapsed / TICK_MS;
        while ticks.epoch < target {
            self.engine.increment_epoch();
            ticks.epoch += 1;
        }
    }
}

/// The ticker of one engine (see the module documentation). Dropping it stops its thread.
pub(crate) struct Ticker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Ticker {
    /// Starts the ticker's thread for `engine`.
    pub(crate) fn start(engine: wasmtime::Engine) -> std::io::Result<Ticker> {
        let shared = Arc::new(Shared {
            engine,
            origin: Instant::now(),
            ticks: Mutex::new(Ticks {
                busy: 0,
                epoch: 0,
                stop: false,
            }),
            wake: Condvar::new(),
        });
        let running = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("geppio-plugin-epoch".into())
            .spawn(move || tick(&running))?;
        Ok(Ticker {
            shared,
            thread: Some(thread),
        })
    }

    /// A run of code: the epoch is up to date and advances until the run ends.
    pub(crate) fn run(&self) -> Run<'_> {
        let mut ticks = self.shared.lock();
        self.shared.catch_up(&mut ticks);
        ticks.busy += 1;
        drop(ticks);
        self.shared.wake.notify_all();
        Run {
            shared: &self.shared,
        }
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
        shared.catch_up(&mut ticks);
        drop(ticks);
        std::thread::sleep(Duration::from_millis(TICK_MS));
    }
}
