//! Granted folders: a [`Root`] is a folder the user chose, identified when it was opened, and
//! every operation names an object below it by [`RelPath`], never by a path the caller built.
//!
//! What is checked, and when:
//! - **At opening:** the folder and every folder above it, up to its volume, are plain
//!   folders (no link, junction, mount point or other reparse point), and the folder's name on
//!   its volume is recorded with its identity.
//! - **At each [`Root::hold`]:** the folder at the root's path is held as itself while it is
//!   the folder identified at opening, and its name on its volume is still the recorded one,
//!   so a path that now reaches it through a link or junction swapped in above it is refused.
//! - **While held:** the root and the plain folders above it cannot be renamed, moved or
//!   deleted (renaming a folder with a held folder inside fails), so the root's path keeps
//!   leading to it. Each folder on the way below it is held as a plain folder directly inside
//!   the one before; the last name is opened by its path as itself, and the real disk checks
//!   on the opened handle that it is directly inside the last held folder.
//!
//! What is not guaranteed:
//! - Between two holds anything may change; each hold checks again.
//! - A listing enumerates by path, after checking that the path leads to the held folder; a
//!   new folder is created by path inside a held folder and only then held and checked; a
//!   rename's destination is resolved by path and its landing verified afterwards (an
//!   unverified landing is [`FsError::Unconfirmed`]).
//! - Identities have the limits stated in `docs/architecture/security.md` (unique on NTFS
//!   only), and witnesses see changes at the resolution of the file system's change time.
//!
//! The application does not use `Root` yet. Adopting it (the Explorer, plugin grants) waits
//! for creations and renames relative to the held folder's handle and for listing through
//! that handle, recorded as hardening work.
use crate::atomic::{self, Expect, Staging};
use crate::disk::{Contents, Disk, Entry, Listed, RealDisk};
use crate::error::FsError;
use crate::name::FileName;
use crate::path::{AbsPath, RelPath};
use crate::witness::{Identity, Witness};

/// A granted folder (see the module documentation).
#[derive(Clone)]
pub struct Root<D: Disk = RealDisk> {
    disk: D,
    path: AbsPath,
    identity: Identity,
    /// The folder's name on its volume when it was opened.
    name: String,
}

impl<D: Disk> std::fmt::Debug for Root<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Root")
            .field("path", &self.path)
            .field("identity", &self.identity)
            .field("name", &self.name)
            .finish()
    }
}

/// Every folder from the volume down to `path` is a plain folder; the identity of `path`. They
/// are asked about in that order, and nothing below a link is: what a link leads to can be on
/// another computer.
pub(crate) fn plain_chain<D: Disk>(disk: &D, path: &AbsPath) -> Result<Identity, FsError> {
    let mut way: Vec<AbsPath> = path.ancestors().collect();
    way.reverse();
    let mut identity = None;
    for folder in &way {
        let entry = disk.status(folder)?.ok_or(FsError::Missing)?;
        entry.plain_folder()?;
        identity = Some(entry.witness.identity);
    }
    identity.ok_or(FsError::Missing)
}

impl<D: Disk> Root<D> {
    /// Opens the granted folder at `path`: it and every folder above it are plain folders;
    /// its identity and its name on its volume are recorded.
    pub fn open(disk: D, path: AbsPath) -> Result<Self, FsError> {
        let identity = plain_chain(&disk, &path)?;
        let held = disk.hold(&path, &identity)?;
        let name = disk.held_name(&held).ok_or(FsError::Io)?;
        drop(held);
        Ok(Self {
            disk,
            path,
            identity,
            name,
        })
    }

    pub fn path(&self) -> &AbsPath {
        &self.path
    }

    /// The identity the folder had when the root was opened.
    pub fn identity(&self) -> Identity {
        self.identity
    }

    /// Holds the root for a sequence of operations, while it is still the folder identified
    /// when it was opened, at the name it had then ([`FsError::Changed`] otherwise).
    pub fn hold(&self) -> Result<Held<'_, D>, FsError> {
        let folder = self.disk.hold(&self.path, &self.identity)?;
        if !self.disk.held_named(&folder, &self.name) {
            return Err(FsError::Changed);
        }
        Ok(Held {
            disk: &self.disk,
            folder,
        })
    }
}

