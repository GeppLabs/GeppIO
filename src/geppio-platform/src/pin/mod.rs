//! Writes anchored to a folder held open: [`pin_folder`] holds the receiving folder as itself
//! (it cannot be renamed, moved or deleted while held) and [`pin_child`] a folder directly
//! inside a held one; [`rename_no_replace`] renames a file directly inside it without ever
//! replacing an existing name, and [`rename_replace`] replacing one; [`remove_in`] deletes a
//! file there through its own handle; [`create_in`] creates a new file there exclusively and
//! holds it as a [`PinnedFile`], which is renamed over its target through its own handle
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
mod child;
mod file;
#[cfg(windows)]
mod windows;

pub use child::{ChildError, open_read_in, status_in};
pub use file::{CreateOutcome, PinnedFile, create_in};
#[cfg(all(test, windows))]
pub(crate) use windows::dispose;

use crate::identity::Identity;
use crate::wide::WideString;

/// A folder held open as itself for the duration of a write: while held it cannot be
/// renamed, moved or deleted, and a rename's source and destination are checked against it.
pub struct FolderPin {
    #[cfg(windows)]
    inner: windows::Folder,
}

impl FolderPin {
    /// The identity of the held folder, read from its own handle.
    pub fn identity(&self) -> Option<Identity> {
        #[cfg(windows)]
        {
            self.inner.identity()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// The held folder's current name on its volume, read from its own handle (such as
    /// `\Users\x\proj`); `None` when it cannot be read or is not Unicode.
    pub fn volume_name(&self) -> Option<String> {
        #[cfg(windows)]
        {
            self.inner.volume_name()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Whether the held folder's current name on its volume is `name`, compared as the file
    /// system compares names.
    pub fn named(&self, name: &str) -> bool {
        #[cfg(windows)]
        {
            self.inner.named(&name.encode_utf16().collect::<Vec<u16>>())
        }
        #[cfg(not(windows))]
        {
            let _ = name;
            false
        }
    }

    /// Whether the path the folder was held at still leads to it: that path, opened as
    /// itself now, is the held folder (same volume, index and creation time).
    pub fn path_leads_here(&self) -> bool {
        #[cfg(windows)]
        {
            self.inner.path_leads_here()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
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
    rename(pin, source, name, expected, false)
}

/// [`rename_no_replace`], except that an existing file named `name` is replaced (a
/// read-only or busy one refuses, `Denied`, and nothing is replaced).
pub fn rename_replace(
    pin: &FolderPin,
    source: &str,
    name: &str,
    expected: Identity,
) -> RenameOutcome {
    rename(pin, source, name, expected, true)
}

fn rename(
    pin: &FolderPin,
    source: &str,
    name: &str,
    expected: Identity,
    replace: bool,
) -> RenameOutcome {
    let Some(source) = WideString::path(source) else {
        return RenameOutcome::Denied;
    };
    let name: Vec<u16> = name.encode_utf16().collect();
    #[cfg(windows)]
    {
        windows::rename_in(&pin.inner, &source, &name, expected, replace)
    }
    #[cfg(not(windows))]
    {
        let _ = (pin, source, name, expected, replace);
        RenameOutcome::Denied
    }
}

/// How [`remove_in`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoveOutcome {
    /// The file was deleted (it goes when its last handle closes).
    Removed,
    /// Refused before anything changed: a name that is not one bare component, a file that
    /// could not be opened to be deleted (missing, busy, access denied) or that is no longer
    /// the expected single-link regular file directly inside the pinned folder.
    Denied,
}

/// Deletes the file `name` (one bare component) directly inside the pinned folder, only while
/// it is still the single-link regular file `expected` (same volume, index and creation time,
/// not a directory or reparse point). The file is opened as itself with the right to delete
/// it; its identity and its name under the pinned folder are checked on that handle, and it is
/// deleted through that handle, never by path.
pub fn remove_in(pin: &FolderPin, name: &str, expected: Identity) -> RemoveOutcome {
    let name: Vec<u16> = name.encode_utf16().collect();
    #[cfg(windows)]
    {
        windows::remove_in(&pin.inner, &name, expected)
    }
    #[cfg(not(windows))]
    {
        let _ = (pin, name, expected);
        RemoveOutcome::Denied
    }
}

#[cfg(test)]
mod tests;
