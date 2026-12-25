//! The Windows backend of [`super`]: `GetSystemWindowsDirectoryW`, whose answer goes into the
//! process's own environment.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemWindowsDirectoryW(buffer: *mut u16, size: u32) -> u32;
}

/// The units a path of the system's folder takes at most, its terminator included (`MAX_PATH`).
const FOLDER_UNITS: u32 = 260;

/// Gives each of `names` that has no value, or an empty one, the path of the system's folder;
/// the names it gave one to. With no answer from the system nothing changes.
pub(super) fn point_at_the_system_folder(names: &[&'static str]) -> Vec<&'static str> {
    let Some(folder) = system_folder() else {
        return Vec::new();
    };
    let mut added = Vec::new();
    for name in names {
        if std::env::var_os(name).is_none_or(|value| value.is_empty()) {
            // SAFETY: on Windows the variables of a process are read and written through system
            // calls that guard them against its other threads (`SetEnvironmentVariableW`), and
            // the standard library documents this call as sound there from any thread.
            unsafe { std::env::set_var(name, &folder) };
            added.push(*name);
        }
    }
    added
}

fn system_folder() -> Option<OsString> {
    let mut buffer = [0u16; FOLDER_UNITS as usize];
    // SAFETY: the buffer is live and `FOLDER_UNITS` units long, the size the call is told; it
    // writes no more than that, its terminator included, and keeps no pointer.
    let length = unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), FOLDER_UNITS) };
    // The length leaves the terminator out. 0 is a failure, and a longer path than the buffer
    // holds is answered with the size it needs, which is past the buffer's end.
    let units = buffer.get(..usize::try_from(length).ok()?)?;
    (!units.is_empty()).then(|| OsString::from_wide(units))
}
