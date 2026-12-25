//! The read-only walk of a project, and the two jobs that go on it: the content search
//! ([`SearchJob`]) and Quick Open's list ([`QuickJob`]).
//!
//! The walk is generic over [`ScanFs`], which the host implements with the Explorer's identity
//! chains and its listing of a folder. The content search reads beside it, with the host's guarded,
//! bounded read ([`ReadFs`]): its readers, each on its thread, take the files that the walk
//! reached ([`readers`]). A [`Job`] is shared between these threads and the window.
//!
//! For each folder, in this order:
//!
//! 1. its whole chain is inspected, and must be the one its parent's listing gave;
//! 2. it lists through its own handle, held to that identity. What each entry is, its links and
//!    its identity are asked by name inside the open folder, or by the entry's path where the
//!    folder cannot answer, and no entry's whole chain is inspected. The folder's own is, among
//!    its entries, once for every [`HELD_FOR`] of them;
//! 3. it is closed and its whole chain inspected again. Nothing of the listing is used before
//!    this answer: one that is refused, here or on the way, counts as one skipped entry and in
//!    nothing else (the project's own fails the scan);
//! 4. its entries follow in the order of the lists a person reads, a folder as its name with a
//!    `/`. So the files come in the order of [`crate::order::compare_names`] over their paths
//!    below the root, with nothing to sort at the end; two folders side by side whose names
//!    differ only in letter case are the exception ([`Visit::folder`]).
//!
//! The project's own folder is inspected once more at the end, when everything was read too
//! ([`Walked::over`]): without it the scan has failed, whatever was found.
//!
//! A folder replaced after that is found by its own first inspection or by the identity that
//! opens it, and a file by the identity that was listed, which its read compares, and by the chain
//! written from it, which its opening does.
//!
//! What is left out: `.git` in any letter case is never counted, nor are the excluded names when
//! the entry is a folder. A folder at the limit of depth, a name that is not safe, a link, a
//! junction or another reparse point, a file with more than one name, anything that is neither a
//! folder nor a file, and what cannot be asked, listed or read are skipped and counted, never
//! followed; a skipped entry makes the result partial. Past
//! [`entries`](super::SearchLimits::entries) no other folder lists: the files counted until then
//! are still given, and the result says so.

use super::{Status, excluded_folder, reason};
use crate::explorer::listing::{Stat, classify};
use crate::explorer::{FileId, NodeKind};
use crate::host::Expect;
use crate::order::folded;
use geppio_fs::name::{self as names, ListedName};
use geppio_fs::path::native as paths;

mod content;
mod job;
mod line;
mod quick;
mod readers;

pub use content::{FileTarget, Hit, Page, Push, SearchData, SearchJob, SearchMatch};
pub use job::{Clock, Job, Progress, Release, Slot, SystemClock};
pub use quick::{QuickData, QuickJob, QuickPage, QuickTarget};

/// What an enumerated entry is, from the entry itself (never following it): a plain
/// directory, a plain file, or anything else (a link, junction, other reparse point,
/// device).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    File,
    Other,
}

/// One enumerated entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: ListedName,
    pub kind: EntryKind,
}

/// So many entries of a folder at the most are asked about before its path is looked at again: a
/// folder that cannot answer for them asks by their paths, which lead elsewhere once another
/// folder or a link is in its place.
const HELD_FOR: usize = 512;

/// How a step ended early: [`Halt::Skip`] counts the entry as skipped (and fails the scan
/// at the root); [`Halt::Stop`] ends the scan: a limit, the deadline, a cancel or a
/// revocation, whose status the job already holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    Skip,
    Stop,
}

