//! A folder held open for as long as something said about it holds, and whether the numbers of
//! its drive tell its folders apart for good.
//!
//! An identity ([`Identity`]) has the number that a folder's drive gave it. On some drives that
//! number is another folder's once the first one is gone, or once another drive has its letter:
//! there it tells one folder from another only while that folder is held open, which
//! [`HeldFolder::numbers_last`] says.
//!
//! Holding hinders nobody in the folder ([`hold_folder`]): it is opened without any right over it
//! and shared for all of them, so other programs still list, change, rename and delete it and what
//! is in it. *Limits:* until it is let go, Windows renames none of the folders above it, and does
//! not eject its drive. For a write, where nobody may move the folder meanwhile, there is
//! [`crate::pin`].
#[cfg(windows)]
mod windows;

use crate::identity::Identity;
use crate::wide::WideString;

/// A folder held open; it is let go when this is dropped.
pub struct HeldFolder {
    #[cfg(windows)]
    inner: windows::Held,
}

/// Nothing of the folder.
impl std::fmt::Debug for HeldFolder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldFolder").finish_non_exhaustive()
    }
}

/// Holds the folder at `path`, a drive path, when it is a plain folder with the identity
/// `expected`: the same volume, number and creation time, asked of the open folder. A link is
/// none; a folder that its drive's service keeps in step is one, as everywhere
/// ([`crate::name_surrogate`]).
pub fn hold_folder(path: &str, expected: Identity) -> Option<HeldFolder> {
    let wide = WideString::path(path)?;
    #[cfg(windows)]
    {
        windows::hold(&wide, expected).map(|inner| HeldFolder { inner })
    }
    #[cfg(not(windows))]
    {
        let _ = (wide, expected);
        None
    }
}

impl HeldFolder {
    /// Whether a number of this folder's drive stays with its folder for good, so that an
    /// identity written down today is the same folder's in any later run: its file system is
    /// NTFS, on a drive of this machine. What cannot be asked is a no.
    pub fn numbers_last(&self) -> bool {
        #[cfg(windows)]
        {
            self.inner.numbers_last()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Whether the path it was held at, opened as itself now, still is this folder. It is not
    /// once the folder was moved, deleted or made a link in its place, another took its place, or
    /// its drive is gone.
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

#[cfg(test)]
mod tests;
