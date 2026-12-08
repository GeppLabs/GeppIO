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

/// A thread that computes for a while has used processor time for it; one that sleeps has
/// used little.
#[cfg(windows)]
#[test]
fn the_threads_processor_time_counts_computation_not_sleep() {
    let before = thread_processor_us().expect("processor time");
    std::thread::sleep(std::time::Duration::from_millis(200));
    let slept = thread_processor_us().expect("processor time") - before;
    assert!(slept < 100_000, "{slept} us while asleep");
    let start = std::time::Instant::now();
    let mut x = 0u64;
    while start.elapsed() < std::time::Duration::from_millis(300) {
        x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(7));
    }
    let computed = thread_processor_us().expect("processor time") - before - slept;
    // Generous: a loaded machine may give the thread only part of the 300 ms.
    assert!(computed > 30_000, "{computed} us while computing");
}
