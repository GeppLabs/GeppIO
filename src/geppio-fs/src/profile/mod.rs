//! The data folder ([`Profile`]): the only folder the application keeps its own files in,
//! either the owner's `%APPDATA%\GeppLabs\GeppIO` or a validated disposable test folder
//! ([`locate`]), with its layout as typed names ([`ProfileFile`], [`ProfileFolder`]).
//!
//! Every operation resolves the folder the system gives (`%APPDATA%` or the temp folder) and
//! holds it, then holds each of the application's own folders below it as a plain folder
//! directly inside the one before (a link, junction or other reparse point is refused; an
//! owner's missing folder is created first when the operation writes), and acts on one name
//! inside the last one. The data folder's identity is fixed by the first operation that finds
//! it; a later operation that finds another folder there fails ([`FsError::Changed`]). Writes
//! replace a file atomically ([`crate::atomic`]).
//!
//! Once a [`crate::writer::Writer`] serves a profile, every write through it and its clones
//! runs on the writer's thread: a write from any other thread is refused
//! ([`FsError::Refused`]), and a debug build fails an assertion first. So is a write through a
//! profile no writer serves. The writer's first job removes the unique staging files an
//! interrupted write left ([`Profile::clear_staging`]). The one exception is the diagnostics
//! folder's handle ([`Diagnostics`]), which writes crash reports from any thread.
mod diagnostics;
mod layout;
pub mod locate;
mod writes;

use std::sync::{Arc, OnceLock};

pub use diagnostics::Diagnostics;
pub use layout::{ProfileFile, ProfileFolder, plugin_data_name};
pub use locate::{Location, ProfileKind};
use writes::Writes;

use crate::atomic::{self, Expect};
use crate::disk::{Contents, Disk, Entry, Kind, Listed, ListedName, RealDisk};
use crate::error::FsError;
use crate::name::FileName;
use crate::path::AbsPath;
use crate::witness::{Identity, Witness, same_object};

/// The most staging files [`Profile::clear_staging`] removes at once.
const SWEEP: usize = 16;

/// The data folder (see the module documentation). Clones share the identity the first
/// operation fixed.
#[derive(Clone)]
pub struct Profile<D: Disk = RealDisk> {
    disk: D,
    location: Location,
    path: AbsPath,
    established: Arc<OnceLock<Identity>>,
    writes: Writes,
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
    /// The data folder at a validated location. It may be read from any thread; it is
    /// written only by the writer that serves it ([`crate::writer::Writer::start`]).
    pub fn new(disk: D, location: Location) -> Result<Self, FsError> {
        Self::with_writes(disk, location, Writes::bound())
    }

    /// The data folder at a validated location, written from any thread: for tests that drive
    /// a disk directly, without a writer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn unbound(disk: D, location: Location) -> Result<Self, FsError> {
        Self::with_writes(disk, location, Writes::Anywhere)
    }

    fn with_writes(disk: D, location: Location, writes: Writes) -> Result<Self, FsError> {
        let path = location.path()?;
        Ok(Self {
            disk,
            location,
            path,
            established: Arc::new(OnceLock::new()),
            writes,
        })
    }

    /// The diagnostics folder of this data folder, written from any thread (see
    /// [`Diagnostics`]). It shares the identity fixed so far.
    pub fn diagnostics(&self) -> Diagnostics<D> {
        Diagnostics::new(Self {
            writes: Writes::Anywhere,
            ..self.clone()
        })
    }

    /// Binds writes through this profile and its clones to `thread`, the writer's.
    pub(crate) fn bind_writer(&self, thread: std::thread::ThreadId) -> Result<(), FsError> {
        self.writes.bind(thread)
    }

    /// Whether the current thread may write through this profile.
    pub fn may_write(&self) -> bool {
        self.writes.allowed()
    }

    /// The check every write path makes first: profile writes run on the writer's thread.
    /// Elsewhere the write is refused, in every build; a debug build fails an assertion first.
    fn writing(&self) -> Result<(), FsError> {
        let allowed = self.may_write();
        debug_assert!(allowed, "a profile write ran outside the writer's thread");
        if allowed {
            Ok(())
        } else {
            Err(FsError::Refused)
        }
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
        if !same_object(self.established.get_or_init(|| identity), &identity) {
            return Err(FsError::Changed);
        }
        act(folder).map(Some)
    }

    /// Removes up to [`SWEEP`] unique staging files ([`atomic::is_unique_staging`]) an
    /// interrupted write left in the data folder: plain single-link files only, each while it
    /// is the file found. Anything else is left alone, and a failure is ignored. The writer
    /// runs it first, once per process.
    pub fn clear_staging(&self) {
        if self.writing().is_err() {
            return;
        }
        let _ = self.with_folder(false, |folder| {
            self.sweep(folder);
            Ok(())
        });
        // Plugins' own data is written atomically in its own folder too.
        let _ = self.with_subfolder(ProfileFolder::PluginData, false, |folder| {
            self.sweep(folder);
            Ok(())
        });
    }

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
        self.writing()?;
        let (name, staging) = (file.file_name()?, file.staging()?);
        self.with_folder(true, |folder| {
            atomic::write(&self.disk, folder, &name, bytes, expect, &staging, limit)
        })?
        .ok_or(FsError::Missing)
    }

    /// Creates `file` new with `bytes` (never over an existing name), flushed, read back and
    /// kept.
    pub fn create(&self, file: ProfileFile, bytes: &[u8]) -> Result<Witness, FsError> {
        self.writing()?;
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
        self.writing()?;
        let name = from.file_name()?;
        self.with_folder(false, |folder| {
            self.disk.rename(folder, &name, expected, to, replace)
        })?
        .ok_or(FsError::Missing)
    }

    /// Deletes `file` while it is still `expected`.
    pub fn remove(&self, file: ProfileFile, expected: &Witness) -> Result<(), FsError> {
        self.writing()?;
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
        self.writing()?;
        self.with_subfolder(folder, true, |held| {
            let staged = self.disk.create(held, name, bytes)?;
            self.disk.keep(held, staged)
        })?
        .ok_or(FsError::Missing)
    }

    /// Reads the file `name` inside `folder` whole, refusing it above `limit` bytes; `None`
    /// when it or the folder is absent.
    pub fn read_in(
        &self,
        folder: ProfileFolder,
        name: &FileName,
        limit: usize,
    ) -> Result<Option<Contents>, FsError> {
        Ok(self
            .with_subfolder(folder, false, |held| self.disk.read(held, name, limit))?
            .flatten())
    }

    /// Replaces the file `name` inside `folder` with `bytes` atomically (a new staging name
    /// each time), while it is still what `expect` says; the folder is created first when
    /// missing (in the owner's data folder).
    pub fn write_in(
        &self,
        folder: ProfileFolder,
        name: &FileName,
        bytes: &[u8],
        expect: &Expect,
        limit: usize,
    ) -> Result<Witness, FsError> {
        self.writing()?;
        self.with_subfolder(folder, true, |held| {
            atomic::write(
                &self.disk,
                held,
                name,
                bytes,
                expect,
                &atomic::Staging::Unique,
                limit,
            )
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
        self.writing()?;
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
