//! The plugin engine: the JavaScript engine compiled once to a WebAssembly module, precompiled
//! at build time and embedded here, pinned by its SHA-256, and run by the WebAssembly runtime
//! without a compiler: one store and one instance per plugin, no system interface, no import
//! but the host's.
//!
//! - [`Engine`]: the runtime with the pinned module loaded (through
//!   `geppio_platform::engine::load`, the one `unsafe` step, which accepts only the pinned
//!   bytes), the epoch ticker that turns deadlines into real time, and the prelude as
//!   bytecode; it compiles a plugin's source to [`Bytecode`] in a compile-only instance.
//! - [`Bytecode`]: a plugin's module as the engine runs it, made only by [`Engine::compile`].
//! - [`EngineRuntime`]: the broker's runtime seam (`geppio_plugin_host::PluginRuntime`) over
//!   the engine: instances with their memory cap and event deadline, frames through the host's
//!   bounded `Frames`, breaches decided by the host.
//!
//! The module's sources are in `module/` (a workspace of its own, built for
//! `wasm32-unknown-unknown` only), the prelude that gives a plugin its `geppio` global among
//! them; `scripts/engine.sh` builds and precompiles it, and its check reproduces the embedded
//! artefact byte for byte. The build script refuses an artefact that is not the pinned one.
//!
//! Code runs only on a thread with [`REQUIRED_STACK`] left (the engine refuses it on another).
//! The application does not link this crate until it runs plugins, so its executable does not
//! grow before then. This crate's tests load the embedded module through the platform crate's
//! loader with exactly the runtime features the application will have: no member of the
//! workspace adds one (`cargo run -p xtask -- check policy`).

#![forbid(unsafe_code)]

mod bytecode;
mod engine;
mod instance;
mod runtime;
mod ticker;

pub use bytecode::Bytecode;
pub use engine::{CompileError, Engine, EngineError, Limits, REQUIRED_STACK, stack_for};
pub use runtime::{EngineInstance, EngineRuntime, WallClock};

#[cfg(test)]
mod tests;
