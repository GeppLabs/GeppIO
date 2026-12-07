//! The plugin engine's module: the JavaScript engine compiled to WebAssembly, one engine
//! runtime and one context per instance of the module. Built only for
//! `wasm32-unknown-unknown` and run only inside the sandbox (`scripts/engine.sh` builds it);
//! the application embeds it precompiled, pinned by its SHA-256.
//!
//! Exports (`extern "C"`; one instance runs on one thread and the host calls one at a time):
//!
//! - `geppio_input(len) -> ptr`: the input buffer, `len` bytes the host fills before an
//!   operation; null when it cannot be allocated.
//! - `geppio_init(mode, stack) -> status`: creates the runtime and its context, once. `mode`
//!   [`PLUGIN`]: a plugin's context, with the language's built-ins but no source compilation
//!   (no `eval`, no `Function` constructors); [`COMPILE`]: a compile-only context that turns
//!   a plugin's source into bytecode and never runs it. `stack`: the engine's own stack limit
//!   in bytes, inside the module's 256 KiB stack.
//! - `geppio_compile(len) -> status`: the ES module source in the input to bytecode in the
//!   output (compile-only context).
//! - `geppio_load(len) -> status`: the bytecode in the input evaluated as the plugin's module,
//!   with the jobs it queued (a plugin's context).
//! - `geppio_output_ptr() -> ptr`, `geppio_output_len() -> len`: the last operation's output:
//!   bytecode, or the text of the exception or failure.
//!
//! Status: [`OK`], [`EXCEPTION`] (the output is the exception's text), [`FAILED`] (the output
//! is the failure's text), [`REFUSED`] (not initialised, initialised twice, or the operation
//! is not the context's).
//!
//! Imports: only `env.__rquickjs_host_now_us() -> f64`, the clock the engine's C library
//! reads (`Date.now()`, the seed of `Math.random()`); the host gives a coarse one. Nothing
//! else: no system interface, no file, no network, no environment.

// The module's ABI is C exports, raw buffers the host writes into, and the bytecode loader:
// `unsafe` code that runs only inside the sandbox, where a fault can reach this instance's
// own linear memory and nothing of the host. Each block states why it is sound.
#![allow(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

// This code runs inside the sandbox only.
#[cfg(not(target_arch = "wasm32"))]
compile_error!("the engine's module is built for WebAssembly only");

use std::cell::RefCell;

use rquickjs::context::intrinsic;
use rquickjs::convert::Coerced;
use rquickjs::{Context, Ctx, Module, Runtime, Value, WriteOptions};

/// `geppio_init`'s mode: a plugin's context.
pub const PLUGIN: u32 = 0;
/// `geppio_init`'s mode: the compile-only context.
pub const COMPILE: u32 = 1;

/// The operation succeeded.
pub const OK: i32 = 0;
/// The JavaScript code threw; the output is the exception's text.
pub const EXCEPTION: i32 = 1;
/// The engine failed otherwise; the output is the failure's text.
pub const FAILED: i32 = 2;
/// Not initialised, initialised twice, or not an operation of this context.
pub const REFUSED: i32 = 3;

/// A plugin's built-ins: everything but source compilation (`eval`, the `Function` family of
/// constructors) and the performance clock.
type PluginIntrinsics = (
    intrinsic::Date,
    intrinsic::RegExpCompiler,
    intrinsic::RegExp,
    intrinsic::Json,
    intrinsic::Proxy,
    intrinsic::MapSet,
    intrinsic::TypedArrays,
    intrinsic::Promise,
    intrinsic::WeakRef,
);

/// The compile-only context's: a plugin's, and the parser.
type CompileIntrinsics = (PluginIntrinsics, intrinsic::Eval);

/// The name a plugin's module has in its bytecode and its errors.
const MODULE_NAME: &str = "plugin";