/// The host's read-only calls. Every failure is [`Halt::Skip`].
pub trait ScanFs {
    /// An open directory enumeration; dropping it closes the directory.
    type Dir;
    /// The identity chain, target first.
    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt>;
    /// The folder at `path`, whose chain was just inspected as `chain`; anything else that is
    /// there by then, a link in its place included, is refused before a name is given.
    fn open_dir(&mut self, path: &str, chain: &str) -> Result<Self::Dir, Halt>;
    /// The next entry with what its folder says it is, which can be late: it chooses whether the
    /// entry is asked about ([`Self::lstat_entry`]), which decides. No entry is opened or asked
    /// about here, since the walk has not looked at its name yet.
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<Entry, Halt>>;
    /// What the entry named last is, with its links and its identity, as the open folder answers:
    /// `None` when it is gone. `path` is where the entry is, for a folder that cannot answer. What
    /// is found there may be another folder's, there for a moment and gone when the chain is
    /// inspected again: the entry's chain is then one that nothing has, and its own inspection, its
    /// read or its opening refuses it.
    fn lstat_entry(&mut self, dir: &mut Self::Dir, path: &str) -> Result<Option<Stat>, Halt>;
}

/// The host's read of a file, for one reader of a search.
pub trait ReadFs: ScanFs {
    /// What a read froze about a file (its identity, stamp, size and digest).
    type Witness;
    /// Reads `file` whole in its open folder: the very file that was listed, still with one name,
    /// of no more than `most` bytes, with nothing changed by the end of the read. Its content,
    /// decoded as UTF-8 text (the BOM removed), goes to `look`, which says whether the witness is
    /// wanted.
    fn read(
        &mut self,
        dir: &mut Self::Dir,
        file: &Listed<'_>,
        most: u64,
        look: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<Self::Witness>, Halt>;
}

/// A folder being walked.
#[derive(Clone, Copy, Debug)]
pub struct Folder<'a> {
    pub path: &'a str,
    /// Its identity chain, the folder first.
    pub chain: &'a str,
    pub identity: FileId,
    /// Levels below the root, which is at 0.
    pub depth: usize,
    /// Its path below the root with a `/` at its end; empty at the root.
    pub prefix: &'a str,
    /// The last name of `prefix`, with its `/`.
    pub name: &'a str,
}

/// A file as its folder lists it.
#[derive(Clone, Copy, Debug)]
pub struct Listed<'a> {
    pub folder: &'a Folder<'a>,
    pub name: &'a str,
    pub identity: FileId,
}

impl Listed<'_> {
    pub fn path(&self) -> String {
        paths::join(self.folder.path, self.name)
    }

    /// Its identity chain, which the inspection of its path gives while nothing is replaced.
    pub fn chain(&self) -> String {
        format!("{}/{}", self.identity, self.folder.chain)
    }

    /// Its path below the root, with `/`.
    pub fn relative(&self) -> String {
        format!("{}{}", self.folder.prefix, self.name)
    }
}

/// What the walk counted until some moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub visited: usize,
    pub skipped: usize,
}

/// What a kind of job does with what the walk reaches, on the scanning thread. What it collects
/// waits here until the walk has it told, a block at a time.
pub trait Visit {
    /// What the job holds for the window.
    type Data;

