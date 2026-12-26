//! [`PluginHost`]: the broker and a runtime, driven together, with the clocks the code that
//! embeds it injects ([`Clock`]). It is the only code that moves frames between them: it holds
//! the binding between each instance the broker created and the runtime's handle for it, starts
//! a runtime instance for each instance the broker started, delivers each frame the broker has
//! for an instance to that instance's handle and dispatches the frames the turn returned as
//! that instance's, in order, before anything else, and stops the handle of each instance the
//! broker ended. The runtime never names an instance, so it cannot speak for another one; the
//! code that embeds the host reaches the broker's frames only through this driver, and can
//! replace neither the broker nor the runtime under the handles it holds ([`Control`] is the
//! host's API without that).
//!
//! **Plugin code runs only in [`PluginHost::pump`].** Every other method (the tick, start-up,
//! every change through [`Control`]) only decides and queues: an instance it starts or a frame
//! it queues runs at the next pump, and a handle it ends is stopped there. A pump is bounded:
//! it returns once the monotonic clock passed its deadline, and gives each plugin at most
//! [`PUMP_TURNS`] turns (a start counts as one), at most [`PER_ROUND`] in a row, leaving what
//! remains for the next pump ([`Pumped::More`]); the code that embeds the host reads the
//! messages that came before it pumps again, and never loops on a pump. Instances take turns: each
//! round, and each pump, begins after the instance served last, so one with endless work keeps
//! no other waiting. A turn that left some of its delivery ([`TurnEnd::More`]) ends the row, so the
//! others have a turn before it goes on. No turn begins after the deadline, so a pump ends at most
//! one turn's budget past it, and what the broker then takes to act on that turn's frames. The time
//! of day every instance sees is read once per pump and frozen through it, so the time of day tells
//! no plugin how long the others' turns took between its own; the broker schedules by the monotonic
//! clock as it is at each step.
//!
//! **The host measures each start and turn** on the monotonic clock and the thread's processor
//! time, and hands the broker that measure with the turn: the broker charges the larger of it
//! and what the runtime reported to the installation's time share, and tells a time breach the
//! plugin computed from one the machine caused (`broker/turns.rs`). What the broker takes to make
//! the frame, and then to read the turn's frames and act on them, it measures too and charges to
//! the same share: a plugin pays for the work it gives the host.
//!
//! A runtime that panics, whatever it was asked, is a trap for the instance it was
//! running: that handle is discarded, the instance ends (a failure), and the host goes on.
//! Dropping the host stops every handle it still holds and hands what changed in plugins' own
//! data to be kept.
//!
//! **Threads.** The host is driven from one thread, the one its runtime may run code on (the
//! engine's rules: enough stack, never a guest call from inside an import, no fibers); the
//! code that embeds it talks to that thread by messages and never waits on it from the
//! interface's thread (`docs/architecture/plugins.md`).

use std::collections::BTreeMap;
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use geppio_fs::Disk;
use geppio_plugin_api::protocol::UiEvent;
use geppio_plugin_api::{Locale, Manifest, SurfaceName, Texts};

use crate::authority::{Policy, Trust};
use crate::broker::{
    Act, Broker, DataChoice, Due, Edition, Give, InstanceId, InterfaceChange, Measure, Next,
    Placement, Saved,
};
use crate::error::HostError;
use crate::grant::Subject;
use crate::identity::{Installation, InstallationId};
use crate::runtime::{Breach, Frames, PluginRuntime, Turn, TurnEnd};
use crate::time::{Clock, Monotonic, Now, Time};

/// The turns one plugin gets in one pump at most, its instance's start included.
pub const PUMP_TURNS: usize = 64;
/// The deliveries one instance gets in a row before the next instance's turn.
pub const PER_ROUND: usize = 16;

/// How a pump ended. The code that embeds the host reads the messages that came before it pumps
/// again, and never loops on a pump.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pumped {
    /// Nothing that could run now is left.
    Done,
    /// Its deadline passed, or a plugin used its turns, while work was left: the next pump
    /// goes on with it.
    More,
}

