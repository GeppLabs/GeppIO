//! The data folder ([`Profile`]): the only folder the application keeps its own files in,
//! either the owner's `%APPDATA%\GeppLabs\GeppIO` or a validated disposable test folder
//! ([`locate`]), with its layout as typed names ([`ProfileFile`], [`ProfileFolder`]).
//!
//! Every operation resolves the folder the system gives (`%APPDATA%` or the temp folder) and
//! holds it, then holds each of the application's own folders below it as a plain folder
//! directly inside the one before (a link, junction or other reparse point is refused; an
//! owner's missing folder is created first when the operation writes), and acts on one name
//! inside the last one. The data folder's identity is fixed by the first operation that finds
//! it; a later operation that finds another folder there fails ([`FsError::Changed`]). That
//! first operation also removes the unique staging files an interrupted write left there
//! (a bounded number, plain files only). Writes replace a file atomically
//! ([`crate::atomic`]).
mod layout;
pub mod locate;

use std::sync::{Arc, OnceLock};

pub use layout::{ProfileFile, ProfileFolder};
pub use locate::{Location, ProfileKind};

use crate::atomic::{self, Expect};
use crate::disk::{Contents, Disk, Entry, Kind, Listed, ListedName, RealDisk};
use crate::error::FsError;
use crate::name::FileName;
use crate::path::AbsPath;
use crate::witness::{Identity, Witness, same_object};

/// The most staging files a process removes from the data folder when it first finds it.
const SWEEP: usize = 16;

/// The data folder (see the module documentation). Clones share the identity the first
/// operation fixed.
#[derive(Clone)]
pub struct Profile<D: Disk = RealDisk> {
    disk: D,
    location: Location,
    path: AbsPath,
    established: Arc<OnceLock<Identity>>,
}

impl<D: Disk> std::fmt::Debug for Profile<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Profile")
            .field("path", &self.path)
            .field("kind", &self.location.kind)
            .finish()
    }
}

/// Two profiles are equal when they are the same location.
impl<D: Disk> PartialEq for Profile<D> {
    fn eq(&self, other: &Self) -> bool {
        self.location == other.location
    }
}

impl<D: Disk> Profile<D> {
    /// The data folder at a validated location.
    pub fn new(disk: D, location: Location) -> Result<Self, FsError> {
        let path = location.path()?;
        Ok(Self {
            disk,
            location,
            path,
            established: Arc::new(OnceLock::new()),
        })
    }

    /// The data folder's path as written.
    pub fn path(&self) -> &AbsPath {
        &self.path
    }

    pub fn kind(&self) -> ProfileKind {
        self.location.kind
    }

    /// Where a file of the layout is, as written (for a message; operations never take it).
    pub fn file_path(&self, file: ProfileFile) -> Result<AbsPath, FsError> {
        self.path.join(&file.file_name()?)
    }

    /// Where a folder of the layout is, as written.
    pub fn folder_path(&self, folder: ProfileFolder) -> Result<AbsPath, FsError> {
        self.path.join(&folder.file_name()?)
    }

    /// Runs `act` on the held data folder; `None` when it does not exist and is not created.
    fn with_folder<T>(
        &self,
        create: bool,
        act: impl FnOnce(&D::Held) -> Result<T, FsError>,
    ) -> Result<Option<T>, FsError> {
        let base = self.disk.canonical(&self.location.base)?;
        let entry = self.disk.status(&base)?.ok_or(FsError::Missing)?;
        entry.plain_folder()?;
        let mut chain = vec![self.disk.hold(&base, &entry.witness.identity)?];
        let creates = create && self.location.kind == ProfileKind::Owner;
        for part in &self.location.parts {
            let parent = chain.last().ok_or(FsError::Io)?;
            match self.disk.entry(parent, part)? {
                Some(entry) => entry.plain_folder()?,
                None if creates => match self.disk.create_folder(parent, part) {
                    Ok(()) | Err(FsError::Exists) => {}
                    Err(error) => return Err(error),
                },
                None => return Ok(None),
            }
            let child = self.disk.hold_child(parent, part)?;
            chain.push(child);
        }
        let folder = chain.last().ok_or(FsError::Io)?;
        let identity = self.disk.held_identity(folder);
        // The first operation fixes the identity; only it clears what an interrupted
        // process left behind.
        let first = self.established.set(identity).is_ok();
        if !self
            .established
            .get()
            .is_some_and(|fixed| same_object(fixed, &identity))
        {
            return Err(FsError::Changed);
        }
        if first {
            self.sweep(folder);
        }
        act(folder).map(Some)
    }

    /// Removes up to [`SWEEP`] unique staging files ([`atomic::is_unique_staging`]) an
    /// interrupted write left in the data folder: plain single-link files only, each while it
    /// is the file found. Anything else is left alone, and a failure is ignored.
    fn sweep(&self, folder: &D::Held) {
        let Ok(listing) = self.disk.list(folder) else {
            return;
        };
        let leftovers: Vec<FileName> = listing
            .filter_map(Result::ok)
            .filter(|listed| listed.kind == Kind::File)
            .filter_map(|listed| match listed.name {
                ListedName::Text(name) if atomic::is_unique_staging(&name) => {
                    FileName::new(&name).ok()
                }
                _ => None,
            })
            .take(SWEEP)
            .collect();
        for name in leftovers {
            if let Ok(Some(entry)) = self.disk.entry(folder, &name)
                && entry.plain_file().is_ok()
            {
                let _ = self.disk.remove(folder, &name, &entry.witness);
            }
        }
    }