    /// `folder` listed and its listing holds: what comes next, until a folder that is no deeper,
    /// is in it, each folder with its own. `alike` when two of its folders have names that differ
    /// only in letter case: the files of the one come before those of the other, which is not the
    /// order of their paths.
    fn folder(&mut self, _folder: &Folder<'_>, _alike: bool) {}

    /// The next file.
    fn file(&mut self, file: &Listed<'_>);

    /// Whether what waits is told now: after a file, or once its folder is `done`. It always is
    /// before a folder is asked about, which may take the disk long.
    fn due(&self, done: bool) -> bool;

    /// Tells what waits, and what was counted until now. A failure ends the walk.
    fn tell(&mut self, job: &Job<Self::Data>, counted: Counted) -> Result<(), Halt>;
}

/// An entry that the walk goes to once its folder's listing holds: its name, from `start` to
/// `end` of [`Listing::names`], and its identity.
struct Child {
    start: usize,
    end: usize,
    identity: FileId,
}

/// What a folder's listing leaves for the walk.
#[derive(Default)]
struct Listing {
    /// The names, a folder's with a `/` after it: that is how the order takes it, and no name
    /// holds one.
    names: String,
    children: Vec<Child>,
    skipped: usize,
}

impl Listing {
    fn name(&self, child: &Child) -> &str {
        &self.names[child.start..child.end]
    }

    fn push(&mut self, name: &str, kind: EntryKind, identity: FileId) {
        let start = self.names.len();
        self.names.push_str(name);
        if kind == EntryKind::Directory {
            self.names.push('/');
        }
        let end = self.names.len();
        self.children.push(Child {
            start,
            end,
            identity,
        });
    }

    /// Puts the entries in the order of [`crate::order::compare_names`], each name folded once.
    fn sort(&mut self) {
        let names = &self.names;
        self.children.sort_by_cached_key(|child| {
            let name = &names[child.start..child.end];
            (folded(name), name)
        });
    }

    /// Whether two folders, side by side in that order, have names that differ only in letter
    /// case.
    fn alike(&self) -> bool {
        self.children.windows(2).any(|pair| {
            let (one, next) = (self.name(&pair[0]), self.name(&pair[1]));
            one.ends_with('/') && next.ends_with('/') && folded(one) == folded(next)
        })
    }
}

/// Whether what the folder lists as `kind` is a folder, or a file with one name, by what was
/// asked of the entry itself.
fn is(kind: EntryKind, stat: Stat) -> bool {
    match classify(stat.kind, stat.links) {
        NodeKind::Directory => kind == EntryKind::Directory,
        NodeKind::File => kind == EntryKind::File,
        _ => false,
    }
}

/// A scan under way, on its thread.
struct Walk<'a, F: ScanFs, V: Visit> {
    fs: &'a mut F,
    job: &'a Job<V::Data>,
    visit: &'a mut V,
    visited: usize,
    skipped: usize,
    /// Bytes of the names of the entries visited.
    names: usize,
    /// An entry was left out for a limit of the whole project.
    full: bool,
}

impl<F: ScanFs, V: Visit> Walk<'_, F, V> {
    fn counted(&self) -> Counted {
        Counted {
            visited: self.visited,
            skipped: self.skipped,
        }
    }

    fn tell(&mut self) -> Result<(), Halt> {
        let counted = self.counted();
        self.visit.tell(self.job, counted)
    }

    /// Walks `folder` and what is below it.
    fn folder(&mut self, folder: &Folder<'_>) -> Result<(), Halt> {
        self.tell()?;
        self.job.running()?;
        if folder.depth >= self.job.limits.depth {
            self.skipped += 1;
            return Ok(());
        }
        self.holds(folder)?;
        let before = (self.visited, self.names, self.full);
        let listing = match self.list(folder) {
            Err(Halt::Skip) => {
                // What it counted goes with it.
                (self.visited, self.names, self.full) = before;
                return Err(Halt::Skip);
            }
            listing => listing?,
        };
        self.skipped += listing.skipped;
        self.visit.folder(folder, listing.alike());
        for child in &listing.children {
            self.job.running()?;
            match self.child(folder, listing.name(child), child.identity) {
                Err(Halt::Skip) => {
                    self.job.running()?;
                    self.skipped += 1;
                }
                step => step?,
            }
            if self.visit.due(false) {
                self.tell()?;
            }
        }
        if self.visit.due(true) {
            self.tell()?;
        }
        Ok(())
    }

    /// `folder`'s path still leads to it, through the folders it was reached by.
    fn holds(&mut self, folder: &Folder<'_>) -> Result<(), Halt> {
        holds(self.fs, self.job, folder.path, folder.chain)
    }

