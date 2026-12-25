//! A folder listed through its own handle ([`list_folder`]): the names of its entries, the
//! [`Status`] of each one asked by its name inside that open folder, without opening it, and a
//! file of it opened to read by its name there ([`FolderListing::open_read`]).
//!
//! What is guaranteed: the folder is opened as itself, with the listing right alone, and is
//! the one the caller expects, still a folder: another program can make an empty one a junction
//! in its place, which keeps its identity, and the folder it is in may go on calling it a
//! folder. Every other program may rename, move or delete it meanwhile, and the entries stay
//! that folder's, whatever its path leads to by then. Nothing is followed, written or recalled,
//! and nothing is read but by the caller, through a file it opened here. A status describes one
//! object and is the one [`crate::file_status`] gives for it: all of it comes from one question
//! about the entry, or from an open of the entry, never from the folder's own copy of its values,
//! which can be late ([`FolderListing::listed_attributes`]).
//!
//! An entry is opened, as [`crate::file_status`] does and by its path, in these cases: it is a
//! link, a junction or not plainly on the volume (a cloud placeholder); the system does not
//! answer about it, or answers about another object than the one the folder named; it may not
//! be opened, which that open then says; it is the first ordinary entry, asked about both ways
//! to compare the two answers; or that comparison showed that the volume's answers are not the
//! ones an open gives. Once the two were equal, the volume's answers are relied on.
//! [`FolderListing::opened`] counts the entries opened. Such an open finds what the path leads
//! to at that moment, so the caller checks the folder's path again at the end, as for any
//! listing by path.
//!
//! What it leaves to the caller: which names to accept (a name comes as its file system has
//! it), and a folder that cannot list so ([`ListRefusal::Unsupported`]), which the standard
//! library lists by its path.
#[cfg(any(windows, test))]
mod records;
#[cfg(windows)]
mod windows;

use std::fs::File;

use crate::identity::{Identity, QueryFailed, Status};
use crate::wide::WideString;

/// Why a folder is not listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListRefusal {
    /// A file, or a link or junction, which is never followed: also the expected folder, once
    /// it was made one in its place.
    NotAFolder,
    /// Another folder than the expected one.
    Replaced,
    /// The folder is the expected one, but it lists only by its path: its file system does not
    /// give the entries' indexes, or another program fills it when it is listed (a cloud
    /// folder). Off Windows, always, with nothing looked at.
    Unsupported,
    /// Nothing is there, or it cannot be opened or read.
    Unavailable,
}

/// A folder open while it lists; dropping it closes the folder.
pub struct FolderListing {
    #[cfg(windows)]
    inner: windows::Listing,
}

/// Opens the folder at `path`, written in full, to list it, when it is the folder `expected`
/// (its number of links is not compared). `Unsupported` is said here, before the first name.
pub fn list_folder(path: &str, expected: Identity) -> Result<FolderListing, ListRefusal> {
    let wide = WideString::path(path).ok_or(ListRefusal::Unavailable)?;
    #[cfg(windows)]
    {
        let inner = windows::Listing::open(&wide, expected)?;
        Ok(FolderListing { inner })
    }
    #[cfg(not(windows))]
    {
        let _ = (wide, expected);
        Err(ListRefusal::Unsupported)
    }
}

impl FolderListing {
    /// The name of the next entry in UTF-16 units, without `.` and `..`; `None` at the end,
    /// and after a failure. An answer of the system that is not what one can be is a failure.
    pub fn next_name(&mut self) -> Option<Result<&[u16], QueryFailed>> {
        #[cfg(windows)]
        {
            self.inner.next_name()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// The folder's own copy of the attributes (`FILE_ATTRIBUTE_*`) of the entry
    /// [`Self::next_name`] gave last, with no question about the entry; 0 when none was named.
    /// They can be late: they may choose whether and how to look at the entry, and prove nothing
    /// about it.
    pub fn listed_attributes(&self) -> u32 {
        #[cfg(windows)]
        {
            self.inner.attributes
        }
        #[cfg(not(windows))]
        {
            0
        }
    }

    /// The status of the entry [`Self::next_name`] gave last, as [`crate::file_status`] gives
    /// it: `Ok(None)` when it is gone, [`QueryFailed`] when it cannot be told, when its name is
    /// not one component, and when no entry was named.
    pub fn status(&mut self) -> Result<Option<Status>, QueryFailed> {
        #[cfg(windows)]
        {
            self.inner.status()
        }
        #[cfg(not(windows))]
        {
            Err(QueryFailed::Other)
        }
    }

    /// The file `name` of this folder, opened to read, whatever the folder's path leads to by now
    /// and with no path to resolve: nothing above the folder, and no link, can lead the open to
    /// another place or another machine. It only reads and shares every right.
    ///
    /// `None` when nothing has that name any more, when what has it may not be read or is a folder
    /// or a junction, and when `name` is not one component. A symbolic link opens as itself, and so
    /// does a file whose content is kept elsewhere, which this does not bring back. So the caller
    /// asks the open file what it is ([`crate::handle_status`]) before it reads.
    ///
    /// Off Windows it is `None` for every name, as [`list_folder`] refuses every folder.
    pub fn open_read(&self, name: &str) -> Option<File> {
        #[cfg(windows)]
        {
            let name: Vec<u16> = name.encode_utf16().collect();
            self.inner.open_read(&name)
        }
        #[cfg(not(windows))]
        {
            let _ = name;
            None
        }
    }

    /// For tests and measurements: how many entries were opened to tell their status: one in an
    /// ordinary folder, a few when its first files are being written, and every one where the
    /// volume's answers by name are not the ones an open gives.
    pub fn opened(&self) -> usize {
        #[cfg(windows)]
        {
            self.inner.opened
        }
        #[cfg(not(windows))]
        {
            0
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, windows))]
mod tests_in_place;
#[cfg(all(test, windows))]
mod tests_measure;
#[cfg(all(test, windows))]
mod tests_read;
#[cfg(test)]
mod tests_records;
