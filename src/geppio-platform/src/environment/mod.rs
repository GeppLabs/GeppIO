//! The environment of the own process: the variables the application adds to it
//! ([`guard_time_zone_places`]) and what a program it starts inherits ([`inherited`]).
//!
//! While an assistive program is connected, the UI framework writes down the local time of
//! every frame. The first time, its time library looks for time zone files laid out as on
//! another system, in the folders that two variables name. Without them it looks at the root
//! of the current drive, where on Windows any account of the computer may make a folder: the
//! process would open and read a file somebody else chose. Off Windows only the administrator
//! writes at the root, and nothing is done here.
use std::ffi::OsString;
use std::sync::OnceLock;

#[cfg(windows)]
mod windows;

/// The variables that name the folders the time library looks in.
#[cfg_attr(not(windows), allow(dead_code))]
const TIME_ZONE_PLACES: [&str; 2] = ["ANDROID_ROOT", "ANDROID_DATA"];

/// The variables this process added to its own environment.
static ADDED: OnceLock<Vec<&'static str>> = OnceLock::new();

/// Points each of the two places that has no value, or an empty one, at the system's own
/// folder, where only an administrator writes: the time library finds no file there and uses
/// the data built into the program. A value that is there already is the person's own and
/// stays. The application calls it before anything else, so the library cannot have looked yet.
pub fn guard_time_zone_places() {
    #[cfg(windows)]
    ADDED.get_or_init(|| windows::point_at_the_system_folder(&TIME_ZONE_PLACES));
}

/// What a program started by this one inherits: the variables of the process, without the ones
/// it added itself.
pub fn inherited() -> impl Iterator<Item = (OsString, OsString)> {
    let added = ADDED.get().map_or(&[][..], Vec::as_slice);
    std::env::vars_os().filter(move |(name, _)| !added.iter().any(|own| name == own))
}

#[cfg(test)]
mod tests;
