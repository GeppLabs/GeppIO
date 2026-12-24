//! The Windows backend of [`super`]: opening an object as itself and querying an open handle.
//! The pinned folders ([`crate::pin`]), the listed and the watched ones ([`crate::listing`],
//! [`crate::watch`]) and the guarded reads ([`crate::files`]) use these too.
//! A status ([`status`]) is read from one handle: its identity, attributes and size, its
//! change time and, for a reparse point, its tag, so the values describe one object.
//!
//! An object is opened with `CreateFileW(path, access, share, null, OPEN_EXISTING,
//! FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, null)`: nothing is created or
//! truncated, a link or junction is opened as itself rather than followed, and a folder opens
//! too. The identity queries ask for no access right and share every right with other
//! processes. Each handle is owned by an `OwnedHandle` and closed on every path.
use core::ffi::c_void;
use std::os::windows::io::{
    AsHandle as _, AsRawHandle as _, BorrowedHandle, FromRawHandle as _, OwnedHandle,
};

use super::{Identity, QueryFailed, Stamp, Status, name_surrogate};
use crate::os::last_error;
use crate::wide::WideString;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn GetFileInformationByHandle(file: *mut c_void, info: *mut ByHandleFileInformation) -> i32;
    fn GetFileInformationByHandleEx(
        file: *mut c_void,
        class: i32,
        info: *mut c_void,
        size: u32,
    ) -> i32;
}

/// `FILETIME`: 100 ns intervals since 1601-01-01 UTC, in two halves.
#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

impl FileTime {
    fn ticks(&self) -> u64 {
        (u64::from(self.high) << 32) | u64::from(self.low)
    }
}

/// `BY_HANDLE_FILE_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct ByHandleFileInformation {
    file_attributes: u32,
    creation_time: FileTime,
    last_access_time: FileTime,
    last_write_time: FileTime,
    volume_serial_number: u32,
    file_size_high: u32,
    file_size_low: u32,
    number_of_links: u32,
    file_index_high: u32,
    file_index_low: u32,
}

/// `FILE_BASIC_INFO`.
#[repr(C)]
#[derive(Default)]
struct FileBasicInfo {
    creation_time: u64,
    last_access_time: u64,
    last_write_time: u64,
    change_time: u64,
    file_attributes: u32,
}

/// The system's answers when nothing is at a path.
pub(crate) const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_SHARING_VIOLATION: u32 = 32;
const ERROR_FILE_CORRUPT: u32 = 1392;
const ERROR_CANT_ACCESS_FILE: u32 = 1920;
/// The listing right (`FILE_READ_DATA` on a directory).
pub(crate) const FILE_LIST_DIRECTORY: u32 = 0x1;
pub(crate) const FILE_SHARE_READ: u32 = 0x1;
pub(crate) const FILE_SHARE_WRITE: u32 = 0x2;
pub(crate) const FILE_SHARE_DELETE: u32 = 0x4;
/// Every sharing right left to other processes.
pub(crate) const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
pub(crate) const OPEN_EXISTING: u32 = 3;
pub(crate) const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
pub(crate) const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
pub(crate) const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// `FILE_INFO_BY_HANDLE_CLASS`: `FileBasicInfo`, `FileNameInfo` and `FileAttributeTagInfo`.
const FILE_BASIC_INFO_CLASS: i32 = 0;
const FILE_NAME_INFO_CLASS: i32 = 2;
const FILE_ATTRIBUTE_TAG_INFO_CLASS: i32 = 9;
/// The longest name `FILE_NAME_INFO` can carry, in UTF-16 units.
const NAME_UNITS: usize = 32_768;

