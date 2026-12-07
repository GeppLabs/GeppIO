//! [`Instance`]: one instance of the engine module in its own store, with its memory capped.
//! It reaches nothing but its own linear memory and the imports the engine gives it (the
//! clock, coarse); its exports are the module's ABI (`module/guest/src/lib.rs`).

use wasmtime::{
    Caller, InstancePre, Linker, Memory, Store, StoreLimits, StoreLimitsBuilder, TypedFunc,
};

/// `geppio_init`'s modes and the module's status codes (the module's ABI).
const PLUGIN: u32 = 0;
const COMPILE: u32 = 1;
const OK: i32 = 0;
const EXCEPTION: i32 = 1;

/// The most bytes read back from the module's output: more than the bytecode of the largest
/// bundle a plugin may have.
const MAX_OUTPUT: usize = 16 * 1_048_576;

/// The epoch deadline while nothing interrupts the instance: far beyond any tick the engine
/// will reach, and small enough that adding it to the current epoch never overflows.
const NO_DEADLINE: u64 = 1 << 40;

/// An instance's limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most bytes its linear memory may hold: growing past them fails.
    pub memory_bytes: usize,
    /// The engine's stack limit in bytes, inside the module's own 256 KiB stack: deeper
    /// recursion is the code's own `RangeError`, and the instance goes on.
    pub stack_bytes: u32,
}

impl Limits {
    /// The engine's stack limit the measurement recommends: 128 KiB, half the module's stack.
    pub const STACK_BYTES: u32 = 128 * 1_024;

    /// `memory_bytes` of memory and the recommended stack limit.
    pub fn new(memory_bytes: usize) -> Limits {
        Limits {
            memory_bytes,
            stack_bytes: Limits::STACK_BYTES,
        }
    }
}

/// Why an operation of an instance failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    /// The code threw: the exception's text, as the engine wrote it.
    Exception(String),
    /// The engine failed otherwise (out of its own memory, a refused operation): its text.
    Failed(String),
    /// The instance trapped (its memory, a fault inside the module, an interruption): it can
    /// run nothing more.
    Trap,
}

/// What a context runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// A plugin's context: bytecode only, no source compilation.
    Plugin,
    /// The compile-only context: source to bytecode, never run.
    Compile,
}

/// The store's own data: its limits and the coarse clock its module reads.
pub(crate) struct State {
    limits: StoreLimits,
    clock_us: f64,
}

/// The engine's imports: the clock of the engine's C library, nothing else.
pub(crate) fn linker(engine: &wasmtime::Engine) -> wasmtime::Result<Linker<State>> {
    let mut linker = Linker::new(engine);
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
    init: TypedFunc<(u32, u32), i32>,
    compile: TypedFunc<u32, i32>,
    load: TypedFunc<u32, i32>,
    output_ptr: TypedFunc<(), u32>,
    output_len: TypedFunc<(), u32>,
}

/// One instance of the engine module (see the module documentation). After a
/// [`RunError::Trap`] it is unusable and only dropped.
pub struct Instance {
    store: Store<State>,
    exports: Exports,
    trapped: bool,
}

impl std::fmt::Debug for Instance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Instance")
            .field("trapped", &self.trapped)
            .finish_non_exhaustive()
    }
}

