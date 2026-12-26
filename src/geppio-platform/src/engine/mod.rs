//! The plugin engine's precompiled module: the one engine configuration the application and
//! the build-time precompiler share ([`config`]), the SHA-256 of the one module this build
//! trusts ([`MODULE_SHA256`]), and loading it ([`load`]), which creates the engine from that
//! configuration itself and returns it with the module. Loading precompiled machine code is the
//! one `unsafe` step of running plugins; it lives here, behind the `engine` feature, and
//! accepts only the bytes whose SHA-256 is the pinned one.
//!
//! The module is the JavaScript engine compiled to WebAssembly, precompiled by
//! `scripts/engine.sh` with [`config`] for [`TARGET`]; the engine's crate embeds it and its
//! build script refuses an artefact that is not the pinned one. The script's check, which the
//! checks run on every change, rebuilds it from its sources with the pinned compilers and
//! compares it byte for byte with the one the repository holds.
//!
//! What the hash check establishes, and what it does not:
//!
//! - It establishes that the bytes loaded are, bit for bit, the artefact whose SHA-256 this
//!   build pinned (SHA-256 resists second preimages): the artefact reviewed with these
//!   sources.
//! - The runtime checks only part of what that artefact is: it refuses an artefact of another
//!   major release or of an incompatible configuration, with an error, before any of its code
//!   runs; it compares neither the patch release nor the compiler's Spectre settings. That the
//!   artefact is this exact release's output, with [`config`] and its Spectre mitigations on,
//!   rests on the pin and on the reproduction that rebuilds it from its sources.
//! - Two inputs of the module are not rebuilt from source: the C library's object code
//!   (`libc.a`, built for WebAssembly only) that comes inside the JavaScript engine's binding
//!   crate, pinned by that crate's checksum in the module's lockfile; and Rust's standard
//!   library for WebAssembly, which comes compiled with the toolchain that
//!   `rust-toolchain.toml` names.
//! - It says nothing about the correctness of the precompiler or of the runtime (a fault in
//!   the code they generate or run): the pinned releases, the reproduction and the dependency
//!   advisory check cover those. Nor about the engine's own code, whose faults stay inside the
//!   sandbox.

/// The SHA-256 of the one precompiled engine module this build trusts, in lowercase
/// hexadecimal. `scripts/engine.sh write` prints it for a new module. Changing it changes the
/// machine code the application runs: it is a change at the native-code boundary.
pub const MODULE_SHA256: &str = "3891651ad096701b21d5ac02dae306e201f958a2f88389a0b75072f71cc72828";

/// The target the module is precompiled for and loaded on: x86-64 Windows, with no processor
/// feature beyond the target's baseline (none of the build machine's).
pub const TARGET: &str = "x86_64-pc-windows-msvc";

/// The most native stack WebAssembly code may use on the thread that runs it, in bytes; past
/// it the instance traps. The thread that runs an instance has more than this.
pub const MAX_WASM_STACK: usize = 512 * 1_024;

/// Why [`config`] or [`load`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The runtime could not be configured or created.
    Runtime,
    /// The system could not compute the bytes' SHA-256.
    Digest,
    /// The bytes are not the pinned module.
    NotPinned,
    /// The runtime refused the pinned module: another major release, or a configuration it
    /// cannot run.
    Refused,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LoadError::Runtime => "the WebAssembly runtime could not be set up",
            LoadError::Digest => "the SHA-256 of the engine module could not be computed",
            LoadError::NotPinned => "the engine module is not the pinned one",
            LoadError::Refused => "the runtime refused the engine module",
        })
    }
}

impl std::error::Error for LoadError {}

/// Lowercase hexadecimal.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    text
}

/// Whether `bytes` are the pinned module: their SHA-256 is [`MODULE_SHA256`].
pub fn is_pinned(bytes: &[u8]) -> Result<bool, LoadError> {
    let digest = crate::digest::sha256(bytes).ok_or(LoadError::Digest)?;
    Ok(hex(&digest) == MODULE_SHA256)
}

/// The engine configuration of the application and of the precompiler. The runtime's defaults
/// take two things from outside the program: whether trap details are read from the module's
/// debug information (from an environment variable) and, with no target set, the host's
/// processor features (for the compiler). Both are set here, with the settings the compiled
/// code and its loading depend on, so the configuration is the same on every machine:
///
/// - the target, [`TARGET`], so no feature of the machine's processor is inferred;
/// - no trap details from debug information, whatever the environment says;
/// - epoch interruption: a ticker advances the engine's epoch and each instance runs until a
///   deadline counted in ticks, so code that never returns is interrupted;
/// - traps by the system's signals (the default), and native unwind information (which
///   Windows requires);
/// - no address map from machine code back to the module's offsets: nothing the host does
///   reads it (breaches are told by the trap's kind and the host's limiter, trap codes come
///   from the trap table), and without it the precompiled module is about a tenth smaller;
/// - the native stack limit, [`MAX_WASM_STACK`].
///
/// Everything else is the runtime's fixed default for the target. The runtime records the
/// settings that change the compiled code in a precompiled module and refuses, on load, a
/// module compiled with incompatible ones.
#[cfg(feature = "engine")]
pub fn config() -> Result<wasmtime::Config, LoadError> {
    let mut config = wasmtime::Config::new();
    config.target(TARGET).map_err(|_| LoadError::Runtime)?;
    config
        .wasm_backtrace_details(wasmtime::WasmBacktraceDetails::Disable)
        .epoch_interruption(true)
        .signals_based_traps(true)
        .native_unwind_info(true)
        .generate_address_map(false)
        .max_wasm_stack(MAX_WASM_STACK);
    Ok(config)
}

/// Creates the engine from [`config`] and loads the pinned module into it; the module is never
/// paired with another configuration. Refuses any other bytes ([`LoadError::NotPinned`])
/// before anything reads them as a module.
#[cfg(feature = "engine")]
pub fn load(bytes: &[u8]) -> Result<(wasmtime::Engine, wasmtime::Module), LoadError> {
    if !is_pinned(bytes)? {
        return Err(LoadError::NotPinned);
    }
    let engine = wasmtime::Engine::new(&config()?).map_err(|_| LoadError::Runtime)?;
    // SAFETY: the runtime may load bytes its own precompiler wrote, as the unmodified output
    // of that precompiler; other bytes could hold any machine code. These bytes have the
    // SHA-256 of `MODULE_SHA256`, so (SHA-256 resisting second preimages) they are the
    // artefact that hash was taken from: the output of `Engine::precompile_module` with
    // `config`, for the engine's module, which `scripts/engine.sh check` reproduces byte for
    // byte from the module's sources with this exact runtime release and its Spectre
    // mitigations on. That rests on the pin and the reproduction, not on the runtime, which
    // refuses with an error, before any code runs, only an artefact of another major release
    // or of an incompatible configuration. The engine is created just above from `config`.
    // `bytes` is borrowed immutably for the whole call, so what was hashed is what is loaded,
    // and the runtime copies it before returning.
    let module =
        unsafe { wasmtime::Module::deserialize(&engine, bytes) }.map_err(|_| LoadError::Refused)?;
    Ok((engine, module))
}

#[cfg(test)]
mod tests;
