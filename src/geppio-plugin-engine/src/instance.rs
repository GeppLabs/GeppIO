//! One instance of the engine module in its own store: its memory capped by a limiter of the
//! host's own, its code interrupted at a deadline in real time, its one way out (a frame
//! appended to the turn's [`Frames`]) and its coarse clock. It reaches nothing but its own
//! linear memory and those two imports; its exports are the module's ABI
//! (`module/guest/src/lib.rs`).
//!
//! Everything that comes out of an instance is untrusted: a frame only enters the bounded
//! [`Frames`] (the broker reads it strictly), a status other than success ends the instance,
//! and no number the instance gives is used to index, allocate or loop without a bound. After
//! any trap, breach or failed status the instance is dead: nothing runs in it again.

use geppio_plugin_api::limits;
use geppio_plugin_host::{Bound, Breach, Frames};
use wasmtime::{Caller, InstancePre, Linker, Memory, ResourceLimiter, Store, Trap, TypedFunc};

use crate::ticker::{TICK_MS, Ticker};

/// `geppio_init`'s modes and the module's status codes (the module's ABI).
const PLUGIN: u32 = 0;
const COMPILE: u32 = 1;
const OK: i32 = 0;
const EXCEPTION: i32 = 1;
const MORE: i32 = 4;

/// The import's answers: the frame was admitted, or it is too large and was not read.
const ADMITTED: u32 = 0;
const TOO_LARGE: u32 = 1;

/// The most bytes read back from the module's output: more than the bytecode of the largest
/// bundle a plugin may have.
pub(crate) const MAX_OUTPUT: usize = 8 * 1_048_576;

/// The most elements the module's table may hold; it never grows the one it has.
const TABLE_ELEMENTS: usize = 65_536;

/// The epoch deadline between runs: never reached.
const NO_DEADLINE: u64 = 1 << 40;

/// The most memory an instance may be given, whatever its caller asks: far above any budget
/// (128 MiB at most) and a compilation's needs.
pub(crate) const MAX_MEMORY_BYTES: usize = 256 * 1_048_576;
/// The longest deadline a run may be given, whatever its caller asks: far above any budget
/// (10 s at most), and small enough for the runtime's deadline arithmetic.
pub(crate) const MAX_TIME_MS: u64 = 60_000;

/// The largest integer a double holds exactly: the seed the clock gives while an instance
/// starts is below it.
const SEED_BITS: u64 = (1 << 53) - 1;

/// What a context runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// A plugin's context: bytecode only, no source compilation.
    Plugin,
    /// The compile-only context: source to bytecode, never run.
    Compile,
}

/// Why an operation of an instance failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The instance broke a budget or trapped: it is dead.
    Breach(Breach),
    /// The code threw (for the compile-only instance: the source does not compile). The text
    /// is the plugin's and is not read.
    Exception,
}

/// The store's own data: the limiter's cap and what it refused, the turn's frames, what the
/// clock import answers.
pub(crate) struct State {
    memory_cap: usize,
    refused: bool,
    frames: Frames,
    clock_us: f64,
    memory: Option<Memory>,
}

/// A growth refused: the instance traps at once, so its code never sees an out-of-memory error
/// it could catch and go on from in a broken state, and nothing it sends after counts.
fn refuse(state: &mut State) -> wasmtime::Result<bool> {
    state.refused = true;
    Err(wasmtime::Error::msg("past the memory budget"))
}

impl ResourceLimiter for State {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.memory_cap {
            return refuse(self);
        }
        Ok(true)
    }

    fn memory_grow_failed(&mut self, _error: wasmtime::Error) -> wasmtime::Result<()> {
        refuse(self).map(|_| ())
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > TABLE_ELEMENTS {
            return refuse(self);
        }
        Ok(true)
    }

    fn instances(&self) -> usize {
        1
    }

    fn tables(&self) -> usize {
        1
    }

    fn memories(&self) -> usize {
        1
    }
}

