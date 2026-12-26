//! [`Engine`]: the WebAssembly runtime with the pinned engine module loaded, its epoch ticker,
//! and the prelude as bytecode; it compiles a plugin's source to [`Bytecode`] in a
//! compile-only instance.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use geppio_platform::engine::{LoadError, MAX_WASM_STACK};
use geppio_plugin_host::Breach;
use wasmtime::InstancePre;

use crate::bytecode::Bytecode;
use crate::instance::{self, Failure, Instance, Mode, State};
use crate::packed;
use crate::ticker::Ticker;

/// The stack the host's own frames need beside the WebAssembly code's on the thread that
/// runs an instance: the runtime's entry into the code and the imports the code calls (a frame
/// appended to the turn, which the host reads up to 40 levels deep, and the clock), which run
/// below the code's deepest frame.
const HOST_STACK: usize = 256 * 1_024;

/// The bottom of a thread's stack the code may not use: Windows keeps a guard page (4 KiB)
/// above the stack's lowest address and the stack guarantee the standard library asks for
/// each thread (20 KiB) below it, for its own handling of an overflow; 64 KiB holds both with
/// room to spare.
const STACK_GUARD: usize = 64 * 1_024;

/// The stack a thread needs above its guard, at the point it calls the engine, to run an
/// instance: [`MAX_WASM_STACK`] for the code and [`HOST_STACK`] for the host. The engine
/// refuses to run code on a thread with less (any thread of the standard library's default
/// size, 2 MiB, has more).
pub const REQUIRED_STACK: usize = MAX_WASM_STACK + HOST_STACK;

/// What compiling the prelude may use.
const PRELUDE_LIMITS: Limits = Limits {
    memory_bytes: 32 * 1_048_576,
    time_ms: 2_000,
};

/// Why the engine could not be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// The embedded module could not be unpacked.
    Unpack,
    /// The runtime could not be set up, the embedded module is not the pinned one, or the
    /// runtime refused it.
    Module(LoadError),
    /// The module's imports are not the ones the engine gives it.
    Link,
    /// The thread that runs the ticker could not be started.
    Ticker,
    /// This thread has less stack than [`REQUIRED_STACK`].
    Stack,
    /// An engine is loaded in this process already: there is one per process, with one
    /// ticker.
    Loaded,
    /// The prelude did not compile.
    Prelude,
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::Unpack => f.write_str("the embedded engine module could not be unpacked"),
            EngineError::Module(error) => error.fmt(f),
            EngineError::Link => f.write_str("the engine module's imports are not the engine's"),
            EngineError::Ticker => f.write_str("the engine's ticker could not be started"),
            EngineError::Stack => f.write_str("the thread has too little stack for the engine"),
            EngineError::Loaded => f.write_str("an engine is loaded in this process already"),
            EngineError::Prelude => f.write_str("the engine's prelude did not compile"),
        }
    }
}

impl std::error::Error for EngineError {}

/// What one compilation may use: its memory and its time in real time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most bytes the compile-only instance's memory may hold.
    pub memory_bytes: usize,
    /// The most milliseconds it may compute.
    pub time_ms: u64,
}

/// Why a source did not become [`Bytecode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompileError {
    /// The source is not a module the engine compiles (a syntax error, for one).
    Rejected,
    /// The compile-only instance broke its memory or its time, or trapped.
    Breach(Breach),
}

/// Whether this thread has [`REQUIRED_STACK`] left below this frame, above its guard.
pub(crate) fn stack_enough() -> bool {
    let here = 0u8;
    let address = std::ptr::from_ref(&here).addr();
    geppio_platform::stack_limit().is_some_and(|limit| {
        address.saturating_sub(limit.saturating_add(STACK_GUARD)) >= REQUIRED_STACK
    })
}

/// The stack a thread must be made with to run an instance from a frame this deep in it: the
/// guard, [`REQUIRED_STACK`] and `used` for the frames above.
pub const fn stack_for(used: usize) -> usize {
    STACK_GUARD + REQUIRED_STACK + used
}

/// The stack of the host's frames above the engine on the plugins' thread: the code that
/// embeds the host, the host's pump and the broker, which reads a frame up to 40 levels deep
/// after the turn returned.
const HOST_THREAD_FRAMES: usize = 512 * 1_024;

/// The stack the plugins' thread is made with ([`host_thread`]).
pub const HOST_THREAD_STACK: usize = stack_for(HOST_THREAD_FRAMES);

/// The builder of the one thread the plugin host runs on (`docs/architecture/plugins.md`), with
/// [`HOST_THREAD_STACK`] of stack, so every run of plugin code on it has [`REQUIRED_STACK`] left.
/// Whoever makes the thread names it.
pub fn host_thread() -> std::thread::Builder {
    std::thread::Builder::new().stack_size(HOST_THREAD_STACK)
}

/// Whether an engine is loaded in this process: there is one, so one ticker.
static LOADED: AtomicBool = AtomicBool::new(false);

