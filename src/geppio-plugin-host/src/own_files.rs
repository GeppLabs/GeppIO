//! [`OwnFiles`]: how each file the host keeps stands now, so the application can tell the person
//! what is not being kept, and take it back once it is.
//!
//! The problems of a file ([`Problems`](crate::grants_file::Problems),
//! [`DataProblems`](crate::DataProblems)) are what happened; this is what is so. A file that could
//! not be read is [`FileState::Unread`] from the first time, since nothing may read it again. A
//! write that failed makes it [`FileState::Unsaved`] at once when it cannot pass by itself, else
//! when the next one fails too: a file that another program holds for a moment alarms nobody. The
//! first read or write that goes through makes it [`FileState::Well`] again.
//!
//! Only files that failed are kept here, so it does not grow with what goes well. Clones share one
//! state: the writer's thread changes it, and the host's thread takes what moved.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::identity::InstallationId;

/// A file of the host's own in the data folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OwnFile {
    /// What the person let plugins do.
    Grants,
    /// The data of one installation.
    Data(InstallationId),
}

/// How a file of the host's own stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileState {
    /// It holds what it is to hold, or is about to.
    Well,
    /// It could not be read. It is kept as it is, and nothing is written over it meanwhile.
    Unread,
    /// What changed is in memory only: it is lost as the host ends, unless a later write goes
    /// through.
    Unsaved,
}

/// How a write of a file ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wrote {
    Done,
    /// It failed in a way that may pass with nothing else changed.
    MayPass,
    /// It failed, and does so until something changes.
    Failed,
}

/// What is known of a file that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    /// The last write failed in a way that may pass, and the one before did not fail.
    Once,
    Unread,
    Unsaved,
}

#[derive(Debug, Default)]
struct Kept {
    marks: BTreeMap<OwnFile, Mark>,
    /// How those that moved since they were taken stand.
    moved: BTreeMap<OwnFile, FileState>,
}

/// How the host's own files stand (see the module documentation).
#[derive(Clone, Debug, Default)]
pub struct OwnFiles(Arc<Mutex<Kept>>);

impl OwnFiles {
    /// How the files that moved since the last time stand now.
    pub fn take(&self) -> BTreeMap<OwnFile, FileState> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut kept.moved)
    }

    /// `file` was read, or found absent, when `read`; else it could not be.
    pub(crate) fn read(&self, file: OwnFile, read: bool) {
        self.change(file, |_| (!read).then_some(Mark::Unread));
    }

    /// A write of `file` ended so. Whether that made it well again after it was told not to be: the
    /// host is then to look.
    #[must_use]
    pub(crate) fn wrote(&self, file: OwnFile, how: Wrote) -> bool {
        self.change(file, |before| match (how, before) {
            (Wrote::Done, _) => None,
            // Nothing is written over a file that was not read: that is why this one failed.
            (_, Some(Mark::Unread)) => before,
            (Wrote::MayPass, None) => Some(Mark::Once),
            _ => Some(Mark::Unsaved),
        })
    }

    /// `file` is no longer to hold anything.
    pub(crate) fn gone(&self, file: OwnFile) {
        self.change(file, |_| None);
    }

    /// Whether `file` is well now and was told not to be.
    fn change(&self, file: OwnFile, to: impl FnOnce(Option<Mark>) -> Option<Mark>) -> bool {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let before = kept.marks.get(&file).copied();
        let after = to(before);
        match after {
            Some(mark) => kept.marks.insert(file, mark),
            None => kept.marks.remove(&file),
        };
        let (was, is) = (told(before), told(after));
        if was != is {
            kept.moved.insert(file, is);
        }
        was != is && is == FileState::Well
    }
}

/// What is told of a file marked so.
fn told(mark: Option<Mark>) -> FileState {
    match mark {
        None | Some(Mark::Once) => FileState::Well,
        Some(Mark::Unread) => FileState::Unread,
        Some(Mark::Unsaved) => FileState::Unsaved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRANTS: OwnFile = OwnFile::Grants;

    fn one(state: FileState) -> BTreeMap<OwnFile, FileState> {
        BTreeMap::from([(GRANTS, state)])
    }

    #[test]
    fn a_short_failure_is_not_a_state() {
        let files = OwnFiles::default();
        assert!(!files.wrote(GRANTS, Wrote::MayPass));
        assert!(!files.wrote(GRANTS, Wrote::Done), "nobody was told");
        // What went well between two failures makes the second a first one again.
        assert!(!files.wrote(GRANTS, Wrote::MayPass));
        assert_eq!(files.take(), BTreeMap::new());
    }

    #[test]
    fn the_second_failure_in_a_row_is_and_a_third_tells_nothing_new() {
        let files = OwnFiles::default();
        assert!(!files.wrote(GRANTS, Wrote::MayPass));
        assert!(!files.wrote(GRANTS, Wrote::MayPass));
        assert_eq!(files.take(), one(FileState::Unsaved));
        assert!(!files.wrote(GRANTS, Wrote::MayPass));
        assert!(!files.wrote(GRANTS, Wrote::Failed));
        assert_eq!(files.take(), BTreeMap::new());
    }

    #[test]
    fn what_cannot_pass_is_told_at_once() {
        let files = OwnFiles::default();
        assert!(!files.wrote(GRANTS, Wrote::Failed));
        assert_eq!(files.take(), one(FileState::Unsaved));
    }

    #[test]
    fn the_first_that_goes_through_ends_it_once() {
        let files = OwnFiles::default();
        let _ = files.wrote(GRANTS, Wrote::Failed);
        assert!(files.wrote(GRANTS, Wrote::Done));
        // Not taken in between: the last state is what is so.
        assert_eq!(files.take(), one(FileState::Well));
        assert!(!files.wrote(GRANTS, Wrote::Done));
        assert_eq!(files.take(), BTreeMap::new());
    }

    #[test]
    fn a_save_refused_since_the_file_is_unread_leaves_it_unread() {
        let files = OwnFiles::default();
        files.read(GRANTS, false);
        for how in [Wrote::Failed, Wrote::MayPass] {
            assert!(!files.wrote(GRANTS, how));
        }
        assert_eq!(files.take(), one(FileState::Unread));
        files.read(GRANTS, true);
        assert_eq!(files.take(), one(FileState::Well));
    }

    #[test]
    fn each_file_stands_by_itself_and_one_that_is_gone_is_told_no_more() {
        let files = OwnFiles::default();
        let [a, b] = [1, 2].map(|n| OwnFile::Data(InstallationId::from_bytes([n; 16])));
        files.read(a, false);
        let _ = files.wrote(b, Wrote::Failed);
        let both = BTreeMap::from([(a, FileState::Unread), (b, FileState::Unsaved)]);
        assert_eq!(files.take(), both);
        files.gone(a);
        files.gone(GRANTS);
        assert_eq!(files.take(), BTreeMap::from([(a, FileState::Well)]));
    }
}
