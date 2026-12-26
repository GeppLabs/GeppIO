//! How deep on the native stack plugin code can have an import called, how much of the stack that
//! is left there the import needs, and a defect of the host there: a panic in the import, its hook
//! writing a backtrace. The import is the test's own, in an instance of the real module; the one
//! the engine has is called from it.

use std::backtrace::Backtrace;
use std::cell::Cell;
use std::hint::black_box;
use std::io::Write as _;
use std::panic::{AssertUnwindSafe, PanicHookInfo, catch_unwind, set_hook, take_hook};
use std::process::{Command, Stdio};

use geppio_platform::engine::MAX_WASM_STACK;
use geppio_plugin_api::limits::FRAME_DEPTH;
use geppio_plugin_host::Frames;
use geppio_plugin_host::runtime::TURN_LOG_LINES;
use wasmtime::{Caller, Linker};

use super::*;
use crate::instance::{self, Instance, Mode, State};
use crate::{Limits, REQUIRED_STACK, host_thread, stack_for};

/// What is kept for the host below plugin code.
const KEPT: usize = REQUIRED_STACK - MAX_WASM_STACK;
/// What of it reading one frame may take, at most.
const READS: usize = KEPT / 4;

/// The ways plugin code recurses here, each `deeper` calling itself through another part of the
/// engine. At the deepest level where its call of the host still fits, it logs.
const WAYS: [(&str, &str); 8] = [
    ("a function", "deeper()"),
    ("map", "[0].map(deeper)"),
    ("sort", "[2, 1].sort(deeper)"),
    ("apply", "Reflect.apply(deeper, null, [])"),
    ("toJSON", "JSON.stringify({ toJSON: deeper })"),
    ("toString", "String({ toString: deeper })"),
    ("replace", "'a'.replace(/a/, deeper)"),
    ("a getter", "new Proxy({}, { get: deeper }).x"),
];

/// What the import does on a thread.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Import {
    Admits,
    Panics,
    /// Goes down until at most `left` bytes of the stack are, and has the engine's own import read
    /// the `frame`th of [`deepest_frames`] there.
    Reads {
        frame: usize,
        left: usize,
    },
}

thread_local! {
    static IMPORT: Cell<Import> = const { Cell::new(Import::Admits) };
    /// The least stack that was left as the import was called on this thread.
    static LEAST: Cell<usize> = const { Cell::new(usize::MAX) };
    /// How many frames the engine's own import admitted on this thread.
    static ADMITTED: Cell<usize> = const { Cell::new(0) };
    /// What the hook wrote on this thread, in bytes.
    static WROTE: Cell<usize> = const { Cell::new(0) };
}

/// The bytes between this frame and the lowest address of the thread's stack.
fn left() -> usize {
    let here = 0u8;
    let limit = geppio_platform::stack_limit().expect("the stack's limit");
    std::ptr::from_ref(&here).addr() - limit
}

/// The import that takes a frame, for these tests: it notes how much stack is left, and does what
/// [`IMPORT`] says.
fn send(mut caller: Caller<'_, State>, _: u32, _: u32) -> wasmtime::Result<u32> {
    LEAST.set(LEAST.get().min(left()));
    match IMPORT.get() {
        Import::Admits => Ok(0),
        Import::Panics => panic!("a defect of the import"),
        Import::Reads { frame, left } => {
            let frame = &deepest_frames()[frame];
            let memory = caller.get_export("memory").expect("exported");
            let memory = memory.into_memory().expect("a memory");
            memory.write(&mut caller, 0, frame).expect("written");
            let len = u32::try_from(frame.len()).expect("short");
            let answer = down_to(left, move || instance::send(caller, 0, len))?;
            assert_eq!(answer, 0, "admitted");
            ADMITTED.set(ADMITTED.get() + 1);
            // The code's own memory was written over: it ends here.
            Err(wasmtime::Error::msg("read"))
        }
    }
}