/// The claim of the one engine of the process ([`LOADED`]): made as a load begins, it lets
/// another load go on only once it is dropped, which happens when the load fails (a panic
/// included) or, for a loaded engine, after its ticker's thread was stopped and joined.
#[derive(Debug)]
struct Claim;

impl Claim {
    /// The claim, unless an engine of this process holds it.
    fn take() -> Option<Claim> {
        (!LOADED.swap(true, Ordering::SeqCst)).then_some(Claim)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        LOADED.store(false, Ordering::SeqCst);
    }
}

/// What is left of `budget_ms` since `started`, in whole milliseconds; a time breach when
/// nothing is.
pub(crate) fn left(started: Instant, budget_ms: u64) -> Result<u64, Breach> {
    let used = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    match budget_ms.checked_sub(used) {
        Some(left) if left > 0 => Ok(left),
        _ => Err(Breach::Time),
    }
}

/// The runtime and the pinned module, linked to the engine's imports, with its ticker and the
/// prelude's bytecode. Loading it unpacks the module, checks its SHA-256 (each some milliseconds
/// over a few megabytes) and copies it to where it runs from, so while it loads the module is
/// there twice; it is made once and shared, never on the UI thread.
pub struct Engine {
    pre: InstancePre<State>,
    prelude: Bytecode,
    // Dropped after the instances' code: it stops and joins the ticker's thread.
    ticker: Ticker,
    // Dropped last, once the ticker is gone: another engine may then be loaded.
    _claim: Option<Claim>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

impl Engine {
    /// Unpacks the embedded module, loads it with the shared configuration, starts the ticker and
    /// compiles the prelude; on a thread with [`REQUIRED_STACK`]. One engine per process:
    /// another load while it lives is refused ([`EngineError::Loaded`]).
    pub fn load() -> Result<Engine, EngineError> {
        if !stack_enough() {
            return Err(EngineError::Stack);
        }
        let claim = Claim::take().ok_or(EngineError::Loaded)?;
        Engine::load_with(Some(claim), Instant::now)
    }

    /// Another engine beside the one of the tests, its ticker by `clock`.
    #[cfg(test)]
    pub(crate) fn beside(clock: impl Fn() -> Instant + Send + Sync + 'static) -> Engine {
        Engine::load_with(None, clock).expect("the engine loads")
    }

    /// Loads the engine under `claim`, which a failure (or a panic) drops, its ticker by `clock`.
    fn load_with(
        claim: Option<Claim>,
        clock: impl Fn() -> Instant + Send + Sync + 'static,
    ) -> Result<Engine, EngineError> {
        let (engine, module) = packed::load(packed::PACKED)?;
        let linker = instance::linker(&engine).map_err(|_| EngineError::Link)?;
        let pre = linker
            .instantiate_pre(&module)
            .map_err(|_| EngineError::Link)?;
        let ticker = Ticker::start(engine, clock).map_err(|_| EngineError::Ticker)?;
        let mut compiler = Instance::start(
            &pre,
            &ticker,
            Mode::Compile,
            PRELUDE_LIMITS.memory_bytes,
            PRELUDE_LIMITS.time_ms,
        )
        .map_err(|_| EngineError::Prelude)?;
        let bytes = compiler
            .run(&ticker, PRELUDE_LIMITS.time_ms, Instance::compile_prelude)
            .map_err(|_| EngineError::Prelude)?;
        Ok(Engine {
            pre,
            prelude: Bytecode::new(bytes, [0; 32]),
            ticker,
            _claim: claim,
        })
    }

    pub(crate) fn pre(&self) -> &InstancePre<State> {
        &self.pre
    }

    pub(crate) fn ticker(&self) -> &Ticker {
        &self.ticker
    }

    pub(crate) fn prelude(&self) -> &Bytecode {
        &self.prelude
    }

    /// Compiles a plugin's module source (an ES module, as UTF-8) to bytecode, in a
    /// compile-only instance that parses it, never runs it, and ends with the call; within
    /// `limits`, on a thread with [`REQUIRED_STACK`].
    pub fn compile(&self, source: &[u8], limits: Limits) -> Result<Bytecode, CompileError> {
        if !stack_enough() {
            return Err(CompileError::Breach(Breach::Trap));
        }
        let started = Instant::now();
        let digest =
            geppio_platform::digest::sha256(source).ok_or(CompileError::Breach(Breach::Trap))?;
        // Setting up the compile-only instance and compiling share one budget.
        let mut compiler = Instance::start(
            &self.pre,
            &self.ticker,
            Mode::Compile,
            limits.memory_bytes,
            limits.time_ms,
        )
        .map_err(CompileError::Breach)?;
        let time_ms = left(started, limits.time_ms).map_err(CompileError::Breach)?;
        match compiler.run(&self.ticker, time_ms, |c| c.compile(source)) {
            Ok(bytes) => Ok(Bytecode::new(bytes, digest)),
            Err(Failure::Exception) => Err(CompileError::Rejected),
            Err(Failure::Breach(breach)) => Err(CompileError::Breach(breach)),
        }
    }
}
