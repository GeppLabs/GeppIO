//! [`EngineRuntime`]: the broker's runtime seam (`PluginRuntime`) over the engine. Each plugin
//! instance is one instance of the engine module in a store of its own:
//!
//! - **start** compiles the launch's code to bytecode (through the cache, keyed by the pinned
//!   module and the source's SHA-256), instantiates the module with the launch's memory
//!   budget as its cap and sets up the prelude, all within one event-time budget in real time;
//!   a failure is a breach, a source that does not compile a trap (a failed start);
//! - **deliver** hands the prelude one host frame and runs it, the microtasks it leads to and,
//!   after the first frame (`init`), the plugin's module, with the launch's event-time budget
//!   as a deadline in real time; the frames the instance sent go to the host's bounded
//!   [`Frames`], and the turn reports the time it took. Past the deadline it is a time breach,
//!   a refused memory growth a memory breach whatever the code did about it, any other trap or
//!   failure a trap, and the instance is disposed;
//! - **go on** runs what a turn left, with a deadline of its own: the module ends a turn between
//!   two jobs once the answers it wrote weigh so much (`TURN_ANSWERS` there), so that those of
//!   all the calls an instance may have come within the time budget on a slower computer too;
//! - **stop** drops the instance's store.
//!
//! The only time the code sees is the time of day the host passes with each start and
//! delivery (its pump's, in whole milliseconds). Nothing is shared between instances but the
//! module's code; between turns nothing waits but the jobs one left. The runtime runs code only on
//! a thread with [`REQUIRED_STACK`](crate::REQUIRED_STACK) left: on another it refuses (a trap),
//! never overflows.

use std::sync::Arc;
use std::time::Instant;

use geppio_platform::engine::MODULE_SHA256;
use geppio_plugin_api::limits;
use geppio_plugin_host::{Breach, Frames, Launch, PluginRuntime, Time, Turn, TurnEnd};

use crate::bytecode::{Bytecode, Cache};
use crate::engine::{CompileError, Engine, Limits, left, stack_enough};
use crate::instance::{Failure, Instance, Mode};

/// The runtime (see the module documentation).
pub struct EngineRuntime {
    engine: Arc<Engine>,
    cache: Cache,
}

impl std::fmt::Debug for EngineRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineRuntime").finish_non_exhaustive()
    }
}

/// One running plugin instance of an [`EngineRuntime`]. After a breach it holds nothing.
pub struct EngineInstance {
    instance: Option<Instance>,
    module: Option<Arc<Bytecode>>,
    event_ms: u64,
}

impl std::fmt::Debug for EngineInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineInstance")
            .field("live", &self.instance.is_some())
            .finish_non_exhaustive()
    }
}

impl EngineInstance {
    /// The size of its linear memory, while it lives.
    pub fn memory_bytes(&self) -> Option<usize> {
        self.instance.as_ref().map(Instance::memory_bytes)
    }
}

/// Microseconds since `started`.
fn micros(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}

impl EngineRuntime {
    /// A runtime over `engine`.
    pub fn new(engine: Arc<Engine>) -> EngineRuntime {
        EngineRuntime {
            engine,
            cache: Cache::default(),
        }
    }

    /// The bytecode of `code`, from the cache or compiled now within `limits`.
    fn bytecode(&mut self, code: &[u8], limits: Limits) -> Result<Arc<Bytecode>, Breach> {
        let digest = geppio_platform::digest::sha256(code).ok_or(Breach::Trap)?;
        if let Some(bytecode) = self.cache.get(MODULE_SHA256, &digest) {
            return Ok(bytecode);
        }
        let bytecode = match self.engine.compile(code, limits) {
            Ok(bytecode) => Arc::new(bytecode),
            Err(CompileError::Rejected) => return Err(Breach::Trap),
            Err(CompileError::Breach(breach)) => return Err(breach),
        };
        self.cache.put(MODULE_SHA256, Arc::clone(&bytecode));
        Ok(bytecode)
    }

