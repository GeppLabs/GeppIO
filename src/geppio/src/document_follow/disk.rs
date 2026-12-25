//! What a followed document's file is now. The functions block and run off the interface's
//! thread; they read only through the document's own authority ([`document_fs::reload_at`]: its
//! path, its folders, its size and text rules), and only [`save_known`] writes.
use geppio_core::document::codec::{Decoded, DocumentError};
use geppio_core::document::follow::Seen;
use geppio_core::explorer::listing::StatKind;
use geppio_core::explorer::{ExplorerError, store};
use geppio_core::host::Expect;
use geppio_fs::path::native as paths;
use geppio_platform::{NOT_LOCAL, QueryFailed, REPARSE_POINT, Stamp, Status, file_status};

use crate::document_fs::{self, Evidence};
use crate::host_fs::{HostFs, stat_of, verbatim};

/// Content that reading would bring from elsewhere. A link is not that: it is refused when it
/// is read, as it is by the person's own reload.
const ELSEWHERE: u32 = NOT_LOCAL & !REPARSE_POINT;

/// What a read of a file that is not as the document knows it found.
pub(super) enum Reading {
    /// Its text, read twice, and what it is now.
    Text(Evidence, Decoded),
    /// The file is there and is no text a tab can show, or its folder is another one.
    Refused(DocumentError),
    /// Nothing is there.
    Missing,
    /// It changed while it was read, or it cannot be read now.
    Unsettled,
}

fn status(path: &str) -> Result<Option<Status>, QueryFailed> {
    file_status(&verbatim(path).map_err(|_| QueryFailed::Other)?)
}

/// What stands between the drive and the file at `path`, if it is not the folders the file was
/// in: a link, nothing, or something the system does not tell. The folders are asked from the
/// drive down and no further than that. What a link leads to can be on another machine, which
/// is not asked anything because of a report.
fn in_the_way(path: &str) -> Option<Seen> {
    let above = paths::ancestors(path).skip(1);
    let mut folders: Vec<&str> = above.map(|(folder, _)| folder).collect();
    folders.reverse();
    for folder in folders {
        match status(folder) {
            Ok(Some(found)) if stat_of(found).kind == StatKind::Link => {
                return Some(Seen::Different);
            }
            Ok(Some(_)) => {}
            Ok(None) => return Some(Seen::Missing),
            Err(_) => return Some(Seen::Unknown),
        }
    }
    None
}

/// Whether nothing is at `path`. No link on the way to it is followed.
pub(crate) fn gone(path: &str) -> bool {
    match in_the_way(path) {
        None => status(path) == Ok(None),
        Some(seen) => seen == Seen::Missing,
    }
}

/// Whether a folder is at `path`. No link on the way to it is followed.
pub(crate) fn is_folder(path: &str) -> bool {
    let folder = |found| stat_of(found).kind == StatKind::Directory;
    in_the_way(path).is_none() && status(path).is_ok_and(|found| found.is_some_and(folder))
}

/// What tells one version of a file from another without its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Version {
    stamp: Stamp,
    size: u64,
}

impl From<&Evidence> for Version {
    fn from(evidence: &Evidence) -> Self {
        Self {
            stamp: evidence.stamp,
            size: evidence.size,
        }
    }
}

/// Compares the file at `path` with the version the document `knows`, and with the one its tab
/// asks about, if it asks: one status of each folder above it and one of the file, no content.
pub(super) fn look(path: &str, knows: Version, asked: Option<Version>) -> Seen {
    if let Some(seen) = in_the_way(path) {
        return seen;
    }
    let Status { stamp, size, .. } = match status(path) {
        Ok(Some(now)) => now,
        Ok(None) => return Seen::Missing,
        Err(_) => return Seen::Unknown,
    };
    let now = Version { stamp, size };
    if now == knows {
        Seen::Same
    } else if asked == Some(now) {
        Seen::Asked
    } else if stamp.attributes & ELSEWHERE != 0 {
        Seen::NotLocal
    } else {
        Seen::Different
    }
}

/// Reads the file at `path` again unless it is still the `version` that was read: `None` then.
/// The person asked for it, so content that is elsewhere comes, as with their own reload.
pub(super) fn read_if_other(path: &str, version: Version, parents: &str) -> Option<Reading> {
    (look(path, version, None) != Seen::Same).then(|| read_again(path, parents))
}

/// Reads the file at `path`, whose folders must be the ones of the chain `parents`.
pub(super) fn read_again(path: &str, parents: &str) -> Reading {
    match in_the_way(path) {
        None => {}
        Some(Seen::Missing) => return Reading::Missing,
        Some(Seen::Different) => return Reading::Refused(DocumentError::Conflict),
        Some(_) => return Reading::Unsettled,
    }
    let code = match document_fs::reload_at(path, parents) {
        Ok((evidence, decoded)) => return Reading::Text(evidence, decoded),
        Err(code) => code,
    };
    // One refusal can mean several things: the folder tells which.
    let folder = paths::parent(path).map(|folder| {
        let found = store::inspect(folder, Expect::Directory, &mut HostFs);
        found.map(|found| found.chain == parents)
    });
    match (folder, code) {
        (Some(Ok(true)), DocumentError::Unsupported | DocumentError::Oversized) => {
            Reading::Refused(code)
        }
        // Another folder, or a link, has the place of one the document was opened in: what it
        // holds is not taken.
        (Some(Ok(false) | Err(ExplorerError::Unsupported)), _) => {
            Reading::Refused(DocumentError::Conflict)
        }
        _ if status(path) == Ok(None) => Reading::Missing,
        _ => Reading::Unsettled,
    }
}

/// Saves `bytes` over the file that the document `knows`, for the person's own order. When it is
/// another file or time by now, but still holds the very bytes the document knows (a program
/// touched it, or put the same text there), nothing there is new to the person: the save is made
/// once more over the file as it is, and compares it again. Anything else there refuses the save.
/// Also the identity chain of the file whose place it took: that one, and not the one known before.
pub(crate) fn save_known(
    knows: &Evidence,
    bytes: &[u8],
) -> Result<(Evidence, String), DocumentError> {
    let over = |file: &Evidence| {
        let saved = document_fs::save(file, bytes);
        saved.map(|saved| (saved, file.chain.clone()))
    };
    let saved = over(knows);
    if !matches!(saved, Err(DocumentError::Conflict)) {
        return saved;
    }
    match read_again(&knows.path, knows.parent_chain()) {
        Reading::Text(now, _) if now.bytes == knows.bytes => over(&now),
        _ => saved,
    }
}

#[cfg(test)]
mod tests;
