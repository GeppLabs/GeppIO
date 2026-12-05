//! The Windows backend of [`super`]: the held folder, the checked handle rename and the
//! exclusive creation.
//!
//! A folder is held open as itself with the listing right and without sharing delete access,
//! so it cannot be renamed, moved or deleted while held, after checking on that handle that it
//! is a plain directory (not a reparse point) with the expected identity.
//!
//! A rename opens the source as itself with the `DELETE` right (which a rename needs, and which
//! fails with a sharing violation while another process holds the file without
//! `FILE_SHARE_DELETE`), checks on that very handle that it is still the expected single-link
//! regular file (same volume, index and creation time, not a directory and not a reparse point)
//! whose own name is the held folder's name plus the source's, and only then renames that
//! handle with `SetFileInformationByHandle(FileRenameInfo)`. Win32 refuses a `RootDirectory`
//! there (`ERROR_INVALID_PARAMETER`), so the destination is the held folder's path plus the
//! bare name, built here; afterwards the renamed handle's name must be the held folder's
//! current name plus the new name, or the outcome is unconfirmed. The rename buffer is built on
//! the heap with its exact length.
//!
//! A removal opens the file as itself with `DELETE` the same way, runs the same checks on that
//! handle and marks it for deletion through it (`FileDispositionInfo`).
//!
//! A child's status or read opens `held path + name` as itself and checks, on the opened
//! handle, that its name is the held folder's current name plus the child's name.
//!
//! A creation calls `CreateFileW(path, GENERIC_READ | GENERIC_WRITE | DELETE, FILE_SHARE_READ,
//! null, CREATE_NEW, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, null)`: an existing
//! name (a link included) fails, nothing is opened or truncated, and while the handle is held
//! nobody else can write, rename or delete the file. That handle must be a single-link regular
//! file on the held folder's volume whose own name is the held folder's current name plus the
//! new name; otherwise it is deleted through itself
//! (`SetFileInformationByHandle(FileDispositionInfo)`).
//!
//! A child folder is held the same way and checked against its held parent: same volume, and
//! its own name is the parent's current name plus the child's, so a chain of held folders is
//! anchored to its first one whatever happens to the paths above it.
use core::ffi::c_void;
use std::fs::File;
use std::os::windows::io::{AsHandle as _, AsRawHandle as _, BorrowedHandle, OwnedHandle};

use super::{ChildError, CreateOutcome, RemoveOutcome, RenameOutcome};
use crate::identity::windows::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, SHARE_ALL,
    create_file, handle_name, open_as_itself, query, status,
};
use crate::identity::{Identity, Status};
use crate::wide::WideString;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetFileInformationByHandle(
        file: *mut c_void,
        class: i32,
        info: *const c_void,
        size: u32,
    ) -> i32;
    fn CompareStringOrdinal(
        first: *const u16,
        first_length: i32,
        second: *const u16,
        second_length: i32,
        ignore_case: i32,
    ) -> i32;
}

/// Creates only when the name is free (a link of that name counts as taken).
const CREATE_NEW: u32 = 1;
/// `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`: a server behind the path can never
/// impersonate the application.
const SECURITY_SQOS_PRESENT: u32 = 0x0010_0000;
const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
/// The standard right a rename or a delete needs.
const DELETE: u32 = 0x0001_0000;
/// The listing right (`FILE_READ_DATA` on a directory).
const FILE_LIST_DIRECTORY: u32 = 0x1;
/// `FILE_INFO_BY_HANDLE_CLASS::FileRenameInfo` and `FileDispositionInfo`.
const FILE_RENAME_INFO: i32 = 3;
const FILE_DISPOSITION_INFO: i32 = 4;
const SEPARATOR: u16 = b'\\' as u16;
/// `CompareStringOrdinal`'s answer for equal strings (`CSTR_EQUAL`); 0 is a failure.
const CSTR_EQUAL: i32 = 2;

/// A held folder: its handle, the path it was opened with, its volume-relative name read from
/// the handle, and its volume's serial number.
pub(crate) struct Folder {
    handle: OwnedHandle,
    path: Vec<u16>,
    name: Vec<u16>,
    volume: u32,
}

/// Opens the folder at `path` as itself, held (listing right, no delete sharing), with its
/// identity, when it is a plain directory (not a reparse point).
fn hold(path: &WideString) -> Option<(OwnedHandle, Identity)> {
    let handle = open_as_itself(
        path,
        FILE_LIST_DIRECTORY,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
    )
    .ok()?;
    let (identity, attributes) = query(handle.as_handle())?;
    let plain = attributes & FILE_ATTRIBUTE_DIRECTORY != 0
        && attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0;
    plain.then_some((handle, identity))
}