    /// One turn of `handle`: what `body` runs, which says whether some of it is left.
    fn turn(
        &self,
        handle: &mut EngineInstance,
        wall: Time,
        body: impl FnOnce(&mut Instance) -> Result<bool, Failure>,
    ) -> Turn {
        let started = Instant::now();
        let live = handle.instance.as_mut();
        let Some(instance) = live.filter(|one| stack_enough() && !one.dead()) else {
            handle.instance = None;
            return Turn::new(Frames::new(), TurnEnd::Breach(Breach::Trap));
        };
        instance.set_clock(wall.millis());
        let result = instance.run(self.engine.ticker(), handle.event_ms, body);
        let frames = instance.take_frames();
        let used_us = micros(started);
        let end = match result {
            Ok(false) => TurnEnd::Settled { used_us },
            Ok(true) => TurnEnd::More { used_us },
            Err(Failure::Breach(breach)) => TurnEnd::Breach(breach),
            // The prelude threw: it was broken, by a fault of the host or by the plugin.
            Err(Failure::Exception) => TurnEnd::Breach(Breach::Trap),
        };
        if matches!(end, TurnEnd::Breach(_)) {
            handle.instance = None;
        }
        Turn::new(frames, end)
    }

    /// How many sources the cache keeps, for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn cached(&self) -> usize {
        self.cache.len()
    }
}

impl PluginRuntime for EngineRuntime {
    type Instance = EngineInstance;

    fn start(&mut self, launch: Launch<'_>, wall: Time) -> Result<EngineInstance, Breach> {
        let started = Instant::now();
        if !stack_enough() || launch.code.len() > limits::BUNDLE_BYTES {
            return Err(Breach::Trap);
        }
        let memory_cap = usize::try_from(launch.budgets.memory_mib())
            .ok()
            .and_then(|mib| mib.checked_mul(1_048_576))
            .ok_or(Breach::Memory)?;
        let event_ms = launch.budgets.event_ms();
        // Compiling, instantiating and setting up the prelude share one budget.
        let limits = Limits {
            memory_bytes: memory_cap,
            time_ms: left(started, event_ms)?,
        };
        let module = self.bytecode(launch.code, limits)?;
        let engine = &self.engine;
        let mut instance = Instance::start(
            engine.pre(),
            engine.ticker(),
            Mode::Plugin,
            memory_cap,
            left(started, event_ms)?,
        )?;
        instance.set_clock(wall.millis());
        let prelude = engine.prelude().bytes();
        instance
            .run(engine.ticker(), left(started, event_ms)?, |i| {
                i.load_prelude(prelude)
            })
            .map_err(|failure| match failure {
                Failure::Breach(breach) => breach,
                Failure::Exception => Breach::Trap,
            })?;
        // The prelude sends nothing as it is set up; whatever it did is not a turn's.
        let _ = instance.take_frames();
        Ok(EngineInstance {
            instance: Some(instance),
            module: Some(module),
            event_ms,
        })
    }

    fn deliver(&mut self, handle: &mut EngineInstance, frame: &[u8], wall: Time) -> Turn {
        if frame.len() > limits::FRAME_BYTES {
            handle.instance = None;
        }
        let module = handle.module.take();
        self.turn(handle, wall, |i| {
            let left = i.deliver(frame)?;
            match &module {
                Some(module) => i.start_module(module.bytes()),
                None => Ok(left),
            }
        })
    }

    fn go_on(&mut self, handle: &mut EngineInstance, wall: Time) -> Turn {
        self.turn(handle, wall, Instance::go_on)
    }

    fn stop(&mut self, instance: EngineInstance) {
        drop(instance);
    }

    /// Without the ticker no deadline comes, so nothing runs.
    fn broken(&self) -> bool {
        self.engine.ticker().broken()
    }
}