/// The broker and a runtime (see the module documentation).
pub struct PluginHost<R: PluginRuntime, D: Disk> {
    broker: Broker<D>,
    runtime: R,
    bound: BTreeMap<InstanceId, R::Instance>,
    clock: Box<dyn Clock>,
    /// The latest monotonic reading, in µs: a reading never goes back below it.
    monotonic_us: u64,
    /// The instance that had the last turn: the next round, and the next pump, begin after
    /// it.
    last_served: Option<InstanceId>,
}

impl<R: PluginRuntime, D: Disk> std::fmt::Debug for PluginHost<R, D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost")
            .field("running", &self.bound.len())
            .finish_non_exhaustive()
    }
}

/// Drops `handle`, a panic in its drop included.
fn discard<T>(handle: T) {
    let _ = catch_unwind(AssertUnwindSafe(move || drop(handle)));
}

/// A reading of the monotonic clock and of the thread's processor time, in µs.
#[derive(Clone, Copy, Debug)]
struct Mark {
    monotonic_us: u64,
    processor_us: Option<u64>,
}

impl<R: PluginRuntime, D: Disk> PluginHost<R, D> {
    /// The broker driven with `runtime`, on `clock`.
    pub fn new(broker: Broker<D>, runtime: R, clock: Box<dyn Clock>) -> PluginHost<R, D> {
        PluginHost {
            broker,
            runtime,
            bound: BTreeMap::new(),
            clock,
            monotonic_us: 0,
            last_served: None,
        }
    }

    /// The broker, for the host's screens.
    pub fn broker(&self) -> &Broker<D> {
        &self.broker
    }

