//! GeppIO's path authority: the only route from the application and the model to the disk.
//! No `unsafe` and no FFI of its own: it calls the standard library (resolving a path,
//! creating a folder by name inside a held one, listing a folder) and `geppio-platform` (every
//! open, hold, rename, removal and creation checked on a handle).
//!
//! - [`name`]: [`FileName`], one validated name component.
//! - [`path`]: [`AbsPath`] (the accepted absolute forms) and [`RelPath`] (names below a
//!   folder).
//! - [`limits`]: one size limit per file kind, shared by the readers and the codecs.
//! - [`witness`]: what an observation saw ([`Witness`]), to defend a read-then-write race.
//! - [`disk`]: the [`Disk`] trait, its real implementation ([`RealDisk`]) and, for tests, an
//!   in-memory one with a fake clock and fault injection (`test-support`).
//! - [`atomic`]: the atomic versioned file: staged, flushed, renamed over and read back.
//! - [`root`]: a folder the user granted ([`Root`]), every operation relative to it.
//! - [`profile`]: the data folder ([`Profile`]) and its layout.
//! - [`deny`]: folders no grant may reach, by identity ([`DenySet`]).
//! - [`writer`]: the one background thread that writes to the data folder ([`Writer`]).
//!
//! Errors are one typed enum, [`FsError`]; the application turns them into its messages.
pub mod atomic;
pub mod deny;
pub mod disk;
mod error;
pub mod limits;
pub mod name;
pub mod path;
pub mod profile;
pub mod root;
pub mod witness;
pub mod writer;

pub use atomic::{Expect, Staging};
pub use deny::DenySet;
pub use disk::{Contents, Disk, Entry, Kind, Listed, ListedName, RealDisk};
pub use error::FsError;
pub use name::{FileName, NameError};
pub use path::{AbsPath, RelPath};
pub use profile::{Diagnostics, Profile, ProfileFile, ProfileFolder, ProfileKind};
pub use root::Root;
pub use witness::{Identity, Witness};
pub use writer::{Failure, Failures, Writer};

#[cfg(test)]
mod testing;
