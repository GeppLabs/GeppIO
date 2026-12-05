//! A new file created inside a pinned folder and held until it is kept or deleted.
use std::fs::File;

use super::{FolderPin, RenameOutcome};
use crate::identity::Identity;

/// How [`create_in`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateOutcome {
    /// The name is taken (also by a link): nothing was created.
    Exists,
    /// Refused before anything existed, or a creation that was not the expected file was
    /// deleted again through its own handle.
    Denied,
    /// The outcome cannot be confirmed.
    Unknown,
}

/// A new file created inside a pinned folder and still held: read, write and delete access,
/// shared for reading only, so while it is held nobody else can write, rename or delete it.
/// Dropped before [`PinnedFile::keep`] or a rename that may have happened, it is deleted
/// through its own handle (never by path).
pub struct PinnedFile {
    file: Option<File>,
    identity: Identity,
    name: String,
    keep: bool,
}

impl PinnedFile {
    pub fn identity(&self) -> Identity {
        self.identity
    }

    /// The open file (`None` only after [`PinnedFile::close`]); reads, writes and seeks work
    /// through a shared reference to it.
    pub fn file(&self) -> Option<&File> {
        self.file.as_ref()
    }

    /// Keeps the file: dropping it then only closes the handle.
    pub fn keep(&mut self) {
        self.keep = true;
    }

    /// Closes the handle (the file is kept or deleted as [`Drop`] decides).
    pub fn close(mut self) {
        self.release();
    }

    /// Deletes the file through its handle (unless it was kept) and closes it; whether the
    /// file is gone.
    pub fn discard(mut self) -> bool {
        !self.keep && self.release()
    }

    /// Closes the handle, deleting the file first unless it is kept; whether a delete that
    /// was due succeeded (`true` when none was due).
    fn release(&mut self) -> bool {
        let Some(file) = self.file.take() else {
            return true;
        };
        #[cfg(windows)]
        let deleted = self.keep || {
            use std::os::windows::io::AsHandle as _;
            super::windows::dispose(file.as_handle())
        };
        #[cfg(not(windows))]
        let deleted = {
            let _ = &file;
            self.keep
        };
        // `file` goes out of scope here: the handle closes after the delete was marked.
        deleted
    }

    /// Renames this file, which must still be directly inside the pinned folder under the
    /// name it was created with, to the bare `name` there, replacing an existing file of that
    /// name (a save's replacement of its target). The checks of
    /// [`super::rename_no_replace`] run on this very handle. Once the rename may have happened
    /// the file is kept (it may be the target now). A read-only or busy target refuses
    /// (`Denied`): nothing was replaced.
    pub fn rename_replace(&mut self, pin: &FolderPin, name: &str) -> RenameOutcome {
        let Some(file) = self.file.as_ref() else {
            return RenameOutcome::Denied;
        };
        let name: Vec<u16> = name.encode_utf16().collect();
        let base: Vec<u16> = self.name.encode_utf16().collect();
        #[cfg(windows)]
        let outcome = {
            use std::os::windows::io::AsHandle as _;
            super::windows::rename_checked(
                &pin.inner,
                file.as_handle(),
                &base,
                &name,
                self.identity,
                true,
            )
        };
        #[cfg(not(windows))]
        let outcome = {
            let _ = (pin, file, name, base);
            RenameOutcome::Denied
        };
        if !matches!(outcome, RenameOutcome::Denied | RenameOutcome::Exists) {
            self.keep = true;
        }
        outcome
    }
}

impl Drop for PinnedFile {
    fn drop(&mut self) {
        self.release();
    }
}

/// Creates the new file `name` (one bare component) inside the pinned folder, exclusively
/// (a link of that name counts as taken), and holds it as a [`PinnedFile`]. The created
/// handle must be a single-link regular file named `name` under the pinned folder's current
/// name; otherwise it is deleted again through its own handle ([`CreateOutcome::Denied`]).
pub fn create_in(pin: &FolderPin, name: &str) -> Result<PinnedFile, CreateOutcome> {
    let wide: Vec<u16> = name.encode_utf16().collect();
    #[cfg(windows)]
    {
        let (file, identity) = super::windows::create(&pin.inner, &wide)?;
        Ok(PinnedFile {
            file: Some(file),
            identity,
            name: name.to_owned(),
            keep: false,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (pin, wide);
        Err(CreateOutcome::Denied)
    }
}
