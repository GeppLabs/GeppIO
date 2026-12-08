use super::*;

#[cfg(not(windows))]
#[test]
fn the_counters_are_unsupported_off_windows() {
    assert_eq!(process_memory(), Err(MemoryError::Unsupported));
}

/// A running process holds memory of its own and some of it in physical memory.
#[cfg(windows)]
#[test]
fn the_own_process_reports_private_bytes_and_a_working_set() {
    let memory = process_memory().expect("the process's memory");
    assert!(memory.private_bytes > 0);
    assert!(memory.working_set_bytes > 0);
}

/// Memory the process commits and writes is counted in both numbers: 64 MiB held and
/// touched raise each by at least half of that (other tests of this binary run meanwhile and
/// hold little).
#[cfg(windows)]
#[test]
fn memory_the_process_holds_is_counted() {
    const HELD: usize = 64 << 20;
    let before = process_memory().expect("the process's memory");
    let mut block = vec![0u8; HELD];
    for byte in block.iter_mut().step_by(4096) {
        *byte = 1;
    }
    let block = std::hint::black_box(block);
    let during = process_memory().expect("the process's memory");
    let half = (HELD / 2) as u64;
    assert!(
        during.private_bytes >= before.private_bytes + half,
        "private bytes {} then {}",
        before.private_bytes,
        during.private_bytes
    );
    assert!(
        during.working_set_bytes >= before.working_set_bytes + half,
        "working set {} then {}",
        before.working_set_bytes,
        during.working_set_bytes
    );
    drop(block);
}