/// Holds the folder at `path` when it is a plain directory with identity `expected`.
pub(crate) fn pin(path: &WideString, expected: Identity) -> Option<Folder> {
    let (handle, actual) = hold(path)?;
    if !same_object(actual, expected) {
        return None;
    }
    let name = handle_name(handle.as_handle())?;
    Some(Folder {
        handle,
        path: path.units().to_vec(),
        name,
        volume: actual.volume_serial,
    })
}

/// Holds the folder `name` (one bare component) directly inside the held `parent`: a plain
/// directory on the parent's volume whose own name, read from its handle, is the parent's
/// current name plus `name`. A path that resolves anywhere else (through a link or junction
/// swapped in above the parent) is refused.
pub(crate) fn pin_child(parent: &Folder, name: &[u16]) -> Option<Folder> {
    if !bare(name) {
        return None;
    }
    let path = WideString::from_units(&joined(&parent.path, name))?;
    let (handle, identity) = hold(&path)?;
    let own = handle_name(handle.as_handle())?;
    let folder = handle_name(parent.handle.as_handle())?;
    let inside = identity.volume_serial == parent.volume
        && same_name(&folder, &parent.name)
        && same_name(&own, &joined(&parent.name, name));
    inside.then(|| Folder {
        handle,
        path: path.units().to_vec(),
        name: own,
        volume: identity.volume_serial,
    })
}

impl Folder {
    /// The held folder's identity, from its own handle.
    pub(crate) fn identity(&self) -> Option<Identity> {
        query(self.handle.as_handle()).map(|(identity, _)| identity)
    }

    /// The held folder's current volume-relative name, from its own handle.
    pub(crate) fn volume_name(&self) -> Option<String> {
        String::from_utf16(&handle_name(self.handle.as_handle())?).ok()
    }

    /// Whether the held folder's current volume-relative name is `name`.
    pub(crate) fn named(&self, name: &[u16]) -> bool {
        handle_name(self.handle.as_handle()).is_some_and(|own| same_name(&own, name))
    }

    /// Whether the path it was held at, opened as itself now, is this folder.
    pub(crate) fn path_leads_here(&self) -> bool {
        let Some(path) = WideString::from_units(&self.path) else {
            return false;
        };
        let Ok(handle) = open_as_itself(&path, 0, SHARE_ALL) else {
            return false;
        };
        match (query(handle.as_handle()), self.identity()) {
            (Some((found, _)), Some(held)) => same_object(found, held),
            _ => false,
        }
    }

    /// Whether the open `handle` is named this folder's current name plus `name`, while this
    /// folder still has the name it was held with.
    fn holds(&self, handle: BorrowedHandle<'_>, name: &[u16]) -> bool {
        match (handle_name(handle), handle_name(self.handle.as_handle())) {
            (Some(child), Some(folder)) => {
                same_name(&folder, &self.name) && same_name(&child, &joined(&folder, name))
            }
            _ => false,
        }
    }
}

/// Opens the child `name` of the held folder as itself with `access` and `flags`, checked to
/// be directly inside it.
fn open_child(
    pin: &Folder,
    name: &[u16],
    access: u32,
    flags: u32,
) -> Result<OwnedHandle, ChildError> {
    if !bare(name) {
        return Err(ChildError::Failed);
    }
    let path = WideString::from_units(&joined(&pin.path, name)).ok_or(ChildError::Failed)?;
    let handle =
        create_file(&path, access, SHARE_ALL, OPEN_EXISTING, flags).map_err(|code| match code {
            2 | 3 => ChildError::Missing,
            _ => ChildError::Failed,
        })?;
    if pin.holds(handle.as_handle(), name) {
        Ok(handle)
    } else {
        Err(ChildError::Elsewhere)
    }
}

/// The status of the child `name` of the held folder, opened as itself without access.
pub(crate) fn status_in(pin: &Folder, name: &[u16]) -> Result<Status, ChildError> {
    let handle = open_child(
        pin,
        name,
        0,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
    )?;
    status(handle.as_handle()).ok_or(ChildError::Failed)
}

/// The child `name` of the held folder opened for reading as itself, with an
/// identification-only security quality of service.
pub(crate) fn open_read_in(pin: &Folder, name: &[u16]) -> Result<OwnedHandle, ChildError> {
    open_child(
        pin,
        name,
        GENERIC_READ,
        FILE_FLAG_OPEN_REPARSE_POINT | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
    )
}

/// Same volume, index and creation time.
fn same_object(actual: Identity, expected: Identity) -> bool {
    actual.volume_serial == expected.volume_serial
        && actual.file_index == expected.file_index
        && actual.creation_time == expected.creation_time
}

