//! The one route to the disk: [`Disk`], with the real implementation over `geppio-platform`
//! ([`RealDisk`]) and an in-memory one with a fake clock and fault injection
//! ([`memory::MemoryDisk`], for tests, behind the `test-support` feature).
//!
//! Every operation that acts inside a folder takes that folder held ([`Disk::Held`]): it was
//! identified first and is held open as itself, so it cannot be renamed, moved or deleted
//! while held, nor can the plain folders above it (renaming a folder with a held folder
//! inside fails). A junction above a held folder is not held: it can be replaced, and the
//! held folder's path then leads elsewhere. So an object inside a held folder is opened by
//! that path as itself (a link, junction or other reparse point answers for itself and is
//! never followed, and authority checks refuse it: [`Kind::Link`], [`Kind::Placeholder`]),
//! and the real disk then checks on the opened handle that it is directly inside the held
//! folder (statuses, reads, renames, removals and creations); a listing first checks that
//! the path still leads to the held folder, then enumerates by that path.
use crate::error::FsError;
use crate::name::FileName;
use crate::path::AbsPath;
use crate::witness::{Identity, Witness};

#[cfg(any(test, feature = "test-support"))]
pub mod memory;
mod real;

pub use real::RealDisk;

/// What an object is, as itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A regular file whose content is on the volume.
    File,
    /// A plain folder.
    Folder,
    /// A name surrogate: a symbolic link, a junction or another mount point, which names
    /// another object.
    Link,
    /// Any other reparse point, or content that is not on the volume (offline, recalled on
    /// access): a filter driver would act on an open.
    Placeholder,
    /// Anything else.
    Other,
}

/// An object found at a name: its kind and its witness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub witness: Witness,
}

impl Entry {
    /// `Ok` for a plain single-link regular file; otherwise why it may not be read or
    /// replaced.
    pub fn plain_file(&self) -> Result<(), FsError> {
        match self.kind {
            Kind::File if self.witness.identity.links == 1 => Ok(()),
            Kind::File => Err(FsError::HardLinked),
            Kind::Link | Kind::Placeholder => Err(FsError::Link),
            Kind::Folder | Kind::Other => Err(FsError::Kind),
        }
    }

    /// `Ok` for a plain folder; otherwise why it may not be held.
    pub fn plain_folder(&self) -> Result<(), FsError> {
        match self.kind {
            Kind::Folder => Ok(()),
            Kind::Link | Kind::Placeholder => Err(FsError::Link),
            Kind::File | Kind::Other => Err(FsError::Kind),
        }
    }
}

/// A file read whole: its bytes and the witness that held on the path and on the handle
/// before and after the read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contents {
    pub bytes: Vec<u8>,
    pub witness: Witness,
}

/// A listed name as the system enumerated it. A name with an unpaired surrogate cannot be a
/// `String`; it is only known as invalid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListedName {
    Text(String),
    Invalid,
}

/// One entry of a folder listing: its name and its kind as enumerated (not opened).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: ListedName,
    pub kind: Kind,
}

/// A folder listing, one entry at a time: never collected or refused whole, so a folder of
/// any size lists in the caller's own batches.
pub type Listing<'a> = Box<dyn Iterator<Item = Result<Listed, FsError>> + Send + 'a>;