/// The frame the instance sends at `ptr`, `len` bytes, appended to the turn's frames; the
/// admission. A turn that reaches its bound traps the instance there.
pub(crate) fn send(mut caller: Caller<'_, State>, ptr: u32, len: u32) -> wasmtime::Result<u32> {
    let len = len as usize;
    if len > limits::FRAME_BYTES {
        return Ok(TOO_LARGE);
    }
    let Some(memory) = caller.data().memory else {
        return Err(wasmtime::Error::msg("no memory"));
    };
    let start = ptr as usize;
    let bytes = memory
        .data(&caller)
        .get(start..start.saturating_add(len))
        .ok_or_else(|| wasmtime::Error::msg("a frame outside the memory"))?
        .to_vec();
    match caller.data_mut().frames.push(bytes) {
        Ok(()) => Ok(ADMITTED),
        Err(Bound::Frame) => Ok(TOO_LARGE),
        // The frames say they reached the bound; the host ends the instance as a flood.
        Err(Bound::Turn) => Err(wasmtime::Error::msg("the turn is full")),
    }
}

/// The engine's imports: the frame to the host, and the coarse clock of the engine's C
/// library; nothing else.
pub(crate) fn linker(engine: &wasmtime::Engine) -> wasmtime::Result<Linker<State>> {
    let mut linker = Linker::new(engine);
    linker.func_wrap("env", "geppio_send", send)?;
    linker.func_wrap(
        "env",
        "__rquickjs_host_now_us",
        |caller: Caller<'_, State>| -> f64 { caller.data().clock_us },
    )?;
    Ok(linker)
}

/// The module's exports.
struct Exports {
    memory: Memory,
    input: TypedFunc<u32, u32>,
    output_ptr: TypedFunc<(), u32>,
    output_len: TypedFunc<(), u32>,
    init: TypedFunc<u32, i32>,
    compile: TypedFunc<u32, i32>,
    compile_prelude: TypedFunc<(), i32>,
    prelude: TypedFunc<u32, i32>,
    deliver: TypedFunc<u32, i32>,
    start: TypedFunc<u32, i32>,
    go_on: TypedFunc<(), i32>,
}

/// One instance of the engine module (see the module documentation).
pub(crate) struct Instance {
    store: Store<State>,
    exports: Exports,
    dead: bool,
}

impl Instance {
    /// Instantiates the module in a store of its own, its memory capped at `memory_cap`
    /// bytes (at most [`MAX_MEMORY_BYTES`]), and initialises its context. While it does, the
    /// clock answers a number from the system's random generator instead of the time: the
    /// engine's C library seeds its hash tables and `Math.random` from its first reading, so
    /// each instance has seeds of its own that no code can predict.
    pub(crate) fn start(
        pre: &InstancePre<State>,
        ticker: &Ticker,
        mode: Mode,
        memory_cap: usize,
        time_ms: u64,
    ) -> Result<Instance, Breach> {
        let seed = geppio_platform::random::random_u64().ok_or(Breach::Trap)? & SEED_BITS;
        let state = State {
            memory_cap: memory_cap.min(MAX_MEMORY_BYTES),
            refused: false,
            frames: Frames::new(),
            clock_us: seed as f64,
            memory: None,
        };
        let mut store = Store::new(pre.module().engine(), state);
        store.limiter(|state| state);
        store.epoch_deadline_trap();
        store.set_epoch_deadline(NO_DEADLINE);
        let instance = match pre.instantiate(&mut store) {
            Ok(instance) => instance,
            Err(_) if store.data().refused => return Err(Breach::Memory),
            Err(_) => return Err(Breach::Trap),
        };
        let exports = Exports {
            memory: instance
                .get_memory(&mut store, "memory")
                .ok_or(Breach::Trap)?,
            input: typed(&instance, &mut store, "geppio_input")?,
            output_ptr: typed(&instance, &mut store, "geppio_output_ptr")?,
            output_len: typed(&instance, &mut store, "geppio_output_len")?,
            init: typed(&instance, &mut store, "geppio_init")?,
            compile: typed(&instance, &mut store, "geppio_compile")?,
            compile_prelude: typed(&instance, &mut store, "geppio_compile_prelude")?,
            prelude: typed(&instance, &mut store, "geppio_prelude")?,
            deliver: typed(&instance, &mut store, "geppio_deliver")?,
            start: typed(&instance, &mut store, "geppio_start")?,
            go_on: typed(&instance, &mut store, "geppio_go_on")?,
        };
        store.data_mut().memory = Some(exports.memory);
        let mut started = Instance {
            store,
            exports,
            dead: false,
        };
        let mode = match mode {
            Mode::Plugin => PLUGIN,
            Mode::Compile => COMPILE,
        };
        started
            .run(ticker, time_ms, |instance| {
                let status = instance.invoke(|e, store| e.init.call(store, mode))?;
                instance.status(status)
            })
            .map_err(|failure| match failure {
                Failure::Breach(breach) => breach,
                Failure::Exception => Breach::Trap,
            })?;
        started.store.data_mut().clock_us = 0.0;
        Ok(started)
    }