/// Calls `then` once at most `left` bytes of the thread's stack are.
#[inline(never)]
fn down_to<T>(least: usize, then: impl FnOnce() -> T) -> T {
    let frame = black_box([0u8; 256]);
    let given = if left() <= least {
        then()
    } else {
        down_to(least, then)
    };
    black_box(&frame);
    given
}

/// Runs a plugin that recurses by `way` until the engine stops it, on this thread; the bytes of
/// stack between here and its deepest call of the host, none when it made no call.
fn recurse(way: &str) -> usize {
    let deeper = format!("try {{ {way}; }} catch {{ geppio.log.info('deepest'); }} return 0;");
    run(&format!("function deeper() {{ {deeper} }}\ndeeper();"))
}

/// Runs a plugin of `source` on this thread; the bytes of stack between here and its deepest call
/// of the host, none when it made no call.
fn run(source: &str) -> usize {
    let engine = engine();
    let module = engine.pre().module();
    let mut linker = Linker::new(module.engine());
    linker.func_wrap("env", "geppio_send", send).expect("send");
    let clock = |_: Caller<'_, State>| -> f64 { 0.0 };
    linker
        .func_wrap("env", "__rquickjs_host_now_us", clock)
        .expect("the clock");
    let pre = linker.instantiate_pre(module).expect("linked");
    let limits = Limits {
        memory_bytes: 64 * 1_048_576,
        time_ms: 30_000,
    };
    let code = engine.compile(source.as_bytes(), limits).expect("compiled");
    let ticker = engine.ticker();
    let (memory, time) = (limits.memory_bytes, limits.time_ms);
    let mut instance =
        Instance::start(&pre, ticker, Mode::Plugin, memory, time).expect("an instance");
    let prelude = engine.prelude().bytes();
    let set_up = instance.run(ticker, time, |i| i.load_prelude(prelude));
    set_up.expect("the prelude");
    let above = left();
    LEAST.set(usize::MAX);
    // How it ends is the code's: it returns, or the runtime traps it.
    let _ = instance.run(ticker, time, |i| {
        i.deliver(&init(DEFAULTS))?;
        i.start_module(code.bytes())
    });
    above.saturating_sub(LEAST.get())
}

