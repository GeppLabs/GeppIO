//! An in-memory runtime for tests ([`MemoryRuntime`], with the `test-support` feature): each
//! plugin is a script a test writes in Rust, called with every host frame its instance
//! receives and writing the frames the instance sends in that turn ([`Guest`]), through the
//! host's bounded [`Frames`]. A script can misbehave on purpose: send frames the prelude never
//! would, report a computation past its budget or one that never ends, break its memory cap,
//! reply late or never, flood its turn, or panic. Time is the test's: a script reports how
//! long a turn computed; nothing here reads a clock.
//!
//! It is set up before it is handed to the host, and read through `&self` afterwards (its
//! state is behind a `RefCell`), so a test never needs to reach it mutably while the host
//! holds its handles.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use geppio_plugin_api::protocol::{CallId, MethodCall, RequestId, ToGuest, ToHost};
use geppio_plugin_api::{Budgets, Json};

use crate::runtime::{Bound, Breach, Frames, Launch, PluginRuntime, Turn, TurnEnd};

/// What a plugin does with each host frame.
pub type Script = Box<dyn FnMut(&ToGuest, &mut Guest<'_>)>;

/// One turn of a scripted instance: the frames it sends and how long it computes.
pub struct Guest<'a> {
    frames: &'a mut Frames,
    next: &'a mut u64,
    used_ms: u64,
    breach: Option<Breach>,
    flooded: bool,
    budgets: Budgets,
}

impl Guest<'_> {
    /// Whether the turn was cut short: a breach, a computation past its budget, or a flood.
    /// Its code runs no further, so nothing it sends after that is sent.
    fn interrupted(&self) -> bool {
        self.breach.is_some() || self.flooded || self.used_ms > self.budgets.event_ms()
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
        self.send(&ToHost::Request { id, call });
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
    budgets: Budgets,
}

/// The in-memory runtime (see the module documentation).
#[derive(Default)]
pub struct MemoryRuntime {
    scripts: RefCell<BTreeMap<String, Box<dyn Fn() -> Script>>>,
    refused: RefCell<BTreeSet<String>>,
    received: RefCell<Vec<(String, ToGuest)>>,
    starts: Cell<usize>,
    stops: Cell<usize>,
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
}

impl PluginRuntime for MemoryRuntime {
    type Instance = MemoryInstance;

    fn start(&mut self, launch: Launch<'_>) -> Result<MemoryInstance, Breach> {
        let plugin = launch.manifest.id().as_str().to_owned();
        if self.refused.borrow().contains(&plugin) {
            return Err(Breach::Trap);
        }
        self.starts.set(self.starts.get().saturating_add(1));
        let script = self
            .scripts
            .borrow()
            .get(&plugin)
            .map_or_else(quiet, |make| make());
        Ok(MemoryInstance {
            plugin,
            script,
            next: 0,
            budgets: launch.budgets,
        })
    }

    fn deliver(&mut self, instance: &mut MemoryInstance, frame: &[u8]) -> Turn {
        let Ok(decoded) = ToGuest::decode(frame) else {
            return Turn::new(Frames::new(), TurnEnd::Breach(Breach::Trap));
        };
        self.received
            .borrow_mut()
            .push((instance.plugin.clone(), decoded.clone()));
        let mut frames = Frames::new();
        let mut guest = Guest {
            frames: &mut frames,
            next: &mut instance.next,
            used_ms: 0,
            breach: None,
            flooded: false,
            budgets: instance.budgets,
        };
        (instance.script)(&decoded, &mut guest);
        let (used_ms, breach) = (guest.used_ms, guest.breach);
        let end = match breach {
            Some(breach) => TurnEnd::Breach(breach),
            None if used_ms > instance.budgets.event_ms() => TurnEnd::Breach(Breach::Time),
            None => TurnEnd::Settled { used_ms },
        };
        Turn::new(frames, end)
    }

    fn stop(&mut self, _instance: MemoryInstance) {
        self.stops.set(self.stops.get().saturating_add(1));
    }
}
