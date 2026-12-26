//! The plugin engine: the JavaScript engine compiled once to a WebAssembly module, precompiled
//! at build time and embedded here compressed, pinned by its SHA-256, and run by the WebAssembly
//! runtime without a compiler: one store and one instance per plugin, no system interface, no
//! import but the host's.
//!
//! - [`Engine`]: the runtime with the pinned module loaded (through
//!   `geppio_platform::engine::load`, the one `unsafe` step, which accepts only the pinned
//!   bytes), the epoch ticker that turns deadlines into real time, and the prelude as
//!   bytecode; it compiles a plugin's source to [`Bytecode`] in a compile-only instance.
//! - [`Bytecode`]: a plugin's module as the engine runs it, made only by [`Engine::compile`].
//! - [`EngineRuntime`]: the broker's runtime seam (`geppio_plugin_host::PluginRuntime`) over
//!   the engine: instances with their memory cap and event deadline, frames through the host's
//!   bounded `Frames`, breaches decided by the host.
//! - [`SystemClock`]: the machine's clocks as the plugin host takes them, and [`host_thread`],
//!   the one thread the host and its plugins run on, with the stack they need.
//!
//! The module's sources are in `module/` (a workspace of its own, built for
//! `wasm32-unknown-unknown` only), the prelude that gives a plugin its `geppio` global among
//! them; `scripts/engine.sh` builds and precompiles it, and its check reproduces the embedded
//! artefact byte for byte. The build script refuses an artefact that is not the pinned one, and
//! packs it; loading an engine unpacks it, and the platform crate checks the pin again.
//!
//! Code runs only on a thread with [`REQUIRED_STACK`] left (the engine refuses it on another),
//! from one engine per process ([`Engine::load`] refuses a second while one lives). The rules
//! of that thread: plugin code runs only in the host's pump; an import never calls back into
//! the code (it appends a frame or reads the clock, and returns); every entry checks the
//! stack; no fibers or asynchronous stacks. The application's executable holds this crate, and
//! loads an engine only as it starts the plugins' thread, which it does only with a plugin that is
//! enabled. This crate's tests load the embedded module through the platform crate's loader with
//! exactly the runtime features the application has: no member of the workspace adds one
//! (`cargo run -p xtask -- check policy`).

#![forbid(unsafe_code)]

mod bytecode;
mod calls;
mod clock;
mod engine;
mod instance;
mod packed;
mod runtime;
mod ticker;

pub use bytecode::Bytecode;
pub use clock::SystemClock;
pub use engine::{
    CompileError, Engine, EngineError, HOST_THREAD_STACK, Limits, REQUIRED_STACK, host_thread,
    stack_for,
};
pub use runtime::{EngineInstance, EngineRuntime};
pub use ticker::{TICKER_THREAD, on_panic};

#[cfg(test)]
mod tests;
