//! The plugin engine's module: the JavaScript engine compiled to WebAssembly, one engine
//! runtime and one context per instance of the module, and the prelude (`prelude.js`) that
//! gives a plugin's code the `geppio` global and speaks frames with the host. Built only for
//! `wasm32-unknown-unknown` and run only inside the sandbox (`scripts/engine.sh` builds it);
//! the application embeds it precompiled, pinned by its SHA-256.
//!
//! Exports (`extern "C"`; one instance runs on one thread and the host calls one at a time):
//!
//! - `geppio_input(len) -> ptr`: the input buffer, `len` bytes the host fills before an
//!   operation; null when it cannot be allocated.
//! - `geppio_output_ptr() -> ptr`, `geppio_output_len() -> len`: the last operation's output.
//! - `geppio_init(mode) -> status`: creates the runtime and its context, once, with the
//!   engine's stack limit fixed at [`STACK_BYTES`]. `mode` [`PLUGIN`]: a plugin's context, with
//!   the language's built-ins but no source compilation (no `eval`, no `Function`
//!   constructors); [`COMPILE`]: a compile-only context that turns source into bytecode and
//!   never runs it.
//! - `geppio_compile(len) -> status` (compile-only): the ES module source in the input to
//!   bytecode in the output.
//! - `geppio_compile_prelude() -> status` (compile-only): the prelude, which this module holds,
//!   to bytecode in the output.
//! - `geppio_prelude(len) -> status` (plugin): the prelude's bytecode in the input evaluated,
//!   and set up with the function that sends a frame to the host and the two that look at a value
//!   the plugin sends, one at each member and one at its text.
//! - `geppio_deliver(len) -> status` (plugin): one host frame (JSON) in the input handed to
//!   the prelude, then every job it led to.
//! - `geppio_start(len) -> status` (plugin): the plugin's bytecode in the input evaluated as
//!   its module, then every job it led to. When the module's evaluation settles (in this or a
//!   later delivery), the prelude sends `started` or `startFailed`.
//!
//! Status: [`OK`], [`EXCEPTION`] (the output is the exception's text), [`FAILED`] (the output
//! is the failure's text), [`REFUSED`] (not initialised, initialised twice, or the operation
//! is not the context's). The host treats anything but [`OK`] from a plugin's context as the
//! end of the instance, and none of the text as anything but the plugin's.
//!
//! Imports: `env.geppio_send(ptr, len) -> admission`, the one way out: it hands the host one
//! frame (`0` admitted, `1` too large and not read; the host traps the instance when its turn
//! is full), and only appends to the turn's frames; `env.__rquickjs_host_now_us() -> f64`, the
//! clock the engine's C library reads (`Date.now()`, the seed of `Math.random()`), which the
//! host keeps coarse. Nothing else: no system interface, no file, no network, no environment.

// The module's ABI is C exports, raw buffers the host writes into, and the bytecode loader:
// `unsafe` code that runs only inside the sandbox, where a fault can reach this instance's
// own linear memory and nothing of the host. Each block states why it is sound.
#![allow(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

// This code runs inside the sandbox only.
#[cfg(not(target_arch = "wasm32"))]
compile_error!("the engine's module is built for WebAssembly only");

use std::cell::RefCell;
use std::ffi::{c_char, c_void};

use rquickjs::WriteOptions;
use rquickjs::context::intrinsic;
use rquickjs::convert::Coerced;
use rquickjs::module::Evaluated;
use rquickjs::promise::PromiseState;
use rquickjs::qjs;
use rquickjs::{
    Context, Ctx, Exception, Function, Module, Object, Persistent, Promise, Runtime, Value,
};

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn geppio_send(ptr: *const u8, len: usize) -> u32;
}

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

/// `geppio_send`'s answer for a frame the host did not take.
const NOT_ADMITTED: u32 = 1;

/// The engine's own stack limit: half the module's 256 KiB stack, so deep recursion is the
/// code's `RangeError` and never a fault of the module.
pub const STACK_BYTES: usize = 128 * 1_024;

/// The prelude's source.
const PRELUDE: &str = include_str!("prelude.js");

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

/// The names modules have in their bytecode and their errors.
const MODULE_NAME: &str = "plugin";
const PRELUDE_NAME: &str = "prelude";