    /// Lists `folder`, whose path leads to it before, during and after that: it is open for no
    /// longer.
    fn list(&mut self, folder: &Folder<'_>) -> Result<Listing, Halt> {
        let limits = self.job.limits;
        let mut listing = Listing::default();
        let mut path = paths::descendant_prefix(folder.path);
        let base = path.len();
        let mut asked = 0_usize;
        let mut dir = self.fs.open_dir(folder.path, folder.chain)?;
        self.job.running()?;
        while let Some(entry) = self.fs.next_entry(&mut dir) {
            self.job.running()?;
            let Entry { name, kind } = entry?;
            let name = name.as_str();
            if name.is_some_and(|name| {
                names::is_git(name)
                    || kind == EntryKind::Directory && excluded_folder(&name.to_lowercase())
            }) {
                continue;
            }
            let bytes = name.map_or(0, str::len);
            if self.visited >= limits.entries || self.names + bytes > limits.names {
                self.full = true;
                break;
            }
            self.visited += 1;
            self.names += bytes;
            asked += 1;
            if asked.is_multiple_of(HELD_FOR) {
                self.holds(folder)?;
            }
            let safe = name.filter(|name| names::shown(name).is_ok() && kind != EntryKind::Other);
            let Some(name) = safe else {
                listing.skipped += 1;
                continue;
            };
            path.truncate(base);
            path.push_str(name);
            let told = match self.fs.lstat_entry(&mut dir, &path) {
                Err(Halt::Skip) => None,
                told => told?,
            };
            match told.filter(|stat| is(kind, *stat)) {
                Some(stat) => listing.push(name, kind, stat.identity),
                None => listing.skipped += 1,
            }
        }
        drop(dir);
        self.holds(folder)?;
        listing.sort();
        Ok(listing)
    }

    /// Goes to the entry `name` of `folder`.
    fn child(&mut self, folder: &Folder<'_>, name: &str, identity: FileId) -> Result<(), Halt> {
        let Some(bare) = name.strip_suffix('/') else {
            self.visit.file(&Listed {
                folder,
                name,
                identity,
            });
            return Ok(());
        };
        if self.full {
            return Ok(());
        }
        self.folder(&Folder {
            path: &paths::join(folder.path, bare),
            chain: &format!("{identity}/{}", folder.chain),
            identity,
            depth: folder.depth + 1,
            prefix: &format!("{}{name}", folder.prefix),
            name,
        })
    }
}

/// The folder at `path` is the one of `chain`.
fn holds<F: ScanFs, S>(fs: &mut F, job: &Job<S>, path: &str, chain: &str) -> Result<(), Halt> {
    job.running()?;
    if fs.inspect(path, Expect::Directory)? != chain {
        return Err(Halt::Skip);
    }
    job.running()
}

/// How a walk ended.
struct Walked {
    counted: Counted,
    /// An entry was left out for a limit of the whole project.
    full: bool,
    end: Result<(), Halt>,
}

impl Walked {
    /// Nothing more is asked below the project's folder, `root`: it is still there, or the scan has
    /// failed.
    fn over<F: ScanFs, S>(&mut self, fs: &mut F, job: &Job<S>, root: Option<(&str, &str)>) {
        if let (Ok(()), Some((path, chain))) = (self.end, root) {
            self.end = holds(fs, job, path, chain);
        }
    }
}

/// Walks the project of `root`, the path and the chain of a folder just validated (`None` when
/// it could not be), giving `visit` what it reaches.
fn walk<F: ScanFs, V: Visit>(
    fs: &mut F,
    job: &Job<V::Data>,
    visit: &mut V,
    root: Option<(&str, &str)>,
) -> Walked {
    let mut walk = Walk {
        fs,
        job,
        visit,
        visited: 0,
        skipped: 0,
        names: 0,
        full: false,
    };
    let end = root.ok_or(Halt::Skip).and_then(|(path, chain)| {
        walk.folder(&Folder {
            path,
            chain,
            identity: FileId::first_of(chain).ok_or(Halt::Skip)?,
            depth: 0,
            prefix: "",
            name: "",
        })
    });
    Walked {
        counted: walk.counted(),
        full: walk.full,
        end,
    }
}

impl<S> Job<S> {
    /// Ends the job as its walk did, once everything was told.
    fn finish(&self, progress: &mut Progress, walked: &Walked) {
        if walked.end.is_ok() {
            self.deadline(progress);
        }
        let (status, why) = match walked.end {
            Ok(()) if walked.full => (Status::Partial, Some(reason::ENTRIES)),
            Ok(()) if progress.skipped > 0 => (Status::Partial, Some(reason::SKIPPED)),
            Ok(()) => (Status::Complete, None),
            Err(Halt::Skip) => (Status::Failed, Some(reason::ROOT)),
            Err(Halt::Stop) => return,
        };
        if self.current() {
            self.end(progress, status, why);
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
