//! The plugins' host without its thread, for the tests of what shows plugins (the `test-support`
//! feature): the same handle and the same cycles over the same broker, turned by the test on its own
//! thread, so what is counted between two turns is only what the test did.

use std::time::Duration;

use geppio_fs::Disk;
use geppio_plugin_host::{Clock, PluginHost, PluginRuntime};

use super::cycle::{Cycle, Next};
use super::thread::{Seat, live};
use super::{Over, Plugins, Start, StartProblem};

/// The most cycles that [`ByHand::settle`] runs: a plugin that works without end fails its test.
const SETTLES: usize = 1_000;

/// The host of a [`Plugins`] handle, which does nothing until it is turned.
pub struct ByHand<R: PluginRuntime, D: Disk> {
    cycle: Cycle<R, D>,
    seat: Seat,
}

impl<R: PluginRuntime, D: Disk> ByHand<R, D> {
    /// Gives `plugins` a host over `start`, its plugins installed, disabled ones alone included.
    /// Refused while the one of before is not over.
    pub fn start(
        plugins: &Plugins,
        start: Start<D>,
        runtime: R,
        clock: Box<dyn Clock>,
    ) -> Result<ByHand<R, D>, StartProblem> {
        let mut run = plugins.inner.run();
        let (seat, wake, running) = plugins.seat(run.as_ref(), start.shown)?;
        *run = Some(running);
        // Its handle is as free as with a thread: the cycles below take none of its locks.
        drop(run);
        let numbers = seat.numbers.clone();
        let (mut cycle, installed) = Cycle::open(start, (wake, numbers), runtime, clock);
        seat.out.follow(cycle.lists());
        cycle.install(installed, &seat);
        Ok(ByHand { cycle, seat })
    }

    /// One cycle; whether it left something to do at once.
    pub fn turn(&mut self) -> bool {
        self.cycle.turn(None, &self.seat) == Next::Again
    }

    /// Cycles until there is nothing to do before something is due or comes.
    pub fn settle(&mut self) {
        let _ = self.rests();
    }

    /// The same, and how long the thread would sleep then if nothing came: `None` for however long
    /// it takes, no timer running.
    pub fn rests(&mut self) -> Option<Duration> {
        let mut turns = (0..SETTLES).map(|_| self.cycle.turn(None, &self.seat));
        let next = turns.find(|next| *next != Next::Again);
        match next.expect("the plugins always have work") {
            Next::After(left) => Some(left),
            Next::Again | Next::Wait => None,
        }
    }

    /// The host, to set it up by hand: what a screen would ask, a permission first of all.
    pub fn host(&mut self) -> &mut PluginHost<R, D> {
        self.cycle.host()
    }

    /// The host is over, as `over` says; the handle takes another start.
    pub fn end(self, over: Over) {
        let ByHand { mut cycle, seat } = self;
        live(&seat, move |seat| {
            seat.fate.ask();
            cycle.close(None, seat);
            over
        });
    }
}
