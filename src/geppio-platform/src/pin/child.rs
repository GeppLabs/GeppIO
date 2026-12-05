//! Objects directly inside a pinned folder, opened as themselves and checked on their own
//! handle: the opened object's name must be the held folder's current name plus the child's
//! name, so a path that now resolves anywhere else (through a link or junction swapped in
//! above the held folder) is refused instead of answering.
use std::fs::File;

use super::FolderPin;
use crate::identity::Status;

/// Why a child of a pinned folder could not be queried or opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildError {
    /// Nothing is at that name.
    Missing,
    /// The object opened is not directly inside the held folder: its path resolved elsewhere.
    Elsewhere,
    /// The name is not one bare component, or the system refused or failed.
    Failed,
}

/// The [`Status`] of the object `name` (one bare component) directly inside the pinned
/// folder, opened as itself without any access right; `Ok(None)` when nothing is there.
pub fn status_in(pin: &FolderPin, name: &str) -> Result<Option<Status>, ChildError> {
    let name: Vec<u16> = name.encode_utf16().collect();
    #[cfg(windows)]
    {
        match super::windows::status_in(&pin.inner, &name) {
            Err(ChildError::Missing) => Ok(None),
            other => other.map(Some),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (pin, name);
        Err(ChildError::Failed)
    }
}

/// Opens the object `name` (one bare component) directly inside the pinned folder for
/// reading, as itself (a link or junction is never followed) with an identification-only
/// security quality of service, sharing every right.
pub fn open_read_in(pin: &FolderPin, name: &str) -> Result<File, ChildError> {
    let name: Vec<u16> = name.encode_utf16().collect();
    #[cfg(windows)]
    {
        super::windows::open_read_in(&pin.inner, &name).map(File::from)
    }
    #[cfg(not(windows))]
    {
        let _ = (pin, name);
        Err(ChildError::Failed)
    }
}
