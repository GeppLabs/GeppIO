//! [`Engine`]: the WebAssembly runtime with the pinned engine module loaded, ready to start
//! instances.

use geppio_platform::engine::{self as platform, LoadError};
use wasmtime::InstancePre;

use crate::instance::{self, Instance, Limits, Mode, RunError, State};

/// The precompiled engine module as the repository holds it (`module/engine.cwasm`). Its
/// SHA-256 is checked against the platform crate's pin when this crate is built and again,
/// by the platform crate, before the runtime reads it.
static MODULE: &[u8] = include_bytes!("../module/engine.cwasm");

/// Why the engine could not be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// The runtime could not be set up, the embedded module is not the pinned one, or the
    /// runtime refused it.
    Module(LoadError),
    /// The module's imports are not the ones the engine gives it.
    Link,
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::Module(error) => error.fmt(f),
            EngineError::Link => f.write_str("the engine module's imports are not the engine's"),
        }
    }
}

impl std::error::Error for EngineError {}

/// The runtime and the pinned module, linked to the engine's imports. Loading it checks the
/// module's SHA-256 (a few milliseconds over a few megabytes) and copies the module once, so
/// it is made once and shared; never on the UI thread.
pub struct Engine {
    pre: InstancePre<State>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

impl Engine {
    /// Loads the embedded module with the shared configuration.
    pub fn load() -> Result<Engine, EngineError> {
        let (engine, module) = platform::load(MODULE).map_err(EngineError::Module)?;
        let linker = instance::linker(&engine).map_err(|_| EngineError::Link)?;
        let pre = linker
            .instantiate_pre(&module)
            .map_err(|_| EngineError::Link)?;
        Ok(Engine { pre })
    }

    /// The module as loaded and linked, for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn pre(&self) -> &InstancePre<State> {
        &self.pre
    }

    /// Compiles a plugin's module source (an ES module, as UTF-8) to bytecode, in a
    /// compile-only instance that parses it, never runs it, and ends with the call.
    pub fn compile(&self, source: &[u8], limits: Limits) -> Result<Vec<u8>, RunError> {
        let mut compiler = Instance::start(&self.pre, limits, Mode::Compile)?;
        compiler.compile(source)
    }

    /// Starts a plugin instance: its own store, memory capped at `limits`, a context without
    /// source compilation.
    pub fn start(&self, limits: Limits) -> Result<Instance, RunError> {
        Instance::start(&self.pre, limits, Mode::Plugin)
    }
}
