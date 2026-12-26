//! The panic hook on the stack that is left of the plugins' thread where plugin code has the host
//! called at its deepest: it takes a backtrace and writes the report there. Each panic is in a
//! process of its own, this same test program, since a stack that runs out ends its process.

use std::hint::black_box;
use std::io::Write as _;
use std::panic::UnwindSafe;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use geppio_platform::engine::MAX_WASM_STACK;
use geppio_plugin_engine::{HOST_THREAD_STACK, REQUIRED_STACK, stack_for};

use super::*;
use crate::testkit;

/// What the engine keeps for the host below plugin code.
const KEPT: usize = REQUIRED_STACK - MAX_WASM_STACK;

/// Panics once at most `left` bytes of the thread's stack are.
#[inline(never)]
#[expect(clippy::panic, reason = "the defect the tests are about")]
fn down_to(left: usize) -> u8 {
    let frame = black_box([0u8; 256]);
    let limit = geppio_platform::stack_limit().expect("the stack's limit");
    if frame.as_ptr().addr() - limit <= left {
        panic!("a defect of the host");
    }
    down_to(left) ^ black_box(&frame)[0]
}

/// How many reports are in the diagnostics folder.
fn count(reports: &Diagnostics) -> usize {
    let mut written = 0;
    let _ = reports.list(&mut |entry| {
        written += usize::from(entry.is_ok());
        true
    });
    written
}

/// Whether `defect`, on the thread of the plugins called `name`, is a panic, contained there.
fn contained(name: &str, defect: impl FnOnce() -> u8 + Send + UnwindSafe + 'static) -> bool {
    let thread = std::thread::Builder::new()
        .name(name.to_owned())
        .stack_size(HOST_THREAD_STACK)
        .spawn(move || std::panic::catch_unwind(defect).is_err());
    thread.is_ok_and(|thread| thread.join().unwrap_or(false))
}

/// The process of its own: it reads how much stack is to be left, and its data folder. After the
/// plugins' thread the ticker's panics, with stack enough: what comes first in the hook finds the
/// report of the one and not yet that of the other.
#[test]
#[ignore = "run by the other tests here, which tell it what to do"]
fn panics_deep_on_the_plugins_thread() {
    let told: Vec<String> = std::io::stdin().lines().map_while(Result::ok).collect();
    let [left, root] = &told[..] else {
        return;
    };
    let left: usize = left.parse().expect("a number");
    let profile = testkit::real_profile(&PathBuf::from(root));
    let (reports, seen) = (
        profile.diagnostics(),
        Arc::new(AtomicUsize::new(usize::MAX)),
    );
    let found = Arc::clone(&seen);
    let first = move || {
        if std::thread::current().name() == Some(THREADS[1]) {
            found.store(count(&reports), Ordering::SeqCst);
        }
    };
    // Whatever fails here, nobody is shown the application's message, which waits to be closed: the
    // one of a run counts as shown, and the answer is the exit code.
    SHOWN.store(true, Ordering::SeqCst);
    install(first, Some(profile), None);
    let none: Option<u8> = black_box(None);
    let went = contained(THREADS[0], move || down_to(left))
        && contained(THREADS[1], move || none.expect("a defect of the ticker"))
        && seen.load(Ordering::SeqCst) == 1;
    std::process::exit(i32::from(!went));
}

/// Whether the application goes on after a panic of the plugins' thread with `left` bytes of its
/// stack left, and after one of the ticker's, both reports written.
fn goes_on(left: usize) -> bool {
    let root = testkit::Profile::create();
    let name = module_path!().split_once("::").expect("the crate's name").1;
    let mut child = Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", "--ignored"])
        .arg(format!("{name}::panics_deep_on_the_plugins_thread"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("a process of its own");
    let mut told = child.stdin.take().expect("its input");
    write!(told, "{left}\n{}\n", root.0.display()).expect("told");
    drop(told);
    let ended = child.wait().expect("its end");
    ended.success() && count(&testkit::real_profile(&root.0).diagnostics()) == 2
}

/// Of what is kept for the host, the runtime's own frames, into plugin code and out to the host,
/// take a quarter at most, and the import that reads what the plugin sends another, as the engine's
/// tests hold (`tests::deepest`): the hook has the rest.
#[test]
fn a_panic_under_the_deepest_plugin_code_leaves_its_report() {
    let deepest = stack_for(0) - MAX_WASM_STACK - KEPT / 2;
    assert!(goes_on(deepest), "with {deepest} bytes left");
}

/// The least stack the hook needs, printed (`docs/development/testing.md`).
#[test]
#[ignore = "a measurement, run by hand: some of its processes run out of stack"]
fn measure_the_stack_of_the_hook() {
    let (mut not, mut enough) = (0, stack_for(0) - MAX_WASM_STACK);
    assert!(goes_on(enough));
    while enough - not > 2 * 1_024 {
        let half = not.midpoint(enough);
        if goes_on(half) {
            enough = half;
        } else {
            not = half;
        }
    }
    println!("the hook goes on with {enough} bytes left of the stack, not with {not}");
    println!(
        "kept for the host: {KEPT} and a guard of {}",
        stack_for(0) - REQUIRED_STACK
    );
}
