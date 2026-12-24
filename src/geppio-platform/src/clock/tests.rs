use super::*;

#[test]
fn the_monotonic_clock_never_goes_back() {
    let clock = MonotonicClock::new();
    let mut last = clock.elapsed_us();
    for _ in 0..1_000 {
        let now = clock.elapsed_us();
        assert!(now >= last);
        last = now;
    }
}

/// A thread that computes has used processor time for it; one that sleeps has used little. The
/// system counts that time at its own ticks, and a loaded machine may give the thread too little
/// of a round for one to count: it computes again then, each round measured by itself.
#[cfg(windows)]
#[test]
fn the_threads_processor_time_counts_computation_not_sleep() {
    let used = |run: &dyn Fn()| {
        let before = thread_processor_us().expect("processor time");
        run();
        thread_processor_us().expect("processor time") - before
    };
    let slept = used(&|| std::thread::sleep(std::time::Duration::from_millis(200)));
    assert!(slept < 100_000, "{slept} us while asleep");
    let compute = || {
        let start = std::time::Instant::now();
        let mut x = 0u64;
        while start.elapsed() < std::time::Duration::from_millis(300) {
            x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(7));
        }
    };
    // Generous: a tenth of what the round took.
    let counted = (0..100).any(|_| used(&compute) > 30_000);
    assert!(counted, "no round of 300 ms showed 30 ms of computing");
}
