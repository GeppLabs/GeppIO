use super::*;

#[test]
fn instants_outside_the_system_range_have_no_local_time() {
    assert_eq!(local_time(f64::NAN), None);
    assert_eq!(local_time(f64::INFINITY), None);
    // Before 1601-01-01.
    assert_eq!(local_time(-12_000_000_000_000.0), None);
}

/// A day apart in UTC is a day apart locally too (whatever the time zone), and the hour and
/// minute agree with the full local time.
#[cfg(windows)]
#[test]
fn local_times_are_valid_wall_clock_values() {
    // 2026-07-01 12:00:00 UTC and a day later.
    let noon = 1_782_907_200_000.0;
    let a = local_time(noon).expect("local time");
    let b = local_time(noon + 86_400_000.0).expect("local time");
    assert!((1..=12).contains(&a.month) && (1..=31).contains(&a.day));
    assert!(a.hour < 24 && a.minute < 60 && a.second < 60);
    assert_eq!((a.hour, a.minute), (b.hour, b.minute));
    assert_ne!((a.year, a.month, a.day), (b.year, b.month, b.day));
    assert_eq!(local_hour_minute(noon), Some((a.hour, a.minute)));
}
