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
    /// inspection), which the listing skips; [`Stat::REFUSED`] when it is the system that gives
    /// no access to it, which the listing shows by its name alone. A failure that says nothing
    /// about the entry is as [`Self::lstat`]'s and ends the listing, as a stop
    /// ([`ExplorerError::Canceled`]) does. By default, [`Self::lstat`]'s answer.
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

/// Path inspection: the [`paths::lexical`] rules and the [`names::shown`] rule of every
/// component; then, from the volume root down to the target, each is an `lstat`-ed directory that
/// is not a link (the target being a single-link file for [`Expect::File`]); then the canonical
/// path may differ only in case.
///
/// The way down matters: a question about a path is answered through the links above it, and
/// what a link leads to can be on another computer. Nothing below a link is asked about.
pub fn inspect(
    path: &str,
    expect: Expect,
    fs: &mut impl ExplorerFs,
) -> Result<Evidence, ExplorerError> {
    if !paths::lexical(path) {
        return Err(ExplorerError::Unsupported);
    }
    let mut way = Vec::new();
    for (current, name) in paths::ancestors(path) {
        if name.is_some_and(|name| names::shown(name).is_err()) {
            return Err(ExplorerError::Unsupported);
        }
        way.push(current);
    }
    let mut chain = Vec::with_capacity(way.len());
    for current in way.into_iter().rev() {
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
        chain: identity::chain(chain.into_iter().rev(), None),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A volume of plain folders with one link and, maybe, a file: every question is noted.
    struct Asked<'a> {
        link: &'a str,
        file: &'a str,
        asked: Vec<String>,
    }

    impl ExplorerFs for Asked<'_> {
        type Dir = ();
        fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
            self.asked.push(path.to_owned());
            let kind = match path {
                _ if path == self.link => StatKind::Link,
                _ if path == self.file => StatKind::File,
                _ => StatKind::Directory,
            };
            Ok(Stat {
                kind,
                links: 1,
                identity: id(self.asked.len()),
            })
        }
        fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
            self.asked.push(format!("realpath {path}"));
            Ok(path.to_owned())
        }
        fn open_dir(&mut self, _: &str, _: FileId) -> Result<(), ExplorerError> {
            Err(ExplorerError::Unavailable)
        }
        fn next_entry(&mut self, _: &mut ()) -> Option<Result<ListedName, ExplorerError>> {
            None
        }
    }

    /// The identity of the object asked about at `place`, counted from one.
    fn id(place: usize) -> FileId {
        FileId {
            volume: 1,
            index: place as u64,
            created: 0,
        }
    }

    const WAY: [&str; 4] = [r"C:\", r"C:\work", r"C:\work\app", r"C:\work\app\notes.txt"];

    fn asked(expect: Expect, link: &str) -> (Result<Evidence, ExplorerError>, Vec<String>) {
        let file = if expect == Expect::File { WAY[3] } else { "" };
        let asked = Vec::new();
        let mut fs = Asked { link, file, asked };
        (inspect(WAY[3], expect, &mut fs), fs.asked)
    }

    /// With a link at each place of the way, the target included, the questions go from the
    /// volume down to the link and end there.
    #[test]
    fn nothing_below_a_link_is_asked_about() {
        for expect in [Expect::File, Expect::Directory] {
            for (place, link) in WAY.into_iter().enumerate() {
                let (found, asked) = asked(expect, link);
                assert_eq!(found, Err(ExplorerError::Unsupported), "{link}");
                assert_eq!(asked, WAY[..=place], "{link}");
            }
        }
    }

    /// The canonical path, which the system finds through every link, is asked for last. The
    /// evidence names the target first.
    #[test]
    fn a_plain_way_is_asked_down_and_its_evidence_is_named_up() {
        let (found, asked) = asked(Expect::File, "");
        assert_eq!(asked[..4], WAY);
        assert_eq!(asked[4..], [format!("realpath {}", WAY[3])]);
        let up = [4, 3, 2, 1].map(id);
        assert_eq!(
            found.map(|evidence| evidence.chain),
            Ok(identity::chain(up.into_iter(), None))
        );
    }

    /// A component that no name of a held path may be is refused before any question.
    #[test]
    fn a_refused_name_anywhere_asks_nothing() {
        for path in [r"C:\CON\x", r"C:\work\a:b\c", r"C:\work\NUL"] {
            let (link, file) = ("", "");
            let asked = Vec::new();
            let mut fs = Asked { link, file, asked };
            let found = inspect(path, Expect::Directory, &mut fs);
            assert_eq!(found, Err(ExplorerError::Unsupported), "{path}");
            assert_eq!(fs.asked, [""; 0], "{path}");
        }
    }
}