    /// Runs `act` on the held folder `folder` of the layout; `None` when it does not exist
    /// and is not created.
    fn with_subfolder<T>(
        &self,
        folder: ProfileFolder,
        create: bool,
        act: impl FnOnce(&D::Held) -> Result<T, FsError>,
    ) -> Result<Option<T>, FsError> {
        let name = folder.file_name()?;
        let found = self.with_folder(create, |profile| {
            match self.disk.entry(profile, &name)? {
                Some(entry) => entry.plain_folder()?,
                None if create => match self.disk.create_folder(profile, &name) {
                    Ok(()) | Err(FsError::Exists) => {}
                    Err(error) => return Err(error),
                },
                None => return Ok(None),
            }
            let held = self.disk.hold_child(profile, &name)?;
            act(&held).map(Some)
        })?;
        Ok(found.flatten())
    }

    /// The file `file`, as itself; `None` when absent.
    pub fn entry(&self, file: ProfileFile) -> Result<Option<Entry>, FsError> {
        let name = file.file_name()?;
        Ok(self
            .with_folder(false, |folder| self.disk.entry(folder, &name))?
            .flatten())
    }

    /// Reads `file` whole, refusing it above `limit` bytes; `None` when absent.
    pub fn read(&self, file: ProfileFile, limit: usize) -> Result<Option<Contents>, FsError> {
        let name = file.file_name()?;
        Ok(self
            .with_folder(false, |folder| self.disk.read(folder, &name, limit))?
            .flatten())
    }

    /// Replaces `file` with `bytes` atomically, while it is still what `expect` says; the
    /// data folder is created first when missing (the owner's).
    pub fn write(
        &self,
        file: ProfileFile,
        bytes: &[u8],
        expect: &Expect,
        limit: usize,
    ) -> Result<Witness, FsError> {
        let (name, staging) = (file.file_name()?, file.staging()?);
        self.with_folder(true, |folder| {
            atomic::write(&self.disk, folder, &name, bytes, expect, &staging, limit)
        })?
        .ok_or(FsError::Missing)
    }

    /// Creates `file` new with `bytes` (never over an existing name), flushed, read back and
    /// kept.
    pub fn create(&self, file: ProfileFile, bytes: &[u8]) -> Result<Witness, FsError> {
        let name = file.file_name()?;
        self.with_folder(true, |folder| {
            let staged = self.disk.create(folder, &name, bytes)?;
            self.disk.keep(folder, staged)
        })?
        .ok_or(FsError::Missing)
    }

    /// Renames `from`, while it is still `expected`, to `to` (an existing `to` is replaced
    /// only when `replace`).
    pub fn rename(
        &self,
        from: ProfileFile,
        expected: &Witness,
        to: ProfileFile,
        replace: bool,
    ) -> Result<(), FsError> {
        self.rename_to(from, expected, &to.file_name()?, replace)
    }

    /// Renames `from`, while it is still `expected`, to the name `to` beside it.
    pub fn rename_to(
        &self,
        from: ProfileFile,
        expected: &Witness,
        to: &FileName,
        replace: bool,
    ) -> Result<(), FsError> {
        let name = from.file_name()?;
        self.with_folder(false, |folder| {
            self.disk.rename(folder, &name, expected, to, replace)
        })?
        .ok_or(FsError::Missing)
    }

    /// Deletes `file` while it is still `expected`.
    pub fn remove(&self, file: ProfileFile, expected: &Witness) -> Result<(), FsError> {
        let name = file.file_name()?;
        self.with_folder(false, |folder| self.disk.remove(folder, &name, expected))?
            .ok_or(FsError::Missing)
    }

    /// Creates the new file `name` inside `folder` (created first when missing) with `bytes`,
    /// flushed and kept.
    pub fn create_in(
        &self,
        folder: ProfileFolder,
        name: &FileName,
        bytes: &[u8],
    ) -> Result<Witness, FsError> {
        self.with_subfolder(folder, true, |held| {
            let staged = self.disk.create(held, name, bytes)?;
            self.disk.keep(held, staged)
        })?
        .ok_or(FsError::Missing)
    }

    /// The object `name` inside `folder`, as itself.
    pub fn entry_in(
        &self,
        folder: ProfileFolder,
        name: &FileName,
    ) -> Result<Option<Entry>, FsError> {
        Ok(self
            .with_subfolder(folder, false, |held| self.disk.entry(held, name))?
            .flatten())
    }

    /// Deletes the file `name` inside `folder` while it is still `expected`.
    pub fn remove_in(
        &self,
        folder: ProfileFolder,
        name: &FileName,
        expected: &Witness,
    ) -> Result<(), FsError> {
        self.with_subfolder(folder, false, |held| self.disk.remove(held, name, expected))?
            .ok_or(FsError::Missing)
    }

    /// Lists `folder` one entry at a time to `each`, which returns `false` to stop; nothing
    /// when the folder does not exist.
    pub fn list_in(
        &self,
        folder: ProfileFolder,
        each: &mut dyn FnMut(Result<Listed, FsError>) -> bool,
    ) -> Result<(), FsError> {
        self.with_subfolder(folder, false, |held| {
            for entry in self.disk.list(held)? {
                if !each(entry) {
                    break;
                }
            }
            Ok(())
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