/// What the prelude's setup gave back, kept across calls.
struct Prelude {
    deliver: Persistent<Function<'static>>,
    started: Persistent<Function<'static>>,
    start_failed: Persistent<Function<'static>>,
}

struct State {
    // Field order: what holds values of the context drops before the context, and the
    // context before the runtime.
    prelude: Option<Prelude>,
    module: Option<Persistent<Promise<'static>>>,
    begun: bool,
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

/// Runs `operation` with the state when it was initialised in `mode`.
fn with_state(mode: u32, operation: impl FnOnce(&mut State) -> i32) -> i32 {
    STATE.with(|state| match state.borrow_mut().as_mut() {
        Some(state) if state.mode == mode => operation(state),
        _ => {
            set_output(b"not this context's operation");
            REFUSED
        }
    })
}

/// Runs every pending job: what a delivery led to, until nothing is left (a job that threw
/// rejects its own promise and the rest go on).
fn drain(ctx: &Ctx<'_>) {
    while ctx.drain_jobs().is_err() {}
}

/// When the module's evaluation settled, tells the prelude, once.
fn settle(state: &mut State) -> rquickjs::Result<()> {
    let Some(module) = state.module.clone() else {
        return Ok(());
    };
    let Some(prelude) = state.prelude.as_ref() else {
        return Ok(());
    };
    let (started, start_failed) = (prelude.started.clone(), prelude.start_failed.clone());
    let settled = state.ctx.with(|ctx| -> rquickjs::Result<bool> {
        let promise = module.restore(&ctx)?;
        match promise.state() {
            PromiseState::Pending => Ok(false),
            PromiseState::Resolved => {
                started.restore(&ctx)?.call::<_, ()>(())?;
                Ok(true)
            }
            PromiseState::Rejected => {
                let reason = match promise.result::<Value>() {
                    Some(Err(rquickjs::Error::Exception)) => ctx.catch(),
                    _ => Value::new_undefined(ctx.clone()),
                };
                start_failed.restore(&ctx)?.call::<_, ()>((reason,))?;
                Ok(true)
            }
        }
    })?;
    if settled {
        state.module = None;
        state.ctx.with(|ctx| drain(&ctx));
    }
    Ok(())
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
pub extern "C" fn geppio_init(mode: u32) -> i32 {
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
    rt.set_max_stack_size(STACK_BYTES);
    let ctx = if mode == COMPILE {
        Context::custom::<CompileIntrinsics>(&rt)
    } else {
        Context::custom::<PluginIntrinsics>(&rt)
    };
    match ctx {
        Ok(ctx) => {
            let raw = ctx.with(|ctx| ctx.as_raw().as_ptr());
            // SAFETY: `raw` is the live context just made, on this instance's one thread; the
            // call only stores the two functions in its runtime.
            unsafe {
                qjs::JS_SetModuleLoaderFunc(
                    qjs::JS_GetRuntime(raw),
                    Some(refuse_module),
                    None,
                    std::ptr::null_mut(),
                )
            };
            STATE.with(|state| {
                *state.borrow_mut() = Some(State {
                    prelude: None,
                    module: None,
                    begun: false,
                    ctx,
                    _rt: rt,
                    mode,
                })
            });
            set_output(b"");
            OK
        }
        Err(error) => {
            set_output(error.to_string().as_bytes());
            FAILED
        }
    }
}

/// Refuses every module a module asks for, by its name: an import never resolves, the
/// prelude's own module included, statically (the source does not compile) or dynamically
/// (the promise rejects).
unsafe extern "C" fn refuse_module(
    ctx: *mut qjs::JSContext,
    _base: *const c_char,
    name: *const c_char,
    _opaque: *mut c_void,
) -> *mut c_char {
    // SAFETY: the engine calls this with its live context and the module's name as a C string;
    // the format takes exactly that one string. The thrown error is what the import fails with.
    unsafe { qjs::JS_ThrowReferenceError(ctx, c"could not load module '%s'".as_ptr(), name) };
    std::ptr::null_mut()
}

/// `source`, an ES module named `name`, to bytecode (compile-only context).
fn compile(name: &str, source: Vec<u8>) -> i32 {
    with_state(COMPILE, |state| {
        state.ctx.with(|ctx| {
            let options = WriteOptions {
                strip_source: true,
                ..Default::default()
            };
            let bytecode =
                Module::declare(ctx.clone(), name, source).and_then(|module| module.write(options));
            finish(&ctx, bytecode)
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_compile(len: usize) -> i32 {
    compile(MODULE_NAME, take_input(len))
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_compile_prelude() -> i32 {
    compile(PRELUDE_NAME, PRELUDE.as_bytes().to_vec())
}

/// Loads `bytecode` as a module and evaluates it: the module and its evaluation's promise.
fn evaluate<'js>(
    ctx: &Ctx<'js>,
    bytecode: &[u8],
) -> rquickjs::Result<(Module<'js, Evaluated>, Promise<'js>)> {
    // SAFETY: the engine trusts bytecode: a malformed one could break this instance's own
    // linear memory, never the host's. The host passes only bytecode it produced with this
    // module's compile-only context.
    let module = unsafe { Module::load(ctx.clone(), bytecode) }?;
    module.eval()
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_prelude(len: usize) -> i32 {
    let bytecode = take_input(len);
    with_state(PLUGIN, |state| {
        if state.prelude.is_some() {
            set_output(b"the prelude is set up already");
            return REFUSED;
        }
        let made = state.ctx.with(|ctx| {
            let result = evaluate(&ctx, &bytecode).and_then(|(module, promise)| {
                promise.finish::<()>()?;
                let setup: Function = module.get("setup")?;
                let send = Function::new(ctx.clone(), send)?;
                let scan = Function::new(ctx.clone(), scan)?;
                let given: Object = setup.call((send, plain(&ctx)?, scan))?;
                let deliver: Function = given.get("deliver")?;
                let started: Function = given.get("started")?;
                let start_failed: Function = given.get("startFailed")?;
                Ok(Prelude {
                    deliver: Persistent::save(&ctx, deliver),
                    started: Persistent::save(&ctx, started),
                    start_failed: Persistent::save(&ctx, start_failed),
                })
            });
            match result {
                Ok(prelude) => Ok(prelude),
                Err(error) => Err(finish(&ctx, Err(error))),
            }
        });
        match made {
            Ok(prelude) => {
                state.prelude = Some(prelude);
                set_output(b"");
                OK
            }
            Err(status) => status,
        }
    })
}

/// The replacer the prelude gives to the language's JSON serialization: it gives each member
/// back, and throws at one that a value sent to the host may not hold and that its text would not
/// show: a number that is not finite, which is written as null; a number, string or boolean in an
/// object of its own, which is written as if it had none; and a JSON text to be written as it
/// stands, which no other look would reach. It is native because it looks at every member of
/// every value, within the time of the delivery that sends them.
fn plain<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Function<'js>> {
    let object: Function = ctx.globals().get("Object")?;
    let json: Object = ctx.globals().get("JSON")?;
    let as_it_stands: Function = json.get("rawJSON")?;
    let refused = [
        class_of(&object.call((0,))?),
        class_of(&object.call(("",))?),
        class_of(&object.call((false,))?),
        class_of(&as_it_stands.call(("0",))?),
    ];
    Function::new(
        ctx.clone(),
        move |_key: Value<'js>, member: Value<'js>| -> rquickjs::Result<Value<'js>> {
            if member.as_float().is_some_and(|number| !number.is_finite())
                || refused.contains(&class_of(&member))
            {
                let ctx = member.ctx();
                return Err(Exception::throw_type(ctx, "not a value JSON can carry"));
            }
            Ok(member)
        },
    )
}

/// What [`scan`] finds in a value's text: nothing that the host could not read.
const READABLE: u32 = 0;
/// A lone surrogate, or too many levels.
const UNREADABLE: u32 = 1;
/// Too many parts.
const TOO_MANY: u32 = 2;

/// Whether the host can read `text`, a value as the language's JSON serialization wrote it: with at
/// most `levels` lists and objects one in another, and at most `parts` values, every list, object
/// and scalar, as the contract's strict reader counts them. It is native, as [`plain`] is.
fn scan(text: rquickjs::String<'_>, levels: u32, parts: u32) -> rquickjs::Result<u32> {
    let text = text.to_cstring()?;
    let mut rest = text.as_bytes().iter();
    let (mut level, mut count) = (0, 1);
    while let Some(byte) = rest.next() {
        match byte {
            b'"' => {
                while let Some(byte) = rest.next() {
                    match byte {
                        b'"' => break,
                        // A lone surrogate is written by its number, and nothing else begins so.
                        b'\\' if rest.as_slice().starts_with(b"ud") => return Ok(UNREADABLE),
                        b'\\' => {
                            rest.next();
                        }
                        _ => {}
                    }
                }
            }
            b'[' | b'{' => {
                level += 1;
                if level > levels {
                    return Ok(UNREADABLE);
                }
                // The first part in it; a comma stands before each other.
                if !matches!(rest.as_slice().first(), Some(b']' | b'}')) {
                    count += 1;
                }
            }
            b']' | b'}' => level -= 1,
            b',' => count += 1,
            _ => {}
        }
        if count > parts {
            return Ok(TOO_MANY);
        }
    }
    Ok(READABLE)
}

/// The engine's class of an object; no object's of any other value.
fn class_of(value: &Value<'_>) -> qjs::JSClassID {
    // SAFETY: `value` is a live value of this instance's context; the call only reads its tag
    // and, of an object, its class.
    unsafe { qjs::JS_GetClassID(value.as_raw()) }
}

/// The prelude's way out: one frame to the host; the host's admission. It throws nothing, since the
/// prelude counts what it sent once this returned: a frame that cannot be made (a lone surrogate,
/// which the prelude lets into none, or no memory left) is told as one not admitted.
fn send(frame: rquickjs::String<'_>) -> u32 {
    let Ok(frame) = frame.to_cstring().and_then(|frame| frame.validate()) else {
        return NOT_ADMITTED;
    };
    let frame = frame.as_str();
    // SAFETY: the import reads exactly `frame.len()` bytes at `frame.as_ptr()`, a live string
    // of this instance's memory, and keeps no pointer after it returns.
    unsafe { geppio_send(frame.as_ptr(), frame.len()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_deliver(len: usize) -> i32 {
    let frame = take_input(len);
    with_state(PLUGIN, |state| {
        let Some(deliver) = state.prelude.as_ref().map(|p| p.deliver.clone()) else {
            set_output(b"no prelude");
            return REFUSED;
        };
        let Ok(text) = String::from_utf8(frame) else {
            set_output(b"a frame that is not UTF-8");
            return FAILED;
        };
        let status = state.ctx.with(|ctx| {
            let delivered = deliver
                .restore(&ctx)
                .and_then(|deliver| deliver.call::<_, ()>((text,)));
            let status = finish(&ctx, delivered.map(|()| Vec::new()));
            drain(&ctx);
            status
        });
        if status != OK {
            return status;
        }
        match settle(state) {
            Ok(()) => OK,
            Err(error) => state.ctx.with(|ctx| finish(&ctx, Err(error))),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn geppio_start(len: usize) -> i32 {
    let bytecode = take_input(len);
    with_state(PLUGIN, |state| {
        if state.begun || state.prelude.is_none() {
            set_output(b"started already, or no prelude");
            return REFUSED;
        }
        state.begun = true;
        let start_failed = state.prelude.as_ref().map(|p| p.start_failed.clone());
        let evaluated = state.ctx.with(|ctx| match evaluate(&ctx, &bytecode) {
            Ok((_, promise)) => Ok(Some(Persistent::save(&ctx, promise))),
            Err(rquickjs::Error::Exception) => {
                // The module could not be linked or threw before it was a promise.
                let reason = ctx.catch();
                let told = start_failed
                    .ok_or(rquickjs::Error::Unknown)
                    .and_then(|failed| failed.restore(&ctx))
                    .and_then(|failed| failed.call::<_, ()>((reason,)));
                match told {
                    Ok(()) => Ok(None),
                    Err(error) => Err(finish(&ctx, Err(error))),
                }
            }
            Err(error) => Err(finish(&ctx, Err(error))),
        });
        match evaluated {
            Ok(module) => state.module = module,
            Err(status) => return status,
        }
        state.ctx.with(|ctx| drain(&ctx));
        match settle(state) {
            Ok(()) => OK,
            Err(error) => state.ctx.with(|ctx| finish(&ctx, Err(error))),
        }
    })
}
