//! The operating-system calls the grant makes ([`ExplorerFs`]) and the inspection of a path
//! ([`inspect`]).

use geppio_fs::name::{self as names, ListedName};
use geppio_fs::path::native as paths;

use crate::explorer::identity::{self, FileId};
use crate::explorer::limits::ExplorerError;
use crate::explorer::listing::{Stat, StatKind};
use crate::host::Expect;

/// The operating-system calls (`lstat` with big integers, `realpath`,
/// `opendir`). Any failure the host cannot classify is [`ExplorerError::Unavailable`].
pub trait ExplorerFs {
    /// An open directory enumeration, at the entry it named last; dropping it closes the
    /// directory.
    type Dir;
    /// `lstat`: never follows a link.
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError>;
    /// `lstat` of the entry `dir` named last ([`Self::next_entry`]), whose path is `path`; a
    /// host that can answers for the entry of the open folder, wherever the path leads by now.
    /// `Ok(None)` when it is there no more (it went between the enumeration and its
    /// inspection), which the listing skips; any other failure as [`Self::lstat`]'s, a stop
    /// ([`ExplorerError::Canceled`]) included. By default, [`Self::lstat`]'s answer.
    fn lstat_entry(
        &mut self,
        dir: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        let _ = dir;
        self.lstat(path).map(Some)
    }
    /// `realpath`: the canonical spelling of an existing path. A canonical path the host
    /// cannot express as `str` should be refused with [`ExplorerError::Unsupported`].
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError>;
    /// `opendir` of the folder whose identity was just checked as `expected`. A host that can
    /// tell refuses anything else at the path as [`ExplorerError::Stale`], the same folder made
    /// a link in its place included; whoever lists checks the folder again afterwards in any
    /// case.
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError>;
    /// The next enumerated name (without `.` and `..`), `None` at the end.
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>>;
    /// Told during a listing after each page of admitted entries, the last page possibly
    /// shorter, with the number admitted so far (`listed`), before the folder is checked
    /// again and before anything is committed: a listing of `n` entries in pages of `p`
    /// tells it `ceil(n / p)` times (fewer when the ceiling refuses it first).
    /// [`Flow::Stop`] ends the listing as [`ExplorerError::Canceled`], which changes no held
    /// node or id (the counter of ids still advances, as when a listing is refused partway).
    /// By default the listing goes on.
    fn page(&mut self, listed: usize) -> Flow {
        let _ = listed;
        Flow::Continue
    }
    /// When the folder at `folder` last changed, read from the folder itself, never through a
    /// link. `None` when it is not a folder or when the file system keeps no such time, which is
    /// the answer by default: the grant then lists the folder again rather than trust what it
    /// holds.
    fn changed(&mut self, folder: &str) -> Option<Changed> {
        let _ = folder;
        None
    }
}

/// The change time of a folder ([`ExplorerFs::changed`]). The file system moves it when an entry
/// of the folder is made, removed, renamed or replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Changed {
    /// The folder that was read.
    pub identity: FileId,
    /// The time, in the file system's own unit: compared for equality alone.
    pub at: u64,
    /// Whether it was already old when it was read. Two changes within one step of the file
    /// system's clock leave the same time, so a time read just after a change does not tell
    /// that nothing changes after it.
    pub settled: bool,
}

/// When the folder at `path`, whose identity chain is `chain`, last changed: nothing when
/// another object is there.
pub(super) fn changed(path: &str, chain: &str, fs: &mut impl ExplorerFs) -> Option<Changed> {
    let own = FileId::first_of(chain)?;
    fs.changed(path).filter(|now| now.identity == own)
}

/// What a listing does after a page of entries ([`ExplorerFs::page`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// It lists on.
    Continue,
    /// It ends as [`ExplorerError::Canceled`] and changes no held node or id.
    Stop,
}

/// The evidence of one inspection: the path and its identity chain, the target first and
/// the volume root last, joined by `/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub path: String,
    pub chain: String,
}

/// Path inspection: the [`paths::lexical`] rules, then every lexical ancestor up to
/// the volume root is a [`names::shown`] component and an `lstat`-ed directory that is not a
/// link (the target being a single-link file for [`Expect::File`]), then the canonical path
/// may differ only in case.
pub fn inspect(
    path: &str,
    expect: Expect,
    fs: &mut impl ExplorerFs,
) -> Result<Evidence, ExplorerError> {
    if !paths::lexical(path) {
        return Err(ExplorerError::Unsupported);
    }
    let mut chain = Vec::new();
    for (current, name) in paths::ancestors(path) {
        if name.is_some_and(|name| names::shown(name).is_err()) {
            return Err(ExplorerError::Unsupported);
        }
        let stat = fs.lstat(current)?;
        let wrong = if current == path && expect == Expect::File {
            stat.kind != StatKind::File || stat.links != 1
        } else {
            stat.kind != StatKind::Directory
        };
        if stat.kind == StatKind::Link || wrong {
            return Err(ExplorerError::Unsupported);
        }
        chain.push(stat.identity);
    }
    let canonical = fs.realpath(path)?;
    if !paths::same_canonical(&canonical, path) {
        return Err(ExplorerError::Unsupported);
    }
    Ok(Evidence {
        path: path.to_owned(),
        chain: identity::chain(chain.into_iter(), None),
    })
}
