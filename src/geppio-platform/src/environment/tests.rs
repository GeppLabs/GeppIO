#![cfg(windows)]
use std::path::PathBuf;

use super::*;

/// A value that is there stays, and is not told as added. A name with none, or with an empty one,
/// gets the system's own folder, which has no file at the places the time library looks for below
/// it.
#[test]
fn a_place_without_a_value_gets_the_systems_folder() {
    let names = [
        "GEPPIO_PLATFORM_TEST_PLACE_OWN",
        "GEPPIO_PLATFORM_TEST_PLACE_EMPTY",
        "GEPPIO_PLATFORM_TEST_PLACE_NONE",
    ];
    let [own, empty, none] = names;
    // SAFETY: Windows guards the variables of a process against its other threads.
    unsafe {
        std::env::set_var(own, "mine");
        std::env::set_var(empty, "");
    }
    assert_eq!(windows::point_at_the_system_folder(&names), [empty, none]);
    assert_eq!(std::env::var(own).as_deref(), Ok("mine"));
    assert_eq!(std::env::var_os(empty), std::env::var_os(none));
    let folder = PathBuf::from(std::env::var_os(none).expect("the system's folder"));
    assert!(folder.is_absolute());
    assert!(folder.join("System32").is_dir());
    for file in ["usr/share/zoneinfo/tzdata", "zoneinfo/current/tzdata"] {
        assert!(!folder.join(file).exists(), "{file}");
    }
}

/// The two places are set for the process itself; a program it starts inherits everything else
/// and neither of them.
#[test]
fn a_program_it_starts_does_not_inherit_the_places() {
    for place in TIME_ZONE_PLACES {
        // SAFETY: as above; no other test reads these two names.
        unsafe { std::env::remove_var(place) };
    }
    let before: Vec<OsString> = std::env::vars_os().map(|(name, _)| name).collect();
    guard_time_zone_places();
    for place in TIME_ZONE_PLACES {
        assert!(std::env::var_os(place).is_some(), "{place}");
    }
    let given: Vec<OsString> = inherited().map(|(name, _)| name).collect();
    assert!(before.iter().all(|name| given.contains(name)));
    for place in TIME_ZONE_PLACES {
        assert!(!given.iter().any(|name| name == place), "{place}");
    }
}