    /// The host's API on the broker (installing, granting, the person's controls), at the
    /// moment this reads; a change that ends an instance stops its runtime handle at the next
    /// [`PluginHost::pump`].
    pub fn control(&mut self) -> Control<'_, D> {
        let now = self.now();
        Control {
            broker: &mut self.broker,
            now,
        }
    }

    /// The broker itself, for the crate's tests.
    #[cfg(test)]
    pub(crate) fn broker_mut(&mut self) -> &mut Broker<D> {
        &mut self.broker
    }

    /// The runtime. It is set up before it is handed to the host, and never replaced under
    /// the handles the host holds.
    pub fn runtime(&self) -> &R {
        &self.runtime
    }

    /// Both clocks, read now; the monotonic one never goes back.
    pub fn now(&mut self) -> Now {
        let monotonic = self.monotonic_us() / 1_000;
        Now {
            monotonic: Monotonic::from_millis(monotonic),
            wall: Time::from_millis(self.clock.wall_ms()),
        }
    }

    /// The monotonic clock in µs, never below an earlier reading.
    fn monotonic_us(&mut self) -> u64 {
        self.monotonic_us = self.monotonic_us.max(self.clock.monotonic_us());
        self.monotonic_us
    }

    fn mark(&mut self) -> Mark {
        Mark {
            monotonic_us: self.monotonic_us(),
            processor_us: self.clock.thread_us(),
        }
    }

    /// What passed since `start`.
    fn measure(&mut self, start: Mark) -> Measure {
        let end = self.mark();
        Measure {
            elapsed_us: end.monotonic_us.saturating_sub(start.monotonic_us),
            processor_us: start
                .processor_us
                .zip(end.processor_us)
                .map(|(before, after)| after.saturating_sub(before)),
        }
    }

    /// Starts every plugin whose manifest asks to start with the host; they run at the next
    /// pump.
    pub fn start_up(&mut self) {
        let now = self.now();
        self.broker.start_up(now);
    }

    /// The host's tick ([`Broker::tick`]); what it queues runs at the next pump.
    pub fn tick(&mut self) -> Saved {
        let now = self.now();
        self.broker.tick(now)
    }

    /// When the host has something to do again if nothing reaches it before: the thread that
    /// drives it sleeps until then instead of asking. A message, or a write that failed
    /// ([`Wake`](crate::Wake)), may make it earlier.
    pub fn next_due(&mut self) -> Due {
        let now = self.now();
        // The handle of an instance the broker ended is stopped by the next pump.
        if self.bound.keys().any(|id| !self.broker.is_live(*id)) {
            return Due::Now;
        }
        self.broker.next_due(now)
    }

    /// Runs what waits for the instances until nothing does, `budget_ms` passed on the
    /// monotonic clock, or every plugin with work used its [`PUMP_TURNS`] (see the module
    /// documentation); a budget of 0 runs nothing. The time of day plugins see is read once,
    /// as the pump begins; the broker is given the monotonic clock as it is at each step, so
    /// the deadlines and idle times set during the pump count from when they were set.
    pub fn pump(&mut self, budget_ms: u64) -> Pumped {
        let wall = self.now().wall;
        let deadline = self
            .monotonic_us()
            .saturating_add(budget_ms.saturating_mul(1_000));
        let mut turns: BTreeMap<InstallationId, usize> = BTreeMap::new();
        let mut cut = false;
        'rounds: loop {
            self.reap();
            let mut progressed = false;
            let mut live = self.broker.live();
            if let Some(last) = self.last_served {
                let after = live.partition_point(|id| *id <= last);
                live.rotate_left(after);
            }
            for id in live {
                let Some(installation) = self.broker.installation_of(id) else {
                    continue;
                };
                for _ in 0..PER_ROUND {
                    let used = turns.entry(installation).or_default();
                    if *used >= PUMP_TURNS {
                        cut = true;
                        break;
                    }
                    if self.monotonic_us() >= deadline {
                        cut = true;
                        break 'rounds;
                    }
                    let now = self.moment(wall);
                    let since = self.monotonic_us;
                    if !self.bound.contains_key(&id) {
                        // A start is computation too: it waits for the time share.
                        if self.broker.throttled(id, now) {
                            break;
                        }
                        *used += 1;
                        progressed = true;
                        self.last_served = Some(id);
                        if !self.bind(id, wall) {
                            // A start that failed ended the instance: its callers have answers.
                            break;
                        }
                        continue;
                    }
                    let Some(next) = self.broker.next_turn(id, now) else {
                        break;
                    };
                    *used += 1;
                    progressed = true;
                    self.last_served = Some(id);
                    if !self.turn(id, &next, since, wall) || self.broker.unfinished(id) {
                        break;
                    }
                }
            }
            if !progressed {
                break;
            }
        }
        self.reap();
        let now = self.moment(wall);
        if cut && self.work_left(now) {
            Pumped::More
        } else {
            Pumped::Done
        }
    }

    /// The monotonic clock now, with the pump's time of day.
    fn moment(&mut self, wall: Time) -> Now {
        Now {
            monotonic: Monotonic::from_millis(self.monotonic_us() / 1_000),
            wall,
        }
    }

    /// Whether any instance has something it could take now: a start, or a frame.
    fn work_left(&self, now: Now) -> bool {
        self.broker.live().into_iter().any(|id| {
            !self.broker.throttled(id, now)
                && (!self.bound.contains_key(&id) || self.broker.has_work(id))
        })
    }

    /// Gives `next`, which the broker was asked for at `since` (in µs), to `id`'s handle and hands
    /// the turn to the broker with the host's measure of it; whether the instance goes on.
    /// Its plugin is charged for all that passes from `since` until the broker acted on the turn.
    /// A panic of the runtime is a trap.
    fn turn(&mut self, id: InstanceId, next: &Next, since: u64, wall: Time) -> bool {
        let start = self.mark();
        let Some(handle) = self.bound.get_mut(&id) else {
            return false;
        };
        let runtime = &mut self.runtime;
        let run = AssertUnwindSafe(|| match next {
            Next::Frame(frame) => runtime.deliver(handle, frame, wall),
            Next::GoOn => runtime.go_on(handle, wall),
        });
        let (turn, panicked) = match catch_unwind(run) {
            Ok(turn) => (turn, false),
            Err(_) => (
                Turn::new(Frames::new(), TurnEnd::Breach(Breach::Trap)),
                true,
            ),
        };
        let measure = self.measure(start);
        let now = self.moment(wall);
        let installation = self.broker.installation_of(id);
        let goes_on = self.broker.turn(id, turn, measure, now);
        if let Some(installation) = installation {
            let now = self.moment(wall);
            // The broker charged the turn itself.
            let took = self.monotonic_us.saturating_sub(since);
            let took = took.saturating_sub(measure.elapsed_us);
            self.broker.charge_installation(installation, took, now);
        }
        if goes_on {
            return true;
        }
        if let Some(handle) = self.bound.remove(&id) {
            if panicked {
                discard(handle);
            } else {
                self.stop(handle);
            }
        }
        false
    }

    /// Starts a runtime instance for `id`, measured; whether it has one.
    fn bind(&mut self, id: InstanceId, wall: Time) -> bool {
        let start = self.mark();
        let Some(launch) = self.broker.launch(id) else {
            // A live instance's plugin is installed (uninstalling ends the instance first). One
            // without would never start: it ends, as a trap.
            let now = self.moment(wall);
            self.broker
                .start_failed(id, Breach::Trap, Measure::default(), now);
            return false;
        };
        let runtime = &mut self.runtime;
        let started = catch_unwind(AssertUnwindSafe(|| runtime.start(launch, wall)))
            .unwrap_or(Err(Breach::Trap));
        let measure = self.measure(start);
        let now = self.moment(wall);
        match started {
            Ok(handle) => {
                self.bound.insert(id, handle);
                self.broker.started(id, measure, now);
                true
            }
            Err(breach) => {
                self.broker.start_failed(id, breach, measure, now);
                false
            }
        }
    }

    /// Stops `handle`; a panic of the runtime discards it.
    fn stop(&mut self, handle: R::Instance) {
        let runtime = &mut self.runtime;
        let _ = catch_unwind(AssertUnwindSafe(|| runtime.stop(handle)));
    }

    /// Stops the runtime handle of every instance the broker ended.
    fn reap(&mut self) {
        let gone: Vec<InstanceId> = self
            .bound
            .keys()
            .filter(|id| !self.broker.is_live(**id))
            .copied()
            .collect();
        for id in gone {
            if let Some(handle) = self.bound.remove(&id) {
                self.stop(handle);
            }
        }
    }
}

