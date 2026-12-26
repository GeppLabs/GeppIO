//! The diagnostics folder's handle ([`Diagnostics`]): the one way to write into the data
//! folder from a thread other than the writer's.
use crate::disk::{Disk, Entry, Listed, RealDisk};
use crate::error::FsError;
use crate::name::FileName;
use crate::path::AbsPath;
use crate::witness::Witness;

use super::{Profile, ProfileFolder};

/// The data folder's diagnostics folder ([`ProfileFolder::Diagnostics`]), written from any
/// thread: for a process that is ending (the crash report), whose failing thread may be the
/// writer's own, and for what is noted there as the application runs. It reaches nothing outside
/// that folder: it creates, lists, inspects and removes files there, and nothing else
/// ([`Profile::diagnostics`]).
#[derive(Clone)]
pub struct Diagnostics<D: Disk = RealDisk> {
    /// A copy of the profile that writes from any thread; never handed out.
    profile: Profile<D>,
}

impl<D: Disk> std::fmt::Debug for Diagnostics<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Diagnostics")
            .field("profile", &self.profile)
            .finish()
    }
}

impl<D: Disk> Diagnostics<D> {
    pub(super) fn new(profile: Profile<D>) -> Self {
        Self { profile }
    }

    /// The folder's path as written.
    pub fn path(&self) -> Result<AbsPath, FsError> {
        self.profile.folder_path(ProfileFolder::Diagnostics)
    }

    /// Creates the new file `name` (the folder is created first when missing) with `bytes`,
    /// flushed and kept.
    pub fn create(&self, name: &FileName, bytes: &[u8]) -> Result<Witness, FsError> {
        self.profile
            .create_in(ProfileFolder::Diagnostics, name, bytes)
    }

    /// Lists the folder one entry at a time to `each`, which returns `false` to stop; nothing
    /// when the folder does not exist.
    pub fn list(
        &self,
        each: &mut dyn FnMut(Result<Listed, FsError>) -> bool,
    ) -> Result<(), FsError> {
        self.profile.list_in(ProfileFolder::Diagnostics, each)
    }

    /// The object `name` in the folder, as itself.
    pub fn entry(&self, name: &FileName) -> Result<Option<Entry>, FsError> {
        self.profile.entry_in(ProfileFolder::Diagnostics, name)
    }

    /// Deletes the file `name` while it is still `expected`.
    pub fn remove(&self, name: &FileName, expected: &Witness) -> Result<(), FsError> {
        self.profile
            .remove_in(ProfileFolder::Diagnostics, name, expected)
    }
}