    /// Runs `body` with a deadline `time_ms` (at most [`MAX_TIME_MS`]) from now in real
    /// time: past it the code is interrupted (a time breach). Nothing runs without the ticker
    /// that makes the deadline come.
    pub(crate) fn run<T>(
        &mut self,
        ticker: &Ticker,
        time_ms: u64,
        body: impl FnOnce(&mut Instance) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        // One tick more than the budget: the deadline is never early.
        let ticks = time_ms.min(MAX_TIME_MS).div_ceil(TICK_MS) + 1;
        let Some(_run) = ticker.run(|| self.store.set_epoch_deadline(ticks)) else {
            return self.die(Breach::Trap);
        };
        let result = body(self);
        self.store.set_epoch_deadline(NO_DEADLINE);
        result
    }

    /// Whether it can run nothing more.
    pub(crate) fn dead(&self) -> bool {
        self.dead
    }

    /// Sets the coarse clock its code reads: `ms` since 1970, in whole milliseconds.
    pub(crate) fn set_clock(&mut self, ms: u64) {
        self.store.data_mut().clock_us = (ms as f64) * 1_000.0;
    }

    /// The frames sent since the last call (they say whether they reached the turn's bound).
    pub(crate) fn take_frames(&mut self) -> Frames {
        std::mem::take(&mut self.store.data_mut().frames)
    }

    /// The size of its linear memory.
    pub(crate) fn memory_bytes(&self) -> usize {
        self.exports.memory.data_size(&self.store)
    }

    /// Compiles `source` (compile-only context) to bytecode.
    pub(crate) fn compile(&mut self, source: &[u8]) -> Result<Vec<u8>, Failure> {
        let len = self.write_input(source)?;
        let status = self.invoke(|e, store| e.compile.call(store, len))?;
        self.status(status)?;
        self.read_output()
    }

    /// Compiles the prelude the module holds (compile-only context) to bytecode.
    pub(crate) fn compile_prelude(&mut self) -> Result<Vec<u8>, Failure> {
        let status = self.invoke(|e, store| e.compile_prelude.call(store, ()))?;
        self.status(status)?;
        self.read_output()
    }

    /// Evaluates the prelude's bytecode and sets it up (a plugin's context).
    pub(crate) fn load_prelude(&mut self, bytecode: &[u8]) -> Result<(), Failure> {
        let len = self.write_input(bytecode)?;
        let status = self.invoke(|e, store| e.prelude.call(store, len))?;
        self.status(status)
    }

    /// Hands the prelude one host frame and runs what it leads to; whether some of that is left.
    pub(crate) fn deliver(&mut self, frame: &[u8]) -> Result<bool, Failure> {
        let len = self.write_input(frame)?;
        let status = self.invoke(|e, store| e.deliver.call(store, len))?;
        self.left(status)
    }