struct State {
    // Field order: the context drops before the runtime.
    ctx: Context,
    _rt: Runtime,
    mode: u32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn set_output(bytes: &[u8]) {
    OUTPUT.with(|output| {
        let mut output = output.borrow_mut();
        output.clear();
        output.extend_from_slice(bytes);
    });
}

/// The first `len` bytes of the input buffer, taken from it.
fn take_input(len: usize) -> Vec<u8> {
    INPUT.with(|input| {
        let mut bytes = std::mem::take(&mut *input.borrow_mut());
        bytes.truncate(len);
        bytes
    })
}

/// The pending exception as `name: message`, or its value as a string.
fn exception_text(ctx: &Ctx<'_>) -> String {
    let value: Value = ctx.catch();
    if let Some(object) = value.as_object() {
        let name: Option<String> = object.get("name").ok();
        let message: Option<String> = object.get("message").ok();
        if let Some(message) = message {
            return format!("{}: {message}", name.unwrap_or_else(|| "Error".into()));
        }
    }
    value
        .get::<Coerced<String>>()
        .map(|text| text.0)
        .unwrap_or_else(|_| "exception".into())
}

/// The status of `result`, with its output.
fn finish(ctx: &Ctx<'_>, result: rquickjs::Result<Vec<u8>>) -> i32 {
    match result {
        Ok(bytes) => {
            set_output(&bytes);
            OK
        }
        Err(rquickjs::Error::Exception) => {
            set_output(exception_text(ctx).as_bytes());
            EXCEPTION
        }
        Err(error) => {
            set_output(error.to_string().as_bytes());
            FAILED
        }
    }
}

/// Runs `operation` in the context when it was initialised in `mode`.
fn with_context(mode: u32, operation: impl FnOnce(&Ctx<'_>) -> i32) -> i32 {
    STATE.with(|state| match state.borrow().as_ref() {
        Some(state) if state.mode == mode => state.ctx.with(|ctx| operation(&ctx)),
        _ => {
            set_output(b"not this context's operation");
            REFUSED
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_input(len: usize) -> *mut u8 {
    INPUT.with(|input| {
        let mut input = input.borrow_mut();
        input.clear();
        if input.try_reserve_exact(len).is_err() {
            return std::ptr::null_mut();
        }
        input.resize(len, 0);
        input.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_output_ptr() -> *const u8 {
    OUTPUT.with(|output| output.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_output_len() -> usize {
    OUTPUT.with(|output| output.borrow().len())
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_init(mode: u32, stack: u32) -> i32 {
    if STATE.with(|state| state.borrow().is_some()) || (mode != PLUGIN && mode != COMPILE) {
        set_output(b"initialised already, or an unknown mode");
        return REFUSED;
    }
    let rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(error) => {
            set_output(error.to_string().as_bytes());
            return FAILED;
        }
    };
    rt.set_max_stack_size(stack as usize);
    let ctx = if mode == COMPILE {
        Context::custom::<CompileIntrinsics>(&rt)
    } else {
        Context::custom::<PluginIntrinsics>(&rt)
    };
    match ctx {
        Ok(ctx) => {
            STATE.with(|state| *state.borrow_mut() = Some(State { ctx, _rt: rt, mode }));
            set_output(b"");
            OK
        }
        Err(error) => {
            set_output(error.to_string().as_bytes());
            FAILED
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_compile(len: usize) -> i32 {
    let source = take_input(len);
    with_context(COMPILE, |ctx| {
        let options = WriteOptions {
            strip_source: true,
            ..Default::default()
        };
        let bytecode = Module::declare(ctx.clone(), MODULE_NAME, source)
            .and_then(|module| module.write(options));
        finish(ctx, bytecode)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_load(len: usize) -> i32 {
    let bytecode = take_input(len);
    with_context(PLUGIN, |ctx| {
        // SAFETY: the engine trusts bytecode: a malformed one could break this instance's own
        // linear memory, never the host's. The host passes only bytecode it produced with this
        // module's compile-only context.
        let module = unsafe { Module::load(ctx.clone(), &bytecode) };
        let evaluated = module
            .and_then(|module| module.eval())
            .and_then(|(_, promise)| promise.finish::<()>())
            .map(|()| Vec::new());
        finish(ctx, evaluated)
    })
}