/// `CreateFileW(path, access, share, null, disposition, flags, null)`: the new handle, or the
/// system's error code.
pub(crate) fn create_file(
    path: &WideString,
    access: u32,
    share: u32,
    disposition: u32,
    flags: u32,
) -> Result<OwnedHandle, u32> {
    // SAFETY: `path` points to a live NUL-terminated UTF-16 string (its type guarantees the
    // terminator and no interior NUL); null security attributes make the handle
    // non-inheritable and the template is null ("none").
    let raw = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            share,
            core::ptr::null(),
            disposition,
            flags,
            core::ptr::null_mut(),
        )
    };
    // `INVALID_HANDLE_VALUE` is -1; a null handle is never valid either.
    if raw.is_null() || raw as isize == -1 {
        return Err(last_error());
    }
    // SAFETY: any other value is the open handle the call just returned to this function, which
    // nothing else owns; the `OwnedHandle` becomes its only owner and closes it once.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// Opens the object at `path` as itself (a link or junction is not followed; a folder opens
/// too) with `access` and `share`; nothing is created or truncated.
pub(crate) fn open_as_itself(
    path: &WideString,
    access: u32,
    share: u32,
) -> Result<OwnedHandle, u32> {
    create_file(
        path,
        access,
        share,
        OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
    )
}

/// `BY_HANDLE_FILE_INFORMATION` of an open handle.
fn by_handle(handle: BorrowedHandle<'_>) -> Option<ByHandleFileInformation> {
    let mut info = ByHandleFileInformation::default();
    // SAFETY: the borrowed handle is open for the call; `info` is a live, aligned local of the
    // documented `BY_HANDLE_FILE_INFORMATION` layout, which the call fills.
    let ok = unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } != 0;
    ok.then_some(info)
}

/// The identity and `FILE_ATTRIBUTE_*` of an open handle.
pub(crate) fn query(handle: BorrowedHandle<'_>) -> Option<(Identity, u32)> {
    by_handle(handle).map(|info| (identity_of(&info), info.file_attributes))
}

fn identity_of(info: &ByHandleFileInformation) -> Identity {
    Identity {
        volume_serial: info.volume_serial_number,
        file_index: (u64::from(info.file_index_high) << 32) | u64::from(info.file_index_low),
        creation_time: info.creation_time.ticks(),
        links: info.number_of_links,
    }
}

/// Whether two observations are of one object: the same volume, index and creation time. The
/// number of links may differ.
pub(crate) fn same_object(actual: Identity, expected: Identity) -> bool {
    actual.volume_serial == expected.volume_serial
        && actual.file_index == expected.file_index
        && actual.creation_time == expected.creation_time
}

/// Why an open object is not the folder that a caller expects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotThatFolder {
    /// A file, or a link or junction, which is never followed: also the expected folder, once
    /// it was made one in its place, which leaves its identity as it was.
    NotAFolder,
    /// Another folder.
    Replaced,
}

/// Whether the open object with the status `found` is the folder `expected`, and still a
/// folder.
pub(crate) fn expect_folder(found: Status, expected: Identity) -> Result<(), NotThatFolder> {
    if found.stamp.attributes & FILE_ATTRIBUTE_DIRECTORY == 0 || name_surrogate(found.reparse_tag) {
        return Err(NotThatFolder::NotAFolder);
    }
    if !same_object(found.stamp.identity, expected) {
        return Err(NotThatFolder::Replaced);
    }
    Ok(())
}

/// The [`Status`] of an open handle: one `BY_HANDLE_FILE_INFORMATION` (identity, attributes,
/// last write, size), its change time, and its reparse tag when it is a reparse point.
pub(crate) fn status(handle: BorrowedHandle<'_>) -> Option<Status> {
    let info = by_handle(handle)?;
    let change_time = change_time(handle)?;
    let reparse_tag = if info.file_attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        attribute_tag(handle)?.1
    } else {
        0
    };
    Some(Status {
        stamp: Stamp {
            identity: identity_of(&info),
            attributes: info.file_attributes,
            change_time,
        },
        last_write: info.last_write_time.ticks(),
        size: (u64::from(info.file_size_high) << 32) | u64::from(info.file_size_low),
        reparse_tag,
    })
}