    /// Evaluates the plugin's module from `bytecode` and runs what it leads to; whether some of
    /// that is left.
    pub(crate) fn start_module(&mut self, bytecode: &[u8]) -> Result<bool, Failure> {
        let len = self.write_input(bytecode)?;
        let status = self.invoke(|e, store| e.start.call(store, len))?;
        self.left(status)
    }

    /// Runs what was left; whether some of it still is.
    pub(crate) fn go_on(&mut self) -> Result<bool, Failure> {
        let status = self.invoke(|e, store| e.go_on.call(store, ()))?;
        self.left(status)
    }

    /// Calls into the module. A trap kills the instance, and so does a growth the limiter
    /// refused, whatever the call returned: the code may have caught its out-of-memory error.
    fn invoke<T>(
        &mut self,
        call: impl FnOnce(&Exports, &mut Store<State>) -> wasmtime::Result<T>,
    ) -> Result<T, Failure> {
        if self.dead {
            return Err(Failure::Breach(Breach::Trap));
        }
        let result = call(&self.exports, &mut self.store);
        let refused = self.store.data().refused;
        match result {
            Ok(_) if refused => self.die(Breach::Memory),
            Ok(value) => Ok(value),
            Err(_) if refused => self.die(Breach::Memory),
            Err(error) if error.downcast_ref::<Trap>() == Some(&Trap::Interrupt) => {
                self.die(Breach::Time)
            }
            Err(_) => self.die(Breach::Trap),
        }
    }

    fn die<T>(&mut self, breach: Breach) -> Result<T, Failure> {
        self.dead = true;
        Err(Failure::Breach(breach))
    }

    /// Whether the operation that returned `status` left something to run: it stopped after so many
    /// answers (`TURN_ANSWERS` of the module).
    fn left(&mut self, status: i32) -> Result<bool, Failure> {
        if status == MORE {
            return Ok(true);
        }
        self.status(status).map(|()| false)
    }

    /// A status the module returned: success, the code's exception, or anything else (the
    /// end of the instance).
    fn status(&mut self, status: i32) -> Result<(), Failure> {
        match status {
            OK => Ok(()),
            EXCEPTION => Err(Failure::Exception),
            _ => self.die(Breach::Trap),
        }
    }

    /// Copies `bytes` into the module's input buffer; their length.
    fn write_input(&mut self, bytes: &[u8]) -> Result<u32, Failure> {
        let Ok(len) = u32::try_from(bytes.len()) else {
            return self.die(Breach::Trap);
        };
        let ptr = self.invoke(|e, store| e.input.call(store, len))?;
        if ptr == 0 && len > 0 {
            return self.die(Breach::Memory);
        }
        if self
            .exports
            .memory
            .write(&mut self.store, ptr as usize, bytes)
            .is_err()
        {
            return self.die(Breach::Trap);
        }
        Ok(len)
    }

    /// The output of the last operation, at most [`MAX_OUTPUT`] bytes.
    fn read_output(&mut self) -> Result<Vec<u8>, Failure> {
        let ptr = self.invoke(|e, store| e.output_ptr.call(store, ()))? as usize;
        let len = self.invoke(|e, store| e.output_len.call(store, ()))? as usize;
        if len > MAX_OUTPUT {
            return self.die(Breach::Trap);
        }
        let mut output = vec![0; len];
        if self
            .exports
            .memory
            .read(&self.store, ptr, &mut output)
            .is_err()
        {
            return self.die(Breach::Trap);
        }
        Ok(output)
    }
}

fn typed<P, R>(
    instance: &wasmtime::Instance,
    store: &mut Store<State>,
    name: &str,
) -> Result<TypedFunc<P, R>, Breach>
where
    P: wasmtime::WasmParams,
    R: wasmtime::WasmResults,
{
    instance
        .get_typed_func(&mut *store, name)
        .map_err(|_| Breach::Trap)
}
