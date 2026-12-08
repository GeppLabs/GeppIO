use super::*;

/// Sixteen draws are not all the same (a fixed or failing generator would be).
#[cfg(windows)]
#[test]
fn the_system_gives_random_numbers() {
    let draws: Vec<u64> = (0..16)
        .map(|_| random_u64().expect("the system's generator"))
        .collect();
    assert!(draws.iter().any(|draw| *draw != draws[0]));
}

#[cfg(not(windows))]
#[test]
fn off_windows_there_is_no_generator() {
    assert_eq!(random_u64(), None);
}
