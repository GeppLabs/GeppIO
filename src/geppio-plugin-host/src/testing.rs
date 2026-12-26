//! An in-memory runtime for tests ([`MemoryRuntime`], with the `test-support` feature): each
//! plugin is a script a test writes in Rust, called with every host frame its instance
//! receives and writing the frames the instance sends in that turn ([`Guest`]), through the
//! host's bounded [`Frames`]. A script can misbehave on purpose: send frames the prelude never
//! would, report a computation past its budget or one that never ends, break its memory cap,
//! reply late or never, flood its turn, or panic. Time is the test's: a script reports how
//! long a turn computed and how long it waited for the processor, and [`ManualClock`] is set
//! by hand (the runtime moves it by what each turn took, when it is given one); nothing here
//! reads a clock of the system.
//!
//! It is set up before it is handed to the host, and read through `&self` afterwards (its
//! state is behind a `RefCell`), so a test never needs to reach it mutably while the host
//! holds its handles.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use geppio_plugin_api::protocol::{CallId, MethodCall, RequestId, ToGuest, ToHost};
use geppio_plugin_api::{Budgets, Json};

use crate::runtime::{Bound, Breach, Frames, Launch, PluginRuntime, Turn, TurnEnd};
use crate::time::{Clock, Monotonic, Now, Time};

/// What a plugin does with each host frame.
pub type Script = Box<dyn FnMut(&ToGuest, &mut Guest<'_>)>;

/// What a script leaves of a delivery for a turn of its own.
type Rest = Box<dyn FnOnce(&mut Guest<'_>)>;

/// One turn of a scripted instance: the frames it sends and how long it computes.
pub struct Guest<'a> {
    frames: &'a mut Frames,
    next: &'a mut u64,
    left: &'a mut VecDeque<Rest>,
    used_ms: u64,
    waited_ms: u64,
    breach: Option<Breach>,
    flooded: bool,
    budgets: Budgets,
}

impl Guest<'_> {
    /// Whether the turn was cut short: a breach, a turn past its budget in real time, or a
    /// flood. Its code runs no further, so nothing it sends after that is sent.
    fn interrupted(&self) -> bool {
        self.breach.is_some() || self.flooded || self.late()
    }

    /// Whether the turn ran past its deadline, which is real time: computing and waiting.
    fn late(&self) -> bool {
        self.used_ms.saturating_add(self.waited_ms) > self.budgets.event_ms()
    }

    /// Sends `frame` as the prelude writes it; one longer than a frame may be is refused to
    /// the instance, as the prelude's admission does, and never reaches the host.
    pub fn send(&mut self, frame: &ToHost) {
        self.raw(&frame.encode());
    }

    /// Sends the bytes of `text`.
    pub fn raw(&mut self, text: &str) {
        self.unchecked(text.as_bytes().to_vec());
    }

    /// Sends `bytes` without any of the prelude's own checks; the host's [`Frames`] still
    /// bounds them, and a turn that reaches its bound ends here.
    pub fn unchecked(&mut self, bytes: Vec<u8>) {
        if self.interrupted() {
            return;
        }
        if self.frames.push(bytes) == Err(Bound::Turn) {
            self.flooded = true;
        }
    }

    /// Sends a request with the instance's next id (`None`, sending nothing, past the last
    /// id a channel accepts).
    pub fn request(&mut self, call: MethodCall) -> Option<RequestId> {
        let id = RequestId::new(self.next.saturating_add(1))?;
        *self.next = id.get();
        self.send(&ToHost::Request {
            id,
            held: None,
            call,
        });
        Some(id)
    }

    /// Sends `started`.
    pub fn started(&mut self) {
        self.send(&ToHost::Started);
    }

    /// Answers the call `id` with `value`.
    pub fn reply(&mut self, id: CallId, value: Json) {
        self.send(&ToHost::Reply {
            id,
            outcome: Ok(value),
        });
    }

    /// Computes for `ms` more in this turn; past the budget of one delivery the runtime
    /// interrupts it there and ends the instance ([`Breach::Time`]).
    pub fn compute(&mut self, ms: u64) {
        self.used_ms = self.used_ms.saturating_add(ms);
    }

    /// Waits `ms` more for the processor in this turn, computing nothing (a busy machine, a
    /// sleep): it counts toward the deadline, which is real time, but not as computation.
    pub fn wait(&mut self, ms: u64) {
        self.waited_ms = self.waited_ms.saturating_add(ms);
    }

    /// Leaves `rest` of what it does: the turn ends saying there is more, and `rest` runs in a turn
    /// of its own once the host goes on with this one, or else with the next frame.
    pub fn leave(&mut self, rest: impl FnOnce(&mut Guest<'_>) + 'static) {
        self.left.push_back(Box::new(rest));
    }

    /// Breaks a budget only the runtime holds, or traps: the turn ends with it there.
    pub fn breach(&mut self, breach: Breach) {
        self.breach = Some(breach);
    }

    /// The instance's budgets, as its runtime holds them.
    pub fn budgets(&self) -> Budgets {
        self.budgets
    }
}

/// A script that sends `started` when its instance starts and does nothing else.
pub fn quiet() -> Script {
    starting(|_, _| {})
}

/// A script that sends `started` when its instance starts, then gives every other frame to
/// `then`.
pub fn starting(mut then: impl FnMut(&ToGuest, &mut Guest<'_>) + 'static) -> Script {
    Box::new(move |frame, guest| match frame {
        ToGuest::Init(_) => guest.started(),
        other => then(other, guest),
    })
}

/// A scripted instance.
pub struct MemoryInstance {
    plugin: String,
    script: Script,
    next: u64,
    left: VecDeque<Rest>,
    budgets: Budgets,
}

/// The in-memory runtime (see the module documentation).
#[derive(Default)]
pub struct MemoryRuntime {
    clock: Option<ManualClock>,
    scripts: RefCell<BTreeMap<String, Box<dyn Fn() -> Script>>>,
    refused: RefCell<BTreeSet<String>>,
    received: RefCell<Vec<(String, ToGuest)>>,
    starts: Cell<usize>,
    stops: Cell<usize>,
    walls: RefCell<Vec<Time>>,
    start_costs: RefCell<BTreeMap<String, u64>>,
}

impl std::fmt::Debug for MemoryRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryRuntime")
            .field("starts", &self.starts.get())
            .field("stops", &self.stops.get())
            .finish_non_exhaustive()
    }
}