impl Instance {
    /// Instantiates the module in a store of its own and initialises its context.
    pub(crate) fn start(
        pre: &InstancePre<State>,
        limits: Limits,
        mode: Mode,
    ) -> Result<Instance, RunError> {
        let store_limits = StoreLimitsBuilder::new()
            .memory_size(limits.memory_bytes)
            .instances(1)
            .memories(1)
            .tables(1)
            .build();
        let mut store = Store::new(
            pre.module().engine(),
            State {
                limits: store_limits,
                clock_us: 0.0,
            },
        );
        store.limiter(|state| &mut state.limits);
        store.set_epoch_deadline(NO_DEADLINE);
        let instance = pre.instantiate(&mut store).map_err(|_| RunError::Trap)?;
        let exports = Exports {
            memory: instance
                .get_memory(&mut store, "memory")
                .ok_or(RunError::Trap)?,
            input: typed(&instance, &mut store, "geppio_input")?,
            init: typed(&instance, &mut store, "geppio_init")?,
            compile: typed(&instance, &mut store, "geppio_compile")?,
            load: typed(&instance, &mut store, "geppio_load")?,
            output_ptr: typed(&instance, &mut store, "geppio_output_ptr")?,
            output_len: typed(&instance, &mut store, "geppio_output_len")?,
        };
        let mut started = Instance {
            store,
            exports,
            trapped: false,
        };
        let mode = match mode {
            Mode::Plugin => PLUGIN,
            Mode::Compile => COMPILE,
        };
        let stack = limits.stack_bytes;
        let status = started.call(|exports, store| exports.init.call(store, (mode, stack)))?;
        started.finish(status).map(|_| started)
    }

    /// Compiles `source` (compile-only context) and returns the bytecode.
    pub(crate) fn compile(&mut self, source: &[u8]) -> Result<Vec<u8>, RunError> {
        let len = self.write_input(source)?;
        let status = self.call(|exports, store| exports.compile.call(store, len))?;
        self.finish(status)
    }

    /// Evaluates the plugin's module from `bytecode` that [`crate::Engine::compile`] made,
    /// with the jobs it queued.
    pub fn run_module(&mut self, bytecode: &[u8]) -> Result<(), RunError> {
        let len = self.write_input(bytecode)?;
        let status = self.call(|exports, store| exports.load.call(store, len))?;
        self.finish(status).map(|_| ())
    }

    /// The size of its linear memory, for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn memory_bytes(&self) -> usize {
        self.exports.memory.data_size(&self.store)
    }

    /// Calls into the module; a trap ends the instance.
    fn call<T>(
        &mut self,
        call: impl FnOnce(&Exports, &mut Store<State>) -> wasmtime::Result<T>,
    ) -> Result<T, RunError> {
        if self.trapped {
            return Err(RunError::Trap);
        }
        let result = call(&self.exports, &mut self.store);
        result.map_err(|_| {
            self.trapped = true;
            RunError::Trap
        })
    }

    /// Copies `bytes` into the module's input buffer; their length.
    fn write_input(&mut self, bytes: &[u8]) -> Result<u32, RunError> {
        let len = u32::try_from(bytes.len()).map_err(|_| RunError::Failed("input".into()))?;
        let ptr = self.call(|exports, store| exports.input.call(store, len))?;
        if ptr == 0 && len > 0 {
            return Err(RunError::Failed("no memory for the input".into()));
        }
        self.exports
            .memory
            .write(&mut self.store, ptr as usize, bytes)
            .map_err(|_| RunError::Failed("input outside the memory".into()))?;
        Ok(len)
    }

    /// The output of the last operation, for its `status`.
    fn finish(&mut self, status: i32) -> Result<Vec<u8>, RunError> {
        let ptr = self.call(|exports, store| exports.output_ptr.call(store, ()))? as usize;
        let len = self.call(|exports, store| exports.output_len.call(store, ()))? as usize;
        if len > MAX_OUTPUT {
            return Err(RunError::Failed("output too large".into()));
        }
        let mut output = vec![0; len];
        self.exports
            .memory
            .read(&self.store, ptr, &mut output)
            .map_err(|_| RunError::Failed("output outside the memory".into()))?;
        match status {
            OK => Ok(output),
            EXCEPTION => Err(RunError::Exception(
                String::from_utf8_lossy(&output).into_owned(),
            )),
            _ => Err(RunError::Failed(
                String::from_utf8_lossy(&output).into_owned(),
            )),
        }
    }
}

fn typed<P, R>(
    instance: &wasmtime::Instance,
    store: &mut Store<State>,
    name: &str,
) -> Result<TypedFunc<P, R>, RunError>
where
    P: wasmtime::WasmParams,
    R: wasmtime::WasmResults,
{
    instance
        .get_typed_func(&mut *store, name)
        .map_err(|_| RunError::Trap)
}
