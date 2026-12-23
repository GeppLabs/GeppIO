//! What a followed document's file is now. Both functions block and run off the interface's
//! thread; they write nothing, and they read only through the document's own authority
//! ([`document_fs::reload_at`]: its path, its folders, its size and text rules).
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
    file_status(&verbatim(path).map_err(|_| QueryFailed)?)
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
            Err(QueryFailed) => return Some(Seen::Unknown),
        }
    }
    None
}

/// Compares the file at `path` with the `stamp` and the `size` the document knows: one status
/// of each folder above it and one of the file, no content.
pub(super) fn look(path: &str, stamp: Stamp, size: u64) -> Seen {
    if let Some(seen) = in_the_way(path) {
        return seen;
    }
    match status(path) {
        Ok(Some(now)) if now.stamp == stamp && now.size == size => Seen::Same,
        Ok(Some(now)) if now.stamp.attributes & ELSEWHERE != 0 => Seen::NotLocal,
        Ok(Some(_)) => Seen::Different,
        Ok(None) => Seen::Missing,
        Err(QueryFailed) => Seen::Unknown,
    }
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
        // holds is not read.
        (Some(Ok(false) | Err(ExplorerError::Unsupported)), _) => {
            Reading::Refused(DocumentError::Conflict)
        }
        _ if status(path) == Ok(None) => Reading::Missing,
        _ => Reading::Unsettled,
    }
}

#[cfg(test)]
mod tests;