/// [`super::file_status`].
pub(crate) fn status_at(path: &WideString) -> Result<Option<Status>, QueryFailed> {
    match open_as_itself(path, 0, SHARE_ALL) {
        Ok(handle) => status(handle.as_handle())
            .map(Some)
            .ok_or(QueryFailed::Other),
        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => Ok(None),
        Err(code) => Err(why(code)),
    }
}

/// Why an open failed with `code`. Only what is known to be about the object itself is a
/// refusal.
pub(super) fn why(code: u32) -> QueryFailed {
    match code {
        ERROR_ACCESS_DENIED
        | ERROR_SHARING_VIOLATION
        | ERROR_FILE_CORRUPT
        | ERROR_CANT_ACCESS_FILE => QueryFailed::Refused,
        _ => QueryFailed::Other,
    }
}

/// `FILE_BASIC_INFO.ChangeTime` of an open handle.
fn change_time(handle: BorrowedHandle<'_>) -> Option<u64> {
    let mut basic = FileBasicInfo::default();
    // SAFETY: the borrowed handle is open; `basic` is a live, aligned local of the documented
    // `FILE_BASIC_INFO` layout and the size passed is its exact size; the call fills it.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FILE_BASIC_INFO_CLASS,
            (&mut basic as *mut FileBasicInfo).cast(),
            core::mem::size_of::<FileBasicInfo>() as u32,
        )
    } != 0;
    ok.then_some(basic.change_time)
}

/// The identity, attributes and change time (`FILE_BASIC_INFO.ChangeTime`) of an open handle.
pub(crate) fn stamp(handle: BorrowedHandle<'_>) -> Option<Stamp> {
    let (identity, attributes) = query(handle)?;
    Some(Stamp {
        identity,
        attributes,
        change_time: change_time(handle)?,
    })
}

/// The volume-relative name of an open handle (`FILE_NAME_INFO`, such as `\proj\a.txt`).
pub(crate) fn handle_name(handle: BorrowedHandle<'_>) -> Option<Vec<u16>> {
    // `FileNameLength` (in bytes) in the first DWORD, then the name; 4-byte aligned.
    let mut buffer = vec![0u32; 1 + NAME_UNITS / 2];
    let size = u32::try_from(buffer.len() * 4).ok()?;
    // SAFETY: the borrowed handle is open; `buffer` is a live, 4-byte aligned allocation of
    // `size` bytes, which the call fills with one `FILE_NAME_INFO`.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FILE_NAME_INFO_CLASS,
            buffer.as_mut_ptr().cast(),
            size,
        )
    } != 0;
    if !ok {
        return None;
    }
    let length = usize::try_from(buffer[0]).ok()? / 2;
    let name: Vec<u16> = buffer[1..]
        .iter()
        .flat_map(|word| {
            let [a, b, c, d] = word.to_ne_bytes();
            [u16::from_ne_bytes([a, b]), u16::from_ne_bytes([c, d])]
        })
        .take(length)
        .collect();
    (name.len() == length).then_some(name)
}

/// `FILE_ATTRIBUTE_TAG_INFO` of an open handle: its attributes and its reparse tag.
pub(crate) fn attribute_tag(handle: BorrowedHandle<'_>) -> Option<(u32, u32)> {
    // `FileAttributes` then `ReparseTag`, two DWORDs.
    let mut info = [0u32; 2];
    // SAFETY: the borrowed handle is open; `info` is a live, aligned buffer of the documented
    // 8-byte `FILE_ATTRIBUTE_TAG_INFO` layout, which the call fills.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FILE_ATTRIBUTE_TAG_INFO_CLASS,
            info.as_mut_ptr().cast(),
            core::mem::size_of::<[u32; 2]>() as u32,
        )
    } != 0;
    ok.then_some((info[0], info[1]))
}