impl MemoryRuntime {
    /// A runtime whose plugins are all [`quiet`].
    pub fn new() -> MemoryRuntime {
        MemoryRuntime::default()
    }

    /// A runtime that moves `clock` by what each turn took: as far as the turn ran in real
    /// time (at most its budget, where it is interrupted), and its processor time by what it
    /// computed within that.
    pub fn with_clock(clock: ManualClock) -> MemoryRuntime {
        MemoryRuntime {
            clock: Some(clock),
            ..MemoryRuntime::default()
        }
    }

    /// Starting an instance of `plugin` computes `ms` (moving the clock, when it has one).
    pub fn start_cost(&self, plugin: &str, ms: u64) {
        self.start_costs.borrow_mut().insert(plugin.to_owned(), ms);
    }

    /// The time of day each delivery was given, and each turn that went on with one, in order.
    pub fn walls(&self) -> Vec<Time> {
        self.walls.borrow().clone()
    }

    /// Every instance of the plugin with the id `plugin` started from now runs a script
    /// `make` makes.
    pub fn script(&self, plugin: &str, make: impl Fn() -> Script + 'static) {
        self.scripts
            .borrow_mut()
            .insert(plugin.to_owned(), Box::new(make));
    }

    /// Instances of `plugin` fail to start (a trap).
    pub fn refuse(&self, plugin: &str) {
        self.refused.borrow_mut().insert(plugin.to_owned());
    }

    /// Takes the frames delivered so far, with the id of the plugin each went to, in order.
    pub fn take_received(&self) -> Vec<(String, ToGuest)> {
        std::mem::take(&mut *self.received.borrow_mut())
    }

    /// How many instances started.
    pub fn starts(&self) -> usize {
        self.starts.get()
    }

    /// How many instances were stopped.
    pub fn stops(&self) -> usize {
        self.stops.get()
    }