/// A held root or folder below it.
pub struct Held<'r, D: Disk> {
    disk: &'r D,
    folder: D::Held,
}

impl<'r, D: Disk> Held<'r, D> {
    /// The held folder.
    pub fn folder(&self) -> &D::Held {
        &self.folder
    }

    /// The identity of the held folder.
    pub fn identity(&self) -> Identity {
        self.disk.held_identity(&self.folder)
    }

    /// Runs `act` on the folder `names` below this one (this folder itself when empty), each
    /// held as a plain folder directly inside the one before, the whole chain held until
    /// `act` returns; with `create`, a missing folder is created first.
    pub fn within<T>(
        &self,
        names: &[FileName],
        create: bool,
        act: impl FnOnce(&D::Held) -> Result<T, FsError>,
    ) -> Result<T, FsError> {
        let mut chain: Vec<D::Held> = Vec::with_capacity(names.len());
        for name in names {
            let parent = chain.last().unwrap_or(&self.folder);
            if create && self.disk.entry(parent, name)?.is_none() {
                match self.disk.create_folder(parent, name) {
                    Ok(()) | Err(FsError::Exists) => {}
                    Err(error) => return Err(error),
                }
            }
            let child = self.disk.hold_child(parent, name)?;
            chain.push(child);
        }
        act(chain.last().unwrap_or(&self.folder))
    }

    /// The object at `path` below this folder, as itself.
    pub fn entry(&self, path: &RelPath) -> Result<Option<Entry>, FsError> {
        let found = self.within(path.folders(), false, |folder| {
            self.disk.entry(folder, path.last())
        });
        match found {
            Err(FsError::Missing) => Ok(None),
            other => other,
        }
    }

    /// Reads the file at `path` whole, up to `limit` bytes; `None` when absent.
    pub fn read(&self, path: &RelPath, limit: usize) -> Result<Option<Contents>, FsError> {
        let found = self.within(path.folders(), false, |folder| {
            self.disk.read(folder, path.last(), limit)
        });
        match found {
            Err(FsError::Missing) => Ok(None),
            other => other,
        }
    }

    /// Replaces the file at `path` atomically ([`atomic::write`]) with a unique staging
    /// name; with `create`, missing folders on the way are created.
    pub fn write(
        &self,
        path: &RelPath,
        bytes: &[u8],
        expect: &Expect,
        limit: usize,
        create: bool,
    ) -> Result<Witness, FsError> {
        self.within(path.folders(), create, |folder| {
            atomic::write(
                self.disk,
                folder,
                path.last(),
                bytes,
                expect,
                &Staging::Unique,
                limit,
            )
        })
    }

    /// Creates the new file at `path` with `bytes` (never over an existing name), flushed
    /// and kept; with `create`, missing folders on the way are created.
    pub fn create_new(
        &self,
        path: &RelPath,
        bytes: &[u8],
        create: bool,
    ) -> Result<Witness, FsError> {
        self.within(path.folders(), create, |folder| {
            let staged = self.disk.create(folder, path.last(), bytes)?;
            self.disk.keep(folder, staged)
        })
    }

    /// Deletes the file at `path` while it is still `expected`.
    pub fn remove(&self, path: &RelPath, expected: &Witness) -> Result<(), FsError> {
        self.within(path.folders(), false, |folder| {
            self.disk.remove(folder, path.last(), expected)
        })
    }

    /// Lists the folder `names` below this one (this folder itself when empty), one entry at
    /// a time to `each`, which returns `false` to stop. Nothing is collected or refused for
    /// the folder's size.
    pub fn list(
        &self,
        names: &[FileName],
        each: &mut dyn FnMut(Result<Listed, FsError>) -> bool,
    ) -> Result<(), FsError> {
        self.within(names, false, |folder| {
            for entry in self.disk.list(folder)? {
                if !each(entry) {
                    break;
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;
