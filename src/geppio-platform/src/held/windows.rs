//! The Windows backend of [`super`].
//!
//! The folder is opened as itself with no access right and with every sharing right left to the
//! others. An open without a right takes no part in the checks of sharing, so nobody is refused
//! because of it; what it keeps is the open folder, and with it the folder's number.
//!
//! `GetVolumeInformationByHandleW` asks the held folder itself for its file system's name, with
//! every other answer declined (null). `GetDriveTypeW` is asked by the drive's letter, which that
//! function wants, and only of a path that begins with one.
use core::ffi::c_void;
use std::os::windows::io::{AsHandle as _, AsRawHandle as _, OwnedHandle};

use crate::identity::Identity;
use crate::identity::windows::{SHARE_ALL, expect_folder, open_as_itself, query, status};
use crate::wide::{VERBATIM, WideString};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetVolumeInformationByHandleW(
        file: *mut c_void,
        name: *mut u16,
        name_units: u32,
        serial: *mut u32,
        longest_component: *mut u32,
        flags: *mut u32,
        file_system: *mut u16,
        file_system_units: u32,
    ) -> i32;
    fn GetDriveTypeW(root: *const u16) -> u32;
}

/// `DRIVE_REMOVABLE` and `DRIVE_FIXED`: the drives of this machine that keep what is written.
const DRIVES_HERE: [u32; 2] = [2, 3];
/// The longest name of a file system, `MAX_PATH + 1` units with its terminator, as documented.
const FILE_SYSTEM_UNITS: usize = 261;

/// A folder open without any right, and the path it was opened with.
pub(super) struct Held {
    handle: OwnedHandle,
    path: WideString,
}

/// Opens the folder at `path` as itself when it is a plain directory with identity `expected`.
pub(super) fn hold(path: &WideString, expected: Identity) -> Option<Held> {
    let handle = open_folder(path, expected)?;
    Some(Held {
        handle,
        path: path.clone(),
    })
}

/// The object at `path` opened as itself, when it is the folder `expected` and no link.
fn open_folder(path: &WideString, expected: Identity) -> Option<OwnedHandle> {
    let handle = open_as_itself(path, 0, SHARE_ALL).ok()?;
    let found = status(handle.as_handle())?;
    expect_folder(found, expected).ok().map(|()| handle)
}

/// Whether the numbers of a drive of the kind `drive` with the file system `file_system` stay with
/// their folders for good.
pub(super) fn lasting(file_system: Option<&str>, drive: Option<u32>) -> bool {
    file_system == Some("NTFS") && drive.is_some_and(|kind| DRIVES_HERE.contains(&kind))
}

impl Held {
    pub(super) fn numbers_last(&self) -> bool {
        lasting(self.file_system().as_deref(), drive_type(&self.path))
    }

    pub(super) fn path_leads_here(&self) -> bool {
        let held = query(self.handle.as_handle());
        held.is_some_and(|(held, _)| open_folder(&self.path, held).is_some())
    }

    /// The name of the file system that the folder is in.
    pub(super) fn file_system(&self) -> Option<String> {
        let mut name = [0_u16; FILE_SYSTEM_UNITS];
        // SAFETY: the handle is open while `self` is borrowed. `name` is a live, writable buffer
        // of exactly the units the call is told, within which it writes a terminated name; the
        // documentation lets every other output be null, with a length of 0 for the volume's name.
        let ok = unsafe {
            GetVolumeInformationByHandleW(
                self.handle.as_raw_handle(),
                core::ptr::null_mut(),
                0,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                name.as_mut_ptr(),
                FILE_SYSTEM_UNITS as u32,
            )
        } != 0;
        let end = name.iter().position(|unit| *unit == 0)?;
        ok.then(|| String::from_utf16(&name[..end]).ok()).flatten()
    }
}

/// `GetDriveTypeW` of the drive that `path` begins with; `None` when it begins with none.
pub(super) fn drive_type(path: &WideString) -> Option<u32> {
    let verbatim: Vec<u16> = VERBATIM.encode_utf16().collect();
    let units = path.units();
    let units = units.strip_prefix(verbatim.as_slice()).unwrap_or(units);
    let [letter, colon, slash, ..] = *units else {
        return None;
    };
    let letter_there = u8::try_from(letter).is_ok_and(|letter| letter.is_ascii_alphabetic());
    if !letter_there || [colon, slash] != [u16::from(b':'), u16::from(b'\\')] {
        return None;
    }
    let root = WideString::from_units(&[letter, colon, slash])?;
    // SAFETY: `root` is a live NUL-terminated UTF-16 string (its type guarantees it), which the
    // call only reads.
    Some(unsafe { GetDriveTypeW(root.as_ptr()) })
}