    /// One turn of `instance`, in which it does what `run` does with its script.
    fn turn(
        &self,
        instance: &mut MemoryInstance,
        run: impl FnOnce(&mut Script, &mut Guest<'_>),
    ) -> Turn {
        let mut frames = Frames::new();
        let mut guest = Guest {
            frames: &mut frames,
            next: &mut instance.next,
            left: &mut instance.left,
            used_ms: 0,
            waited_ms: 0,
            breach: None,
            flooded: false,
            budgets: instance.budgets,
        };
        run(&mut instance.script, &mut guest);
        let (used_ms, late, breach) = (guest.used_ms, guest.late(), guest.breach);
        let budget = instance.budgets.event_ms();
        if let Some(clock) = &self.clock {
            let elapsed = used_ms.saturating_add(guest.waited_ms).min(budget);
            clock.pass(elapsed, used_ms.min(elapsed));
        }
        let used_us = used_ms.saturating_mul(1_000);
        let end = match breach {
            Some(breach) => TurnEnd::Breach(breach),
            None if late => TurnEnd::Breach(Breach::Time),
            None if !instance.left.is_empty() => TurnEnd::More { used_us },
            None => TurnEnd::Settled { used_us },
        };
        Turn::new(frames, end)
    }
}

impl PluginRuntime for MemoryRuntime {
    type Instance = MemoryInstance;

    fn start(&mut self, launch: Launch<'_>, _wall: Time) -> Result<MemoryInstance, Breach> {
        let plugin = launch.manifest.id().as_str().to_owned();
        if self.refused.borrow().contains(&plugin) {
            return Err(Breach::Trap);
        }
        self.starts.set(self.starts.get().saturating_add(1));
        let cost = self.start_costs.borrow().get(&plugin).copied().unwrap_or(0);
        if let Some(clock) = &self.clock {
            clock.pass(cost, cost);
        }
        let script = self
            .scripts
            .borrow()
            .get(&plugin)
            .map_or_else(quiet, |make| make());
        Ok(MemoryInstance {
            plugin,
            script,
            next: 0,
            left: VecDeque::new(),
            budgets: launch.budgets,
        })
    }

    fn deliver(&mut self, instance: &mut MemoryInstance, frame: &[u8], wall: Time) -> Turn {
        self.walls.borrow_mut().push(wall);
        let Ok(decoded) = ToGuest::decode(frame) else {
            return Turn::new(Frames::new(), TurnEnd::Breach(Breach::Trap));
        };
        self.received
            .borrow_mut()
            .push((instance.plugin.clone(), decoded.clone()));
        let left = std::mem::take(&mut instance.left);
        self.turn(instance, |script, guest| {
            script(&decoded, guest);
            for rest in left {
                rest(guest);
            }
        })
    }

    fn go_on(&mut self, instance: &mut MemoryInstance, wall: Time) -> Turn {
        self.walls.borrow_mut().push(wall);
        let rest = instance.left.pop_front();
        self.turn(instance, |_, guest| {
            if let Some(rest) = rest {
                rest(guest);
            }
        })
    }

    fn stop(&mut self, _instance: MemoryInstance) {
        self.stops.set(self.stops.get().saturating_add(1));
    }
}

/// Both clocks and the thread's processor time, set by hand; its clones share them. The
/// processor time is unknown (`None`) until [`ManualClock::track_processor`].
#[derive(Clone, Debug, Default)]
pub struct ManualClock {
    state: Arc<ClockState>,
}

#[derive(Debug, Default)]
struct ClockState {
    monotonic_ms: AtomicU64,
    wall_ms: AtomicU64,
    processor_ms: AtomicU64,
    processor_known: AtomicBool,
}

impl ManualClock {
    /// A clock that reads `now`.
    pub fn new(now: Now) -> ManualClock {
        let clock = ManualClock::default();
        clock.set(now);
        clock
    }

    /// Both clocks read `now` from here on. The host never lets the monotonic clock go back.
    pub fn set(&self, now: Now) {
        let state = &self.state;
        state
            .monotonic_ms
            .store(now.monotonic.millis(), Ordering::SeqCst);
        state.wall_ms.store(now.wall.millis(), Ordering::SeqCst);
    }