/// `parent` + `\` + `child` (no doubled separator after a volume root).
fn joined(parent: &[u16], child: &[u16]) -> Vec<u16> {
    let mut out = parent.to_vec();
    if out.last() != Some(&SEPARATOR) {
        out.push(SEPARATOR);
    }
    out.extend_from_slice(child);
    out
}

/// Whether two UTF-16 names are the same for the file system: the system's ordinal comparison
/// ignoring case (`CompareStringOrdinal`, the case mapping names compare by), on the raw units,
/// so an unpaired surrogate is never merged with another.
pub(super) fn same_name(a: &[u16], b: &[u16]) -> bool {
    let (Ok(a_length), Ok(b_length)) = (i32::try_from(a.len()), i32::try_from(b.len())) else {
        return false;
    };
    // SAFETY: both slices are live for the call and each length is its exact number of UTF-16
    // units, so the call reads no terminator and nothing past them; TRUE ignores case.
    let order = unsafe { CompareStringOrdinal(a.as_ptr(), a_length, b.as_ptr(), b_length, 1) };
    order == CSTR_EQUAL
}

/// One bare component: not empty, no NUL, separator, `:`, `.` or `..`.
fn bare(name: &[u16]) -> bool {
    let dot = u16::from(b'.');
    !name.is_empty()
        && !name
            .iter()
            .any(|&u| u == 0 || u == SEPARATOR || u == u16::from(b'/') || u == u16::from(b':'))
        && name != [dot]
        && name != [dot, dot]
}

/// Renames the file at `source` (directly inside the held folder) to the bare `name` there,
/// replacing an existing file of that name only when `replace`.
pub(crate) fn rename_in(
    pin: &Folder,
    source: &WideString,
    name: &[u16],
    expected: Identity,
    replace: bool,
) -> RenameOutcome {
    // The new name is one bare component, and the source is a direct child of the held
    // folder, both by its path and by its handle's name.
    if !bare(name) {
        return RenameOutcome::Denied;
    }
    let prefix = joined(&pin.path, &[]);
    let Some(base) = source
        .units()
        .strip_prefix(prefix.as_slice())
        .filter(|base| bare(base))
    else {
        return RenameOutcome::Denied;
    };
    // Nothing can have changed before the handle is open and checked.
    let Ok(handle) = open_as_itself(source, DELETE, SHARE_ALL) else {
        return RenameOutcome::Denied;
    };
    rename_checked(pin, handle.as_handle(), base, name, expected, replace)
}

/// Whether the open `handle` is the single-link regular file `expected` named `base`
/// directly inside the held folder.
fn expected_child(
    pin: &Folder,
    handle: BorrowedHandle<'_>,
    base: &[u16],
    expected: Identity,
) -> bool {
    let Some((actual, attributes)) = query(handle) else {
        return false;
    };
    same_object(actual, expected)
        && actual.links == 1
        && attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == 0
        && handle_name(handle).is_some_and(|n| same_name(&n, &joined(&pin.name, base)))
}

/// Deletes the file `name` (one bare component) directly inside the held folder through its
/// own handle, opened as itself with `DELETE` and checked first.
pub(crate) fn remove_in(pin: &Folder, name: &[u16], expected: Identity) -> RemoveOutcome {
    if !bare(name) {
        return RemoveOutcome::Denied;
    }
    let Some(path) = WideString::from_units(&joined(&pin.path, name)) else {
        return RemoveOutcome::Denied;
    };
    let Ok(handle) = open_as_itself(&path, DELETE, SHARE_ALL) else {
        return RemoveOutcome::Denied;
    };
    if !expected_child(pin, handle.as_handle(), name, expected) {
        return RemoveOutcome::Denied;
    }
    // The delete is marked on this handle; nothing else was changed when marking fails.
    if dispose(handle.as_handle()) {
        RemoveOutcome::Removed
    } else {
        RemoveOutcome::Denied
    }
}

