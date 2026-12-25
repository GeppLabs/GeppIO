//! The identity of a file system object ([`Identity`]), its stamp ([`Stamp`]) and its status
//! ([`Status`]: the stamp, the last write, the size and the reparse tag), read by path
//! ([`file_identity`], [`file_stamp`], [`file_status`]: the object is opened as itself, without
//! any access right, so a link or junction answers for itself and is never followed) or from a
//! file the caller already opened ([`handle_identity`], [`handle_stamp`], [`handle_status`]: a
//! path replaced after the open cannot answer for it). The Explorer's navigation grant, the
//! documents and the profile files freeze identities and compare them later to detect a swap.
use std::fs::File;

#[cfg(windows)]
pub(crate) mod windows;

use crate::wide::WideString;

/// The native identity of a file system object (`BY_HANDLE_FILE_INFORMATION`): the volume's
/// serial number, the object's file index on that volume, its creation time and its number of
/// hard links.
///
/// Two observations with equal identities name the same object only as far as the file system
/// keeps file indexes unique:
///
/// - **NTFS**: an object keeps its index until it is deleted; an index may be given to a new
///   object after that, which the creation time guards against.
/// - **ReFS**: object ids are 128 bits wide, and the 64-bit index read here is not guaranteed
///   to be unique on the volume.
/// - **FAT and exFAT**: the index derives from the entry's place in its folder, so it can
///   change when the entry is renamed or moved and can be reused; creation times are coarse.
/// - **Network shares**: the server reports the values, with the guarantees of its own file
///   system.
///
/// Volume serial numbers are 32 bits and can repeat between volumes (a cloned disk). The
/// limit and why the identity is not widened are recorded in `docs/architecture/security.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub volume_serial: u32,
    /// `nFileIndexHigh:nFileIndexLow`.
    pub file_index: u64,
    /// `ftCreationTime` in 100 ns intervals since 1601-01-01 UTC.
    pub creation_time: u64,
    /// `nNumberOfLinks`.
    pub links: u32,
}

/// The identity, attributes and change time of a file system object: the witness the
/// remembered-project file and the reads compare on a path and on its open handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub identity: Identity,
    /// `FILE_ATTRIBUTE_*`.
    pub attributes: u32,
    /// `FILE_BASIC_INFO.ChangeTime`: any metadata or content change moves it.
    pub change_time: u64,
}

/// What one open of an object reports ([`file_status`], [`handle_status`]): its [`Stamp`], its
/// last write time, its size in bytes and, for a reparse point, its reparse tag (0 otherwise).
/// Every value is read from the same handle, so they describe one object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub stamp: Stamp,
    /// `ftLastWriteTime` in 100 ns intervals since 1601-01-01 UTC.
    pub last_write: u64,
    /// `nFileSizeHigh:nFileSizeLow`.
    pub size: u64,
    /// `FILE_ATTRIBUTE_TAG_INFO.ReparseTag` of a reparse point; 0 for any other object.
    pub reparse_tag: u32,
}

/// Why a status query failed. A missing object is not a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryFailed {
    /// The object is there, and the system does not let this process ask about it: its rights do
    /// not allow it, a program keeps it to itself, or it is damaged.
    Refused,
    /// Any other failure, such as a machine without resources or a device that does not answer:
    /// it says nothing about the object.
    Other,
}

/// `FILE_ATTRIBUTE_DIRECTORY`.
pub const DIRECTORY: u32 = 0x10;
/// `FILE_ATTRIBUTE_REPARSE_POINT`.
pub const REPARSE_POINT: u32 = 0x400;
/// A file whose content is not plainly on the volume: a reparse point, or offline
/// (`OFFLINE`), recall-on-open or recall-on-data-access content. A search reads none, and neither
/// does the opening of what it found: both ask for the status before they read, so no filter driver
/// redirects or recalls one for them. A listed file that a person opens is read wherever its
/// content is kept ([`crate::open_read_granted`]).
pub const NOT_LOCAL: u32 = REPARSE_POINT | 0x1000 | 0x0004_0000 | 0x0040_0000;

/// `IsReparseTagNameSurrogate`: the reparse point names another object.
pub fn name_surrogate(tag: u32) -> bool {
    tag & 0x2000_0000 != 0
}

/// The identity of the object at `path`, opened as itself (a link or junction is not
/// followed) and without any access right; `None` when it cannot be queried.
pub fn file_identity(path: &str) -> Option<Identity> {
    let wide = WideString::path(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle as _;
        let handle = windows::open_as_itself(&wide, 0, windows::SHARE_ALL).ok()?;
        windows::query(handle.as_handle()).map(|(identity, _)| identity)
    }
    #[cfg(not(windows))]
    {
        let _ = wide;
        None
    }
}

/// The identity of a file the caller opened (`fstat`): the same fields as [`file_identity`],
/// read from the handle itself.
pub fn handle_identity(file: &File) -> Option<Identity> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle as _;
        windows::query(file.as_handle()).map(|(identity, _)| identity)
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        None
    }
}

/// The [`Stamp`] of the object at `path`, opened as itself without any access right.
pub fn file_stamp(path: &str) -> Option<Stamp> {
    let wide = WideString::path(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle as _;
        let handle = windows::open_as_itself(&wide, 0, windows::SHARE_ALL).ok()?;
        windows::stamp(handle.as_handle())
    }
    #[cfg(not(windows))]
    {
        let _ = wide;
        None
    }
}

/// The [`Stamp`] of a file the caller opened, read from the handle itself.
pub fn handle_stamp(file: &File) -> Option<Stamp> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle as _;
        windows::stamp(file.as_handle())
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        None
    }
}

/// The [`Status`] of the object at `path`, opened as itself (a link or junction answers for
/// itself and is never followed) without any access right, sharing every right. `Ok(None)`
/// when nothing is at the path (`ERROR_FILE_NOT_FOUND` or `ERROR_PATH_NOT_FOUND`); any other
/// failure, and a path with a NUL, is [`QueryFailed`].
pub fn file_status(path: &str) -> Result<Option<Status>, QueryFailed> {
    let wide = WideString::path(path).ok_or(QueryFailed::Other)?;
    #[cfg(windows)]
    {
        windows::status_at(&wide)
    }
    #[cfg(not(windows))]
    {
        let _ = wide;
        Err(QueryFailed::Other)
    }
}

/// The [`Status`] of a file the caller opened, read from the handle itself.
pub fn handle_status(file: &File) -> Option<Status> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle as _;
        windows::status(file.as_handle())
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        None
    }
}

#[cfg(test)]
mod tests;