impl<R: PluginRuntime, D: Disk> Drop for PluginHost<R, D> {
    /// Stops every handle the host still holds, then hands what changed in plugins' own data
    /// to be kept (the application flushes the writer after).
    fn drop(&mut self) {
        for (_, handle) in std::mem::take(&mut self.bound) {
            self.stop(handle);
        }
        self.broker.flush_data();
    }
}

/// The host's API on the broker of a [`PluginHost`]: every change [`Broker`] offers, at the
/// moment [`PluginHost::control`] read, and what it shows through `Deref`, but never the broker
/// itself, so it cannot be replaced under the runtime's handles.
#[derive(Debug)]
pub struct Control<'a, D: Disk> {
    broker: &'a mut Broker<D>,
    now: Now,
}

impl<D: Disk> Deref for Control<'_, D> {
    type Target = Broker<D>;

    fn deref(&self) -> &Broker<D> {
        self.broker
    }
}

impl<D: Disk> Control<'_, D> {
    /// The host is about to go: queues what of the grants is not on disk, whatever delay a save
    /// that failed waits for, and from here on no change waits for the disk. Whoever ends the
    /// host flushes the writer after.
    pub fn leave(&mut self) -> Saved {
        self.broker.leave()
    }

    /// [`Broker::settle`].
    pub fn settle(&mut self) -> Saved {
        self.broker.settle(self.now)
    }

    /// [`Broker::install`].
    pub fn install(
        &mut self,
        installation: Installation,
        manifest: Manifest,
        code: impl Into<Arc<[u8]>>,
    ) -> Result<Saved, HostError> {
        self.broker.install(installation, manifest, code, self.now)
    }

    /// [`Broker::install_new`].
    pub fn install_new(
        &mut self,
        installation: Installation,
        manifest: Manifest,
        code: impl Into<Arc<[u8]>>,
    ) -> Result<Saved, HostError> {
        self.broker
            .install_new(installation, manifest, code, self.now)
    }

    /// [`Broker::update`].
    pub fn update(
        &mut self,
        installation: InstallationId,
        after: Installation,
        manifest: Manifest,
        code: impl Into<Arc<[u8]>>,
    ) -> Result<Saved, HostError> {
        self.broker
            .update(installation, after, manifest, code, self.now)
    }

    /// [`Broker::uninstall`].
    pub fn uninstall(
        &mut self,
        installation: InstallationId,
        data: DataChoice,
    ) -> Result<Saved, HostError> {
        self.broker.uninstall(installation, data, self.now)
    }

    /// [`Broker::give`].
    pub fn give(&mut self, holder: InstallationId, give: Give) -> Result<Saved, HostError> {
        self.broker.give(holder, give, self.now)
    }

    /// [`Broker::revoke`].
    pub fn revoke(
        &mut self,
        holder: InstallationId,
        subject: &Subject,
    ) -> Result<Saved, HostError> {
        self.broker.revoke(holder, subject, self.now)
    }

    /// [`Broker::confirm`].
    pub fn confirm(
        &mut self,
        holder: InstallationId,
        subject: &Subject,
    ) -> Result<Saved, HostError> {
        self.broker.confirm(holder, subject, self.now)
    }

    /// [`Broker::decline`].
    pub fn decline(
        &mut self,
        holder: InstallationId,
        subject: &Subject,
    ) -> Result<Saved, HostError> {
        self.broker.decline(holder, subject, self.now)
    }

    /// [`Broker::set_advanced`].
    pub fn set_advanced(&mut self, holder: InstallationId, on: bool) -> Result<Saved, HostError> {
        self.broker.set_advanced(holder, on, self.now)
    }

    /// [`Broker::set_policy`].
    pub fn set_policy(&mut self, policy: Policy) {
        self.broker.set_policy(policy, self.now);
    }

    /// [`Broker::set_trust`].
    pub fn set_trust(&mut self, trust: Trust) {
        self.broker.set_trust(trust, self.now);
    }

    /// [`Broker::stop`].
    pub fn stop(&mut self, installation: InstallationId) -> Result<(), HostError> {
        self.broker.stop(installation, self.now)
    }

    /// [`Broker::pause`].
    pub fn pause(&mut self, installation: InstallationId) -> Result<(), HostError> {
        self.broker.pause(installation, self.now)
    }

    /// [`Broker::disable`].
    pub fn disable(&mut self, installation: InstallationId) -> Result<(), HostError> {
        self.broker.disable(installation, self.now)
    }

    /// [`Broker::resume`].
    pub fn resume(&mut self, installation: InstallationId) -> Result<(), HostError> {
        self.broker.resume(installation)
    }

    /// [`Broker::data_problems`].
    pub fn data_problems(&mut self) -> Vec<crate::StoreProblem> {
        self.broker.data_problems()
    }

    /// [`Broker::set_texts`].
    pub fn set_texts(
        &mut self,
        installation: InstallationId,
        edition: Edition,
        texts: Arc<Texts>,
    ) -> Result<(), HostError> {
        self.broker.set_texts(installation, edition, texts)
    }

    /// [`Broker::set_locale`].
    pub fn set_locale(&mut self, locale: Locale) {
        self.broker.set_locale(locale);
    }

    /// [`Broker::place`].
    pub fn place(
        &mut self,
        installation: InstallationId,
        surface: &SurfaceName,
        placement: Placement,
    ) -> Result<(), HostError> {
        self.broker
            .place(installation, surface, placement, self.now)
    }

    /// [`Broker::happened`].
    pub fn happened(&mut self, installation: InstallationId, event: UiEvent, act: Act) {
        self.broker.happened(installation, event, act, self.now);
    }

    /// [`Broker::interface_changes`].
    pub fn interface_changes(&mut self) -> Vec<InterfaceChange> {
        self.broker.interface_changes(self.now)
    }
}
