//! The plugin engine: the JavaScript engine compiled once to a WebAssembly module, precompiled
//! at build time and embedded here, pinned by its SHA-256, and run by the WebAssembly runtime
//! without a compiler: one store and one instance per plugin, no system interface, no import
//! but the host's.
//!
//! - [`Engine`]: the runtime with the pinned module loaded (through
//!   `geppio_platform::engine::load`, the one `unsafe` step, which accepts only the pinned
//!   bytes); it compiles a plugin's source to bytecode in a compile-only instance and starts
//!   plugin instances.
//! - [`Instance`]: one instance of the module, with its own store and memory cap, running a
//!   plugin's module from bytecode.
//!
//! The module's sources are in `module/` (a workspace of its own, built for
//! `wasm32-unknown-unknown` only); `scripts/engine.sh` builds and precompiles it, and its check
//! reproduces the embedded artefact byte for byte. The build script refuses an artefact that is
//! not the pinned one.
//!
//! The application does not link this crate until it runs plugins, so its executable does not
//! grow before then. This crate's tests load the embedded module through the platform crate's
//! loader with exactly the runtime features the application will have: no member of the
//! workspace adds one (`cargo run -p xtask -- check policy`).

#![forbid(unsafe_code)]

mod engine;
mod instance;

pub use engine::{Engine, EngineError};
pub use instance::{Instance, Limits, RunError};

#[cfg(test)]
mod tests;
