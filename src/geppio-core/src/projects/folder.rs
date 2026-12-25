//! The folder of a project: its path and its chain, the identities of the folders from it up to
//! its drive. As the list records it ([`Folder`]) it is what was seen some time ago; as an
//! inspection has just found it ([`Inspected`]) it is what a decision is made with. Nothing makes
//! the second of the first.

use std::fmt;

use geppio_fs::name::{self as names, units};
use geppio_fs::path::native as paths;

use super::Invalid;
use crate::explorer::store::{ExplorerFs, inspect};
use crate::explorer::{ExplorerError, FileId};
use crate::host::Expect;

/// The longest path of a project's folder, in UTF-16 units.
pub const PATH_UNITS: usize = 1024;
/// The most identities of a chain: the folder's, those of the folders above it and the drive's.
pub const CHAIN: usize = 64;

/// The folder of a project as it was last seen, within the bounds of the list. A witness, never
/// an authorization, and no answer about the folder as it is now: that is an [`Inspected`].
#[derive(Clone, PartialEq, Eq)]
pub struct Folder {
    path: String,
    /// The path in the form in which paths are compared ([`paths::compared`]): a list compares
    /// each of its paths again and again. It is in memory alone, 0.75 MB for the largest list.
    compared: String,
    chain: String,
    identity: FileId,
}

impl Folder {
    /// The folder at `path` with the identities `chain`, joined by `/`, the folder's first and
    /// the drive's last. Unlisted past the bounds of the list, which only keeps the folder out of
    /// it:
    /// - [`Invalid::Path`]: the path is longer than [`PATH_UNITS`] or not one an inspection
    ///   takes: a normalized drive path ([`paths::lexical`]) of names that are shown
    ///   ([`names::shown`]);
    /// - [`Invalid::Chain`]: the chain is not one identity for each folder of the path, has more
    ///   than [`CHAIN`], or may not tell one folder from another: its volume has no serial
    ///   number, the project's folder or one above it has no index ([`FileId::is_indexed`]), or it
    ///   is not all of one volume. The drive above a folder may have no index, and a drive that is
    ///   the project itself may not. An inspection takes no link on the way, and a volume mounted
    ///   in a folder is one, so a chain it gives is of one volume.
    pub(super) fn new(path: &str, chain: &str) -> Result<Self, Invalid> {
        if units(path) > PATH_UNITS || !paths::lexical(path) || !names_shown(path) {
            return Err(Invalid::Path);
        }
        let levels = paths::ancestors(path).count();
        if levels > CHAIN {
            return Err(Invalid::Chain);
        }
        // One more than the path has is enough to refuse a longer chain without reading it.
        let identities: Vec<FileId> = chain
            .split('/')
            .take(levels + 1)
            .map(FileId::parse)
            .collect::<Option<_>>()
            .ok_or(Invalid::Chain)?;
        let (own, above) = identities.split_first().ok_or(Invalid::Chain)?;
        // The last one above is the drive, whose serial number is enough.
        let told_apart = own.volume != 0
            && own.is_indexed()
            && above.iter().all(|folder| folder.volume == own.volume)
            && above.iter().rev().skip(1).all(|folder| folder.is_indexed());
        if identities.len() != levels || !told_apart {
            return Err(Invalid::Chain);
        }
        Ok(Self {
            path: path.to_owned(),
            compared: paths::compared(path),
            chain: chain.to_owned(),
            identity: *own,
        })
    }

    /// The path, as written: personal data, for the host alone. A view makes it safe to display
    /// ([`crate::workspace::display_safe`]).
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether both have one path, compared without regard to letter case.
    pub fn same_path(&self, other: &Self) -> bool {
        self.compared == other.compared
    }

    /// The identities of the folders from it up to its drive, joined by `/`.
    pub fn chain(&self) -> &str {
        &self.chain
    }

    /// The identities of every folder above it, joined by `/`; `None` for a drive.
    pub(super) fn above(&self) -> Option<&str> {
        self.chain.split_once('/').map(|(_, above)| above)
    }

    /// The folder's own identity, the first of its chain: a project is known by it.
    pub fn identity(&self) -> FileId {
        self.identity
    }

    /// The folder's name, as written: the last one of its path, or the drive's letter and colon
    /// (`D:`). A view makes it safe to display ([`crate::workspace::display_safe`]).
    pub fn name(&self) -> &str {
        if paths::is_volume(&self.path) {
            self.path.trim_end_matches(paths::SEPARATOR)
        } else {
            paths::basename(&self.path)
        }
    }
}

/// Without the path and the chain.
impl fmt::Debug for Folder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Folder").finish_non_exhaustive()
    }
}

/// A folder as an inspection has just found it, within the bounds of the list. Only its own
/// inspection makes one ([`Self::inspect`]). It says nothing about any later moment, so whoever
/// asks again inspects again.
///
/// The path of an entry can be inspected:
///
/// ```
/// use geppio_core::explorer::store::ExplorerFs;
/// use geppio_core::projects::{Folder, Inspected, Unlisted};
///
/// fn now(entry: &Folder, fs: &mut impl ExplorerFs) -> Result<Inspected, Unlisted> {
///     Inspected::inspect(entry.path(), fs)
/// }
/// ```
///
/// What the entry says is not what is there now:
///
/// ```compile_fail
/// use geppio_core::explorer::store::ExplorerFs;
/// use geppio_core::projects::{Folder, Inspected, Unlisted};
///
/// fn now(entry: &Folder, _: &mut impl ExplorerFs) -> Result<Inspected, Unlisted> {
///     Ok(Inspected(entry.clone()))
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspected(Folder);

impl Inspected {
    /// Inspects the folder at `path` ([`inspect`]: a plain folder, with no link on the way to it)
    /// and takes what is there now. `fs` answers for the disk, so this waits for it.
    pub fn inspect(path: &str, fs: &mut impl ExplorerFs) -> Result<Self, Unlisted> {
        let found = inspect(path, Expect::Directory, fs).map_err(Unlisted::Inspection)?;
        Folder::new(&found.path, &found.chain)
            .map(Self)
            .map_err(Unlisted::Bounds)
    }

    pub fn folder(&self) -> &Folder {
        &self.0
    }

    /// What an entry of the list records of it.
    pub(super) fn into_folder(self) -> Folder {
        self.0
    }
}

/// Why a path gives no [`Inspected`]. It holds no piece of the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlisted {
    /// The inspection found no plain folder there, or no way to it that it takes.
    Inspection(ExplorerError),
    /// The folder is there and past the bounds of the list ([`Invalid::Path`],
    /// [`Invalid::Chain`]). It opens and works as any other: only the list does not have it.
    Bounds(Invalid),
}

/// Whether every folder of a path [`paths::lexical`] accepts has a name that is shown.
fn names_shown(path: &str) -> bool {
    paths::ancestors(path).all(|(_, name)| name.is_none_or(|name| names::shown(name).is_ok()))
}