    /// What it reads.
    pub fn now(&self) -> Now {
        let state = &self.state;
        Now {
            monotonic: Monotonic::from_millis(state.monotonic_ms.load(Ordering::SeqCst)),
            wall: Time::from_millis(state.wall_ms.load(Ordering::SeqCst)),
        }
    }

    /// The wall clock jumps to `wall` (set forward or back); the monotonic one does not move.
    pub fn set_wall(&self, wall: Time) {
        self.state.wall_ms.store(wall.millis(), Ordering::SeqCst);
    }

    /// Both clocks move `ms` on, and the thread computes `computed_ms` of them.
    pub fn pass(&self, ms: u64, computed_ms: u64) {
        let state = &self.state;
        state.monotonic_ms.fetch_add(ms, Ordering::SeqCst);
        state.wall_ms.fetch_add(ms, Ordering::SeqCst);
        state.processor_ms.fetch_add(computed_ms, Ordering::SeqCst);
    }

    /// The thread's processor time is known from here on, starting from what it counted.
    pub fn track_processor(&self) {
        self.state.processor_known.store(true, Ordering::SeqCst);
    }

    /// The clock as the host takes it.
    pub fn boxed(&self) -> Box<dyn Clock> {
        Box::new(self.clone())
    }
}

impl Clock for ManualClock {
    fn monotonic_us(&self) -> u64 {
        self.state
            .monotonic_ms
            .load(Ordering::SeqCst)
            .saturating_mul(1_000)
    }

    fn wall_ms(&self) -> u64 {
        self.state.wall_ms.load(Ordering::SeqCst)
    }

    fn thread_us(&self) -> Option<u64> {
        let state = &self.state;
        state.processor_known.load(Ordering::SeqCst).then(|| {
            state
                .processor_ms
                .load(Ordering::SeqCst)
                .saturating_mul(1_000)
        })
    }
}

/// How often a [`Counted`] runtime was asked to start, deliver and stop; shared, so it can be
/// read after the host is gone.
#[derive(Debug, Default)]
pub struct Counts {
    starts: AtomicU64,
    deliveries: AtomicU64,
    stops: AtomicU64,
}

impl Counts {
    /// How many starts.
    pub fn starts(&self) -> u64 {
        self.starts.load(Ordering::SeqCst)
    }

    /// How many deliveries, the turns that went on with one included.
    pub fn deliveries(&self) -> u64 {
        self.deliveries.load(Ordering::SeqCst)
    }

    /// How many stops.
    pub fn stops(&self) -> u64 {
        self.stops.load(Ordering::SeqCst)
    }

    /// The calls that run plugin code: starts and deliveries.
    pub fn runs(&self) -> u64 {
        self.starts().saturating_add(self.deliveries())
    }
}

/// A runtime around another that counts what the host asks of it ([`Counts`]).
#[derive(Debug)]
pub struct Counted<R> {
    inner: R,
    counts: Arc<Counts>,
}

impl<R> Counted<R> {
    /// `inner`, counted.
    pub fn new(inner: R) -> Counted<R> {
        Counted {
            inner,
            counts: Arc::default(),
        }
    }

    /// The counts, shared.
    pub fn counts(&self) -> Arc<Counts> {
        Arc::clone(&self.counts)
    }

    /// The runtime it counts.
    pub fn inner(&self) -> &R {
        &self.inner
    }
}

impl<R: PluginRuntime> PluginRuntime for Counted<R> {
    type Instance = R::Instance;

    fn start(&mut self, launch: Launch<'_>, wall: Time) -> Result<R::Instance, Breach> {
        self.counts.starts.fetch_add(1, Ordering::SeqCst);
        self.inner.start(launch, wall)
    }

    fn deliver(&mut self, instance: &mut R::Instance, frame: &[u8], wall: Time) -> Turn {
        self.counts.deliveries.fetch_add(1, Ordering::SeqCst);
        self.inner.deliver(instance, frame, wall)
    }

    fn go_on(&mut self, instance: &mut R::Instance, wall: Time) -> Turn {
        self.counts.deliveries.fetch_add(1, Ordering::SeqCst);
        self.inner.go_on(instance, wall)
    }

    fn stop(&mut self, instance: R::Instance) {
        self.counts.stops.fetch_add(1, Ordering::SeqCst);
        self.inner.stop(instance);
    }
}
