//! What loading the engine costs, printed by tests that are run by hand, each alone in its process
//! and on an optimised build (`docs/development/testing.md`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use geppio_platform::process_memory;
use miniz_oxide::deflate::compress_to_vec;

use crate::calls::rewrite;
use crate::packed::{MODULE_BYTES, PACKED, load, unpack};
use crate::{Engine, host_thread};

const ROUNDS: usize = 21;

/// The private memory of this process, in bytes.
fn private() -> i64 {
    let memory = process_memory().expect("the memory");
    i64::try_from(memory.private_bytes).expect("a size")
}

/// What `work` gives, and the most private memory while it ran.
fn peak<T>(work: impl FnOnce() -> T) -> (T, i64) {
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let mut most = 0;
            while !done.load(Ordering::Acquire) {
                most = most.max(private());
            }
            most
        });
        let given = work();
        done.store(true, Ordering::Release);
        (given, watch.join().expect("it ends"))
    })
}

/// The median and the range of what `one` takes.
fn timed(what: &str, mut one: impl FnMut()) {
    let mut took: Vec<Duration> = (0..ROUNDS)
        .map(|_| {
            let from = Instant::now();
            one();
            from.elapsed()
        })
        .collect();
    took.sort();
    let (least, median, most) = (took[0], took[ROUNDS / 2], took[ROUNDS - 1]);
    println!("{what}: {median:?} ({least:?} to {most:?})");
}

/// The first load of a process, which is the one a person waits for, by itself; then its parts,
/// many times.
#[test]
#[ignore = "a measurement, run by hand, alone in its process, on an optimised build"]
fn measure_loading_the_engine() {
    let measured = host_thread().spawn(|| {
        println!("packed: {} bytes of {MODULE_BYTES}", PACKED.len());
        let before = private();
        let from = Instant::now();
        let engine = Engine::load().expect("an engine");
        println!(
            "the first Engine::load of the process: {:?}",
            from.elapsed()
        );
        println!("private, loaded: {:+}", private() - before);
        drop(engine);
        println!("private, dropped: {:+}", private() - before);
        let before = private();
        let (engine, most) = peak(Engine::load);
        println!("private, at most while it loads: {:+}", most - before);
        drop(engine);

        timed("unpacking", || drop(unpack(PACKED)));
        let mut module = unpack(PACKED).expect("unpacked");
        timed("of it, the calls", || rewrite(&mut module, true));
        timed("unpacking, the pin and the runtime", || drop(load(PACKED)));
        timed("Engine::load", || drop(Engine::load().expect("an engine")));
    });
    measured.expect("the thread").join().expect("measured");
}

/// What the build script chose among: the levels of the compressor, over the module as it is and
/// with its calls rewritten.
#[test]
#[ignore = "a measurement, run by hand"]
fn measure_what_the_build_script_packs() {
    let module = unpack(PACKED).expect("unpacked");
    let mut calls = module.clone();
    rewrite(&mut calls, false);
    for (what, bytes) in [("as it is", module), ("calls rewritten", calls)] {
        for level in [6, 9, 10] {
            let from = Instant::now();
            let packed = compress_to_vec(&bytes, level).len();
            println!(
                "{what}, level {level}: {packed} bytes in {:?}",
                from.elapsed()
            );
        }
    }
}