/// Renames the open `handle` (DELETE access), which must be the single-link regular file
/// `expected` named `base` directly inside the held folder, to the bare `name` there,
/// replacing an existing file of that name only when `replace`.
pub(crate) fn rename_checked(
    pin: &Folder,
    handle: BorrowedHandle<'_>,
    base: &[u16],
    name: &[u16],
    expected: Identity,
    replace: bool,
) -> RenameOutcome {
    if !bare(name) || !bare(base) || !expected_child(pin, handle, base, expected) {
        return RenameOutcome::Denied;
    }
    // The destination is the held folder's own path plus the bare name, built here; the
    // folder stays held meanwhile and the landing is verified on the handles below.
    let Some(buffer) = rename_info(&joined(&pin.path, name), replace) else {
        return RenameOutcome::Denied;
    };
    let Ok(size) = u32::try_from(buffer.len() * 8) else {
        return RenameOutcome::Denied;
    };
    // SAFETY: the borrowed handle is open with DELETE access; `buffer` is a live, 8-byte
    // aligned allocation of `size` bytes holding a complete `FILE_RENAME_INFO` (header and the
    // NUL-terminated name), which the call only reads.
    let ok = unsafe {
        SetFileInformationByHandle(
            handle.as_raw_handle(),
            FILE_RENAME_INFO,
            buffer.as_ptr().cast(),
            size,
        )
    } != 0;
    if !ok {
        return match crate::os::last_error() {
            80 | 183 => RenameOutcome::Exists,
            2 | 3 | 5 | 32 | 33 => RenameOutcome::Denied,
            _ => RenameOutcome::Unknown,
        };
    }
    // The renamed file, by its own handle, is the new name inside the held folder, by the
    // folder's handle; anything else is reported as unconfirmed.
    let landed = match (handle_name(handle), handle_name(pin.handle.as_handle())) {
        (Some(file), Some(folder)) => {
            same_name(&folder, &pin.name) && same_name(&file, &joined(&folder, name))
        }
        _ => false,
    };
    if landed {
        RenameOutcome::Moved
    } else {
        RenameOutcome::Unknown
    }
}

/// `FILE_RENAME_INFO` for `destination` (a full path without NUL) in an 8-byte aligned buffer:
/// the `ReplaceIfExists`/`Flags` union (its first byte is the `ReplaceIfExists` BOOLEAN; zero
/// never replaces), the pointer-aligned `RootDirectory` (null: `FileName` is a full path), the
/// name's length in bytes without its NUL, then the name and its NUL.
fn rename_info(destination: &[u16], replace: bool) -> Option<Vec<u64>> {
    let pointer = core::mem::size_of::<*mut c_void>();
    let length = u32::try_from(destination.len() * 2).ok()?;
    let offset = 2 * pointer + 4;
    let mut bytes = vec![0u8; offset + (destination.len() + 1) * 2];
    bytes[0] = u8::from(replace);
    bytes[2 * pointer..2 * pointer + 4].copy_from_slice(&length.to_ne_bytes());
    for (i, unit) in destination.iter().enumerate() {
        bytes[offset + 2 * i..offset + 2 * i + 2].copy_from_slice(&unit.to_ne_bytes());
    }
    let mut aligned = vec![0u64; bytes.len().div_ceil(8)];
    for (word, chunk) in aligned.iter_mut().zip(bytes.chunks(8)) {
        let mut eight = [0u8; 8];
        eight[..chunk.len()].copy_from_slice(chunk);
        *word = u64::from_ne_bytes(eight);
    }
    Some(aligned)
}

/// Creates the new file `name` (one bare component) inside the held folder and checks it.
pub(crate) fn create(pin: &Folder, name: &[u16]) -> Result<(File, Identity), CreateOutcome> {
    if !bare(name) {
        return Err(CreateOutcome::Denied);
    }
    let path = WideString::from_units(&joined(&pin.path, name)).ok_or(CreateOutcome::Denied)?;
    let handle = create_file(
        &path,
        GENERIC_READ | GENERIC_WRITE | DELETE,
        FILE_SHARE_READ,
        CREATE_NEW,
        FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
    )
    .map_err(|code| match code {
        80 | 183 => CreateOutcome::Exists,
        2 | 3 | 5 | 19 | 32 | 33 | 123 | 206 => CreateOutcome::Denied,
        _ => CreateOutcome::Unknown,
    })?;
    let checked = query(handle.as_handle()).filter(|(identity, attributes)| {
        identity.links == 1
            && identity.volume_serial == pin.volume
            && attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == 0
    });
    let placed = match (
        handle_name(handle.as_handle()),
        handle_name(pin.handle.as_handle()),
    ) {
        (Some(file), Some(folder)) => {
            same_name(&folder, &pin.name) && same_name(&file, &joined(&pin.name, name))
        }
        _ => false,
    };
    match checked {
        Some((identity, _)) if placed => Ok((File::from(handle), identity)),
        _ if dispose(handle.as_handle()) => Err(CreateOutcome::Denied),
        _ => Err(CreateOutcome::Unknown),
    }
}

/// Deletes the file behind the open `handle` (DELETE access) when its last handle closes.
pub(crate) fn dispose(handle: BorrowedHandle<'_>) -> bool {
    // `FILE_DISPOSITION_INFO`: one BOOLEAN, `DeleteFile`.
    let delete: u8 = 1;
    // SAFETY: the borrowed handle is open with DELETE access; `delete` is a live one-byte
    // `FILE_DISPOSITION_INFO`, which the call only reads.
    unsafe {
        SetFileInformationByHandle(
            handle.as_raw_handle(),
            FILE_DISPOSITION_INFO,
            (&delete as *const u8).cast(),
            1,
        ) != 0
    }
}
