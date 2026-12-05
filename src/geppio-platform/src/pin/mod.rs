//! Writes anchored to a folder held open: [`pin_folder`] holds the receiving folder as itself
//! (it cannot be renamed, moved or deleted while held) and [`pin_child`] a folder directly
//! inside a held one; [`rename_no_replace`] renames a file directly inside it without ever
//! replacing an existing name; [`create_in`] creates a new file there exclusively and holds it
//! as a [`PinnedFile`], which is renamed over its target through its own handle
//! ([`PinnedFile::rename_replace`]) or deleted through it when the write does not commit.
//!
//! What is guaranteed: the identity and name checks run on the handle that is acted on (the
//! file renamed, the file created, the folder held). A name built for the system (a rename's
//! destination, a new file, a child folder) is the held folder's stored path plus one bare
//! name, so the system resolves that path again: the result is then checked on the handles,
//! and a rename that landed anywhere else reports [`RenameOutcome::Unknown`] (the move may
//! have happened), a creation anywhere else is deleted through its own handle, and a child
//! folder anywhere else is refused. The caller's part: after pinning, check that the folder's
//! chain up to its volume is plain (no link or junction), as the Explorer's identity chains
//! do, so that the stored path cannot resolve elsewhere in the first place.
mod file;
#[cfg(windows)]
mod windows;

pub use file::{CreateOutcome, PinnedFile, create_in};

use crate::identity::Identity;
use crate::wide::WideString;

/// A folder held open as itself for the duration of a write: while held it cannot be
/// renamed, moved or deleted, and a rename's source and destination are checked against it.
pub struct FolderPin {
    #[cfg(windows)]
    inner: windows::Folder,
}

/// Holds the folder at `path` (a verbatim path) open without following a link, provided it
/// is a plain directory (not a reparse point) with identity `expected` (same volume, index
/// and creation time), checked on the held handle.
pub fn pin_folder(path: &str, expected: Identity) -> Option<FolderPin> {
    let wide = WideString::path(path)?;
    #[cfg(windows)]
    {
        windows::pin(&wide, expected).map(|inner| FolderPin { inner })
    }
    #[cfg(not(windows))]
    {
        let _ = (wide, expected);
        None
    }
}

/// Holds the folder `name` (one bare component) directly inside the held `parent`, provided
/// it is a plain directory on the parent's volume whose own name, read from its handle, is the
/// parent's current name plus `name`: a chain of held folders stays anchored to its first one
/// even if a link or junction is swapped in above it.
pub fn pin_child(parent: &FolderPin, name: &str) -> Option<FolderPin> {
    let name: Vec<u16> = name.encode_utf16().collect();
    #[cfg(windows)]
    {
        windows::pin_child(&parent.inner, &name).map(|inner| FolderPin { inner })
    }
    #[cfg(not(windows))]
    {
        let _ = (parent, name);
        None
    }
}

/// How a rename ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameOutcome {
    /// Renamed.
    Moved,
    /// The destination name exists (`ERROR_FILE_EXISTS`, `ERROR_ALREADY_EXISTS`): nothing
    /// was replaced.
    Exists,
    /// Refused before anything changed: a new name that is not one bare component, a source
    /// outside the pinned folder, a source that could not be opened for the rename or is no
    /// longer the expected single-link regular file, or the system denied the rename (not
    /// found, access denied, sharing or lock violation).
    Denied,
    /// Any other failure: the outcome cannot be confirmed.
    Unknown,
}

/// Renames the file at `source` (a verbatim path directly inside the pinned folder) to the
/// bare `name` in that same folder, without ever replacing an existing name, and only while
/// `source` is still the file with identity `expected` (same volume, index and creation
/// time, one link, not a directory or reparse point). The source's identity and its name
/// under the pinned folder are checked on the very handle that is renamed; the destination
/// path is the pinned folder's own path plus the bare name, and the renamed handle must end
/// up under the pinned folder's current name (else the outcome is [`RenameOutcome::Unknown`]).
pub fn rename_no_replace(
    pin: &FolderPin,
    source: &str,
    name: &str,
    expected: Identity,
) -> RenameOutcome {
    let Some(source) = WideString::path(source) else {
        return RenameOutcome::Denied;
    };
    let name: Vec<u16> = name.encode_utf16().collect();
    #[cfg(windows)]
    {
        windows::rename_in(&pin.inner, &source, &name, expected)
    }
    #[cfg(not(windows))]
    {
        let _ = (pin, source, name, expected);
        RenameOutcome::Denied
    }
}

#[cfg(test)]
mod tests;
