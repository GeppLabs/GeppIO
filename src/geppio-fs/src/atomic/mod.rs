//! The atomic versioned file: a whole new content replaces a file so that a crash at any
//! moment leaves either the old content or the new one under its name, never a part.
//!
//! [`write`], inside a held folder:
//!
//! 1. The target must still be what the caller expects ([`Expect`]): absent, the witness it
//!    observed, or anything but a link, folder or hard-linked file.
//! 2. The bytes go to a staging file beside the target, created exclusively ([`Staging`]),
//!    written, flushed and read back through its handle.
//! 3. The target is checked against the expectation again, by its witness.
//! 4. The staging file is renamed over the target through its own handle. Before this step a
//!    failure deletes the staging file through that handle and leaves the target untouched.
//!    The target is not held between steps 3 and 4: a change in that gap, or one the witness
//!    cannot see (a rewrite of the same size within one tick of the change time; readers share
//!    write access), is replaced without notice.
//! 5. The target is read back: it must be the staged file with exactly the new bytes, or the
//!    outcome is [`FsError::Unconfirmed`] (the new content may be in place). The staged file
//!    is recognised by its volume and file index, not by its creation time: when a file is
//!    renamed to a name whose file was deleted or renamed away moments before (about 15
//!    seconds), the system hands it that file's creation time (name tunnelling), so the file
//!    this write created comes back with another creation time. A file index is not given to
//!    another file while this one exists, and the bytes must match exactly.
//!
//! A crash before the rename can leave a staging file behind, never a changed target: a unique
//! one is recognised ([`is_unique_staging`]) and removed by its folder's owner later; a fixed
//! staging name ([`Staging::Fixed`]) blocks the next write ([`FsError::Exists`]) until its
//! owner clears it.
use crate::disk::{Contents, Disk};
use crate::error::FsError;
use crate::name::FileName;
use crate::witness::Witness;

/// What the target must still be for a write to replace it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    /// Absent, or a plain single-link regular file in any state.
    Any,
    /// Absent.
    Absent,
    /// The file the caller observed, with the same witness.
    Unchanged(Witness),
}

/// The staging file's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Staging {
    /// A new name for each write, whatever the target's name ([`unique_staging`]).
    Unique,
    /// One fixed name: a staging file left by an interrupted write blocks the next one.
    Fixed(FileName),
}

/// How many unique staging names a write tries before giving up.
const UNIQUE_TRIES: usize = 4;

/// The start and end of a unique staging name.
const UNIQUE_START: &str = ".geppio-staged-";
const UNIQUE_END: &str = ".tmp";

/// The unique staging name for the number `unique`: `.geppio-staged-<16 hex digits>.tmp`. It
/// does not depend on the target's name, so a target of any valid name (one starting with a
/// dot, one at the length limit) can be staged, and a staging file left behind is recognised
/// ([`is_unique_staging`]).
pub fn unique_staging(unique: u64) -> Result<FileName, FsError> {
    Ok(FileName::new(&format!(
        "{UNIQUE_START}{unique:016x}{UNIQUE_END}"
    ))?)
}

/// Whether `name` is a unique staging name ([`unique_staging`]), exactly.
pub fn is_unique_staging(name: &str) -> bool {
    name.strip_prefix(UNIQUE_START)
        .and_then(|rest| rest.strip_suffix(UNIQUE_END))
        .is_some_and(|digits| {
            digits.len() == 16
                && digits
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

/// Whether the target inside `folder` still meets `expect`.
fn check<D: Disk>(
    disk: &D,
    folder: &D::Held,
    target: &FileName,
    expect: &Expect,
) -> Result<(), FsError> {
    let entry = disk.entry(folder, target)?;
    match (expect, entry) {
        (Expect::Absent, None) | (Expect::Any, None) => Ok(()),
        (Expect::Absent, Some(_)) => Err(FsError::Changed),
        (Expect::Any, Some(entry)) => entry.plain_file(),
        (Expect::Unchanged(witness), Some(entry)) if entry.witness == *witness => {
            entry.plain_file()
        }
        (Expect::Unchanged(_), _) => Err(FsError::Changed),
    }
}

/// Creates the staging file with `bytes` (written, flushed, read back).
fn stage<D: Disk>(
    disk: &D,
    folder: &D::Held,
    bytes: &[u8],
    staging: &Staging,
) -> Result<D::Staged, FsError> {
    match staging {
        Staging::Fixed(name) => disk.create(folder, name, bytes),
        Staging::Unique => {
            let mut last = FsError::Exists;
            for _ in 0..UNIQUE_TRIES {
                let name = unique_staging(disk.unique())?;
                match disk.create(folder, &name, bytes) {
                    Err(FsError::Exists) => last = FsError::Exists,
                    other => return other,
                }
            }
            Err(last)
        }
    }
}

/// Replaces `target` inside `folder` with `bytes` (see the module documentation); the new
/// file's witness. `limit` bounds the content and its read-back.
pub fn write<D: Disk>(
    disk: &D,
    folder: &D::Held,
    target: &FileName,
    bytes: &[u8],
    expect: &Expect,
    staging: &Staging,
    limit: usize,
) -> Result<Witness, FsError> {
    if bytes.len() > limit {
        return Err(FsError::TooLarge);
    }
    check(disk, folder, target, expect)?;
    let mut staged = stage(disk, folder, bytes, staging)?;
    // Dropping `staged` before the rename deletes it through its handle.
    check(disk, folder, target, expect)?;
    let staged_witness = disk.staged_witness(&staged);
    match disk.replace(folder, &mut staged, target) {
        Ok(()) => {}
        Err(error @ (FsError::Refused | FsError::Exists)) => {
            disk.discard(staged);
            return Err(error);
        }
        // The rename may have happened: the staged file is kept and the outcome is open.
        Err(_) => return Err(FsError::Unconfirmed),
    }
    drop(staged);
    // The renamed file is known by its index: the system may give it, as it takes the name,
    // the creation time of a file of that name deleted moments before (name tunnelling).
    match read(disk, folder, target, limit) {
        Ok(Some(back)) if back.bytes == bytes && back.witness.same_index(&staged_witness) => {
            Ok(back.witness)
        }
        _ => Err(FsError::Unconfirmed),
    }
}

/// Reads `target` inside `folder` whole, up to `limit` bytes; `None` when absent.
pub fn read<D: Disk>(
    disk: &D,
    folder: &D::Held,
    target: &FileName,
    limit: usize,
) -> Result<Option<Contents>, FsError> {
    disk.read(folder, target, limit)
}

#[cfg(test)]
mod tests;