/// The file system operations of this crate. Implementations never follow a link at the name
/// they act on, never replace or delete anything but the object their caller identified, and
/// report a doubtful outcome as [`FsError::Unconfirmed`].
pub trait Disk: Clone + Send + Sync + 'static {
    /// A folder held open as itself.
    type Held: Send + Sync;
    /// A new file created exclusively, written, flushed and still held. Dropped before
    /// [`Disk::keep`] or a [`Disk::replace`] that may have happened, it is deleted through
    /// its own handle.
    type Staged: Send;

    /// The object at `path`, as itself; `None` when nothing is there.
    fn status(&self, path: &AbsPath) -> Result<Option<Entry>, FsError>;

    /// The spelling the system resolves `path` to, every link on the way followed; the object
    /// must exist.
    fn canonical(&self, path: &AbsPath) -> Result<AbsPath, FsError>;

    /// Holds the plain folder at `path` while it is the object `expected` (same volume, index
    /// and creation time).
    fn hold(&self, path: &AbsPath, expected: &Identity) -> Result<Self::Held, FsError>;

    /// Holds the plain folder `name` directly inside `parent`, checked on its own handle.
    fn hold_child(&self, parent: &Self::Held, name: &FileName) -> Result<Self::Held, FsError>;

    /// The path a held folder was held at.
    fn held_path<'a>(&self, held: &'a Self::Held) -> &'a AbsPath;

    /// The identity of a held folder, read from what holds it.
    fn held_identity(&self, held: &Self::Held) -> Identity;

    /// Where the held folder is now, as the system names it from what holds it (the real
    /// disk: its name on its volume); `None` when that cannot be read.
    fn held_name(&self, held: &Self::Held) -> Option<String>;

    /// Whether the held folder is now where [`Disk::held_name`] said `name`, compared as the
    /// file system compares names.
    fn held_named(&self, held: &Self::Held, name: &str) -> bool;

    /// Creates the folder `name` directly inside `parent` (never recursively);
    /// [`FsError::Exists`] when the name is taken.
    fn create_folder(&self, parent: &Self::Held, name: &FileName) -> Result<(), FsError>;

    /// The object `name` directly inside `parent`, as itself.
    fn entry(&self, parent: &Self::Held, name: &FileName) -> Result<Option<Entry>, FsError>;

    /// Reads the plain single-link file `name` inside `parent` whole, through one handle
    /// opened as itself, refusing it above `limit` bytes; the witness of the path and of the
    /// handle must agree before and after. `None` when nothing is there.
    fn read(
        &self,
        parent: &Self::Held,
        name: &FileName,
        limit: usize,
    ) -> Result<Option<Contents>, FsError>;

    /// Creates the new file `name` inside `parent` exclusively (a taken name, a link
    /// included, is [`FsError::Exists`]), writes `bytes`, flushes them and reads them back
    /// through its handle, and holds it.
    fn create(
        &self,
        parent: &Self::Held,
        name: &FileName,
        bytes: &[u8],
    ) -> Result<Self::Staged, FsError>;

    /// The witness of a staged file, read from its handle after it was written.
    fn staged_witness(&self, staged: &Self::Staged) -> Witness;

    /// Renames the staged file over `target` inside `parent` through its own handle,
    /// replacing an existing file. After an error other than [`FsError::Refused`] or
    /// [`FsError::Exists`] the rename may have happened, and the staged file is kept.
    fn replace(
        &self,
        parent: &Self::Held,
        staged: &mut Self::Staged,
        target: &FileName,
    ) -> Result<(), FsError>;

    /// Keeps a staged file under the name it was created with and closes it; its witness by
    /// name afterwards, which must be the same object.
    fn keep(&self, parent: &Self::Held, staged: Self::Staged) -> Result<Witness, FsError>;

    /// Deletes a staged file through its handle (unless a replace kept it); whether it is
    /// gone.
    fn discard(&self, staged: Self::Staged) -> bool;

    /// Renames the plain single-link file `from` inside `parent` to `to` there, only while it
    /// is still `expected`; an existing `to` is replaced only when `replace`.
    fn rename(
        &self,
        parent: &Self::Held,
        from: &FileName,
        expected: &Witness,
        to: &FileName,
        replace: bool,
    ) -> Result<(), FsError>;

    /// Deletes the plain single-link file `name` inside `parent` through its own handle, only
    /// while it is still `expected`. [`FsError::Missing`] when nothing is there.
    fn remove(
        &self,
        parent: &Self::Held,
        name: &FileName,
        expected: &Witness,
    ) -> Result<(), FsError>;

    /// The entries of a held folder, one at a time.
    fn list<'a>(&'a self, parent: &'a Self::Held) -> Result<Listing<'a>, FsError>;

    /// A number for a unique staging name; never the same twice in a process.
    fn unique(&self) -> u64;
}