/// On the plugins' thread, whatever way the code recurses, an import is called within what the
/// runtime lets the code use, so what is kept for the host is there.
#[test]
fn an_import_is_never_called_below_the_stack_kept_for_the_host() {
    let thread = host_thread().spawn(|| {
        let depth = |(name, way): &(&'static str, &str)| (*name, recurse(way));
        WAYS.iter().map(depth).collect::<Vec<_>>()
    });
    let depths = thread.expect("the thread").join().expect("it goes on");
    let deepest = depths.iter().map(|(_, depth)| *depth).max();
    assert!(deepest > Some(64 * 1_024), "none is deep: {depths:?}");
    for (name, depth) in depths {
        println!("through {name}: {depth} bytes down");
        // The runtime's own frames, into the code and out to the import, are the host's.
        assert!(depth < MAX_WASM_STACK + KEPT / 4, "{name}: {depth} bytes");
    }
}

/// The frames that take the most stack to read: log lines, which are read as they come, of as many
/// levels as a frame may have, of either kind that holds others.
fn deepest_frames() -> [Vec<u8>; 2] {
    let of = |open: &str, close: &str| {
        let levels = FRAME_DEPTH - 1;
        let (open, close) = (open.repeat(levels), close.repeat(levels));
        format!(r#"{{"type":"log","a":{open}0{close}}}"#).into_bytes()
    };
    [of("[", "]"), of(r#"{"a":"#, "}")]
}

/// They are read as log lines, which one of a level more is not.
#[test]
fn the_deepest_frames_are_read_to_their_end() {
    let logs = |frame: &[u8]| {
        let mut frames = Frames::new();
        for _ in 0..=TURN_LOG_LINES {
            frames.push(frame.to_vec()).expect("within the turn");
        }
        frames.dropped_logs() == 1
    };
    for frame in deepest_frames() {
        assert!(logs(&frame));
        let text = String::from_utf8(frame).expect("text");
        assert!(!logs(text.replace('0', "[0]").as_bytes()));
    }
}

/// The process of its own: it reads how much stack is to be left.
#[test]
#[ignore = "run by the other tests here, which tell it what to do"]
fn reads_deep_on_the_stack() {
    let mut told = String::new();
    let _ = std::io::stdin().read_line(&mut told);
    let Ok(left) = told.trim().parse() else {
        return;
    };
    let thread = host_thread().spawn(move || {
        for frame in 0..deepest_frames().len() {
            IMPORT.set(Import::Reads { frame, left });
            run("geppio.log.info('one');");
        }
        ADMITTED.get()
    });
    let admitted = thread.expect("the thread").join().expect("it goes on");
    println!("admitted: {admitted}");
}

/// Whether the engine's own import reads the deepest frames with `left` bytes of the thread's stack
/// left. It is tried in a process of its own, this same test program, since a stack that runs out
/// ends its process.
fn reads_with(left: usize) -> bool {
    let name = module_path!().split_once("::").expect("the crate's name").1;
    let mut child = Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", "--ignored", "--nocapture"])
        .arg(format!("{name}::reads_deep_on_the_stack"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("a process of its own");
    let mut told = child.stdin.take().expect("its input");
    writeln!(told, "{left}").expect("told");
    drop(told);
    let ended = child.wait_with_output().expect("its end");
    let said = String::from_utf8_lossy(&ended.stdout).contains("admitted: 2");
    ended.status.success() && said
}

/// Reading the deepest frame takes no more than its share of what is kept for the host: the rest
/// is there for a panic in it, as the application's tests of its hook count (`crash`).
#[test]
fn the_deepest_frame_is_read_within_its_share_of_the_stack() {
    let guard = stack_for(0) - REQUIRED_STACK;
    assert!(reads_with(guard + READS));
}

/// The least stack the import needs, printed (`docs/development/testing.md`).
#[test]
#[ignore = "a measurement, run by hand: some of its processes run out of stack"]
fn measure_the_stack_of_the_import() {
    let (mut not, mut enough) = (0, stack_for(0) - MAX_WASM_STACK);
    assert!(reads_with(enough));
    while enough - not > 1_024 {
        let half = not.midpoint(enough);
        if reads_with(half) {
            enough = half;
        } else {
            not = half;
        }
    }
    println!("the import reads the deepest frames with {enough} bytes left, not with {not}");
}

/// Writes a backtrace as the application's hook does, for a panic of a thread of these tests.
fn hook(previous: &(dyn Fn(&PanicHookInfo<'_>) + Send + Sync), info: &PanicHookInfo<'_>) {
    if IMPORT.get() == Import::Panics {
        WROTE.set(Backtrace::force_capture().to_string().len());
    } else {
        previous(info);
    }
}

/// The import panics at its deepest call, on a thread with no more stack than an instance needs:
/// the hook writes its backtrace there, the panic comes out of the engine as one, and the thread
/// goes on.
#[test]
fn a_panic_in_the_deepest_import_is_contained() {
    // Loaded here, where there is room for it.
    drop(engine());
    let previous = take_hook();
    set_hook(Box::new(move |info| hook(&*previous, info)));
    let thread = std::thread::Builder::new()
        .stack_size(stack_for(128 * 1_024))
        .spawn(|| {
            IMPORT.set(Import::Panics);
            let ran = WAYS.map(|(name, way)| {
                let ran = catch_unwind(AssertUnwindSafe(|| recurse(way)));
                (name, ran.is_err(), WROTE.take())
            });
            IMPORT.set(Import::Admits);
            ran
        });
    let ran = thread.expect("the thread").join().expect("it goes on");
    let _ = take_hook();
    let panicked = ran.iter().filter(|(_, panicked, _)| *panicked).count();
    assert!(panicked > WAYS.len() / 2, "{ran:?}");
    for (name, panicked, wrote) in ran {
        assert_eq!(panicked, wrote > 0, "{name}: {wrote} bytes");
    }
}
