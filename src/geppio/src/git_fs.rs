//! The Git owner of a window:
//! status, comparison, the two index actions and first-parent history of the Explorer's
//! selected root, run off the UI thread one operation at a time.
//!
//! **Boundary.** Every operation:
//! - revalidates the root's identity chain (the Explorer's grant) before, after every Git
//!   command and after cleanup, and stops on cancellation or after 15 seconds; no Git run,
//!   the write included, may commit more than 1 GiB of memory ([`Limits`]);
//! - accepts only an exact top-level `.git` directory: linked worktrees, shallow clones,
//!   alternates, grafts, replace refs and every link or special file in the metadata refuse;
//! - copies only `HEAD`, `packed-refs`, `refs/`, `reftable/` (its list and the
//!   tables it names) and bounded `info/exclude`/`info/attributes` into a fresh private
//!   folder under the host's temporary folder (never inside the project), and runs Git with
//!   that copy as its `--git-dir` and a configuration rebuilt from a few validated local
//!   `core` values, the object format and the ref storage (`fsmonitor = false`, no hooks,
//!   aliases, filters, drivers, includes or network, and no accelerator of the object folder);
//! - reads the repository's objects in place: they are data named by their content, and
//!   nothing in them runs. The object folder is checked by its entries' names and kinds
//!   before the first run that names it, and again shortly around each ([`objects`]); it is
//!   named only to commands that read ([`git_process::READS`]), beside the private copy's own
//!   empty one, so none of them writes there;
//! - parses the original configuration as data only (`config --no-includes --file`,
//!   [`RepositoryConfig`]) before `refs/` and `reftable/` are copied: SHA-1 or SHA-256 objects
//!   with references in files or in `reftable`; any other extension, filters, `core.worktree`,
//!   external excludes or attributes, a bare repository and an unknown format refuse. Every
//!   object name read afterwards, from the object folder's entries and `packed-refs` to each
//!   parser of Git's output, has the format's length, each object the history or a comparison
//!   reads is hashed with its digest, and the index's framing and trailer are checked by the
//!   format as its entries are read; the object folder is named, and the index write runs, only
//!   once the private copy's Git names the same object format and ref storage;
//! - reads the index itself and gives Git one written from those entries ([`tracked`]): the
//!   project's own is untrusted data, and Git reads it only in the write, and right before it
//!   the same bytes in the private folder;
//! - lets Git read the branch and the commit of `HEAD` in the private copy, in either ref
//!   storage ([`Run::head`], or the status itself, [`Run::told`]): a `HEAD` that names no branch
//!   and no commit refuses, and the history's later reads must find the commit its snapshot
//!   witnessed;
//! - walks the working tree ([`walk`]), asking Git's `check-ignore` about the folders the index
//!   does not know, so ignored untracked trees are never entered (except below ignore rules that
//!   Git would read from the index alone), refuses a nested repository wherever Git would look,
//!   keeps Git out of the submodules' folders ([`tracked`]), and checks folders, rule files and
//!   links around status;
//! - removes its private folder at the end.
//!
//! What Git said of itself and of a configuration, that an object is a commit, and whether it
//! ignores a folder is asked once and kept with everything that decided it; the write asks for
//! all of it again ([`known`]).
//!
//! After a file is saved, a status asks Git about that file alone ([`Request::Paths`],
//! [`scoped`]) with what the last whole status left in memory ([`base`]); what one file's
//! answer is not enough for runs the whole status.
//!
//! **The one write** ("Preparar"/"Despreparar"), in either object format, once the private
//! copy's Git names the configured one. It witnesses the metadata and the selected file, and
//! prepares a single full-index binary patch between two private trees ([`patch::checked`])
//! with commands that are never told where the repository's objects are. Then it checks, in
//! this order:
//! - that the repository holds nothing under the new content's name, or that content;
//! - the whole object folder again, and that it is still the one the reads used;
//! - the witnesses of the metadata and of the selected file;
//! - that the configuration is still the one copied, and that the real index has the bytes of
//!   the one the patch was made from;
//! - the root, the object folder's identity and the time left.
//!
//! Only then it runs `apply --cached` with `GIT_INDEX_FILE` and `GIT_OBJECT_DIRECTORY`
//! pointing at the real index and objects, where Git adds the staged content. Git takes the
//! index lock and checks the preimage itself; the result is checked entry by entry afterwards,
//! and any failure after the write started is reported as uncertain.
//!
//! Paths stay here; results carry repository-relative names and fixed messages only.
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use geppio_core::explorer::NodeId;
use geppio_core::explorer::listing::StatKind as Kind;
use geppio_core::explorer::store;
use geppio_core::git::format::ObjectFormat;
use geppio_core::git::history::{self, Changed, Detail, HistoryState, ObjectKind, Page, Summary};
use geppio_core::git::index::{self, IndexEntry};
use geppio_core::git::index_entries;
use geppio_core::git::limits::{
    HISTORY_COMMITS, HISTORY_PAGE, HISTORY_PAGE_BYTES, HISTORY_RETAINED_BYTES, METADATA, OUTPUT,
    TEXT,
};
use geppio_core::git::listing;
use geppio_core::git::names::Names;
use geppio_core::git::patch;
use geppio_core::git::sha::{Sha256, hex};
use geppio_core::git::status::{self as git_status, HISTORY_BASIS, WORKING_BASIS};
use geppio_core::git::{
    GitChange, GitComparison, GitError, GitFailure, GitReason, GitSnapshot, GitStatus,
};
use geppio_core::host::Expect;
use geppio_fs::ListedName;
use geppio_fs::name as names;
use geppio_fs::path::native as paths;
use geppio_platform::{Stamp, Status, file_status, handle_status};

use crate::git_process::{self, Bounds, Io};
use crate::git_timing::{Phase, Phases, Timing};
use crate::host_fs::{HostFs, identity_text, plain_path, stat_of, verbatim};
use crate::i18n::Msg;

mod authority;
mod base;
mod bounds;
mod known;
mod objects;
mod private;
mod refs;
mod scoped;
mod scratch;
mod several;
mod tracked;
mod walk;
mod whole;

use authority::Authority;
use base::{Base, Seen};
pub use bounds::{Limits, WRITE_BOUND, write_budget};
use known::{Known, Program};
use objects::ObjectFolder;
use refs::{Head, REFERENCES};
pub use scratch::note_start;
use several::Stop;
use walk::Worktree;
use whole::OneFile;

type R<T> = Result<T, GitFailure>;

/// A file's bytes and its last write time.
type Timed = (Vec<u8>, SystemTime);

/// Why a change cannot be staged or unstaged.
const OUT_OF_BOUNDS: Msg = Msg::GitStageOutOfBounds;
const NOT_ORDINARY: Msg = Msg::GitStageNotOrdinary;

/// The selected root an operation works on: its token, path and frozen identity chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub id: NodeId,
    pub path: String,
    pub chain: String,
}

/// One Git operation (`GitOperation` with its opaque arguments).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Status,
    /// The rows of these files alone, by their names from the root joined with `/`, in the
    /// place of what the last [`Request::Status`] said of them; or [`Reply::Everything`].
    Paths(Vec<String>),
    Compare(u64),
    Stage(u64),
    Unstage(u64),
    History,
    HistoryPage {
        snapshot: u64,
        cursor: u64,
    },
    HistoryCommit {
        snapshot: u64,
        commit: u64,
    },
    HistoryCompare {
        snapshot: u64,
        commit: u64,
        file: u64,
    },
}

impl Request {
    fn history(&self) -> bool {
        matches!(
            self,
            Request::History
                | Request::HistoryPage { .. }
                | Request::HistoryCommit { .. }
                | Request::HistoryCompare { .. }
        )
    }
    fn mutation(&self) -> Option<(u64, bool)> {
        match self {
            Request::Stage(id) => Some((*id, true)),
            Request::Unstage(id) => Some((*id, false)),
            _ => None,
        }
    }
    /// Whether the reply replaces the snapshot.
    fn snapshot(&self) -> bool {
        matches!(self, Request::Status | Request::Paths(_))
    }
}

/// A successful result (`GitResult` with `ok: true`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The snapshot, shared with the store. A question about some files alone that changes no
    /// row gives back the same one.
    Status(Arc<GitSnapshot>),
    /// The answer about some files is not enough: a [`Request::Status`] is needed.
    Everything,
    Comparison(GitComparison),
    Mutated,
    Page(Page),
    Commit(Detail),
}

/// The per-window owner (`GitStore`): the last status snapshot, its authority and its base,
/// and the retained history. It travels with the operation that holds it.
#[derive(Clone, Debug, Default)]
pub struct GitStore {
    status: Option<(NodeId, Arc<GitSnapshot>)>,
    authority: Option<Authority>,
    base: Option<Base>,
    history: Option<(NodeId, HistoryState)>,
    issued: u64,
    /// What Git need not be asked again, whatever the project.
    known: Known,
    /// What the last operation spent per phase (kept in the test builds only).
    timing: Phases,
}

impl GitStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// What the last operation spent per phase, taken once.
    pub fn take_timing(&mut self) -> Phases {
        std::mem::take(&mut self.timing)
    }

    /// `revoke`: drops every snapshot (root change, release, a superseded operation). What it
    /// returns holds the changes and the names of the whole index, for the caller to free off
    /// its thread.
    #[must_use = "freeing it takes a while: not on the interface's thread"]
    pub fn revoke(&mut self) -> impl Send + 'static + use<> {
        self.history = None;
        self.forget()
    }

    /// Drops the status snapshot with all that came with it; what is large in it is returned.
    fn forget(&mut self) -> impl Send + 'static + use<> {
        self.authority = None;
        (self.status.take(), self.base.take())
    }

    /// Keeps `status` as the snapshot of the root `id`, shared with who asked for it.
    fn publish(&mut self, id: NodeId, status: GitStatus) -> Arc<GitSnapshot> {
        let snapshot = Arc::new(GitSnapshot::new(status));
        self.status = Some((id, snapshot.clone()));
        snapshot
    }

    fn issue(&mut self) -> u64 {
        self.issued += 1;
        self.issued
    }

    fn owns(&self, root: NodeId, snapshot: u64) -> bool {
        self.history
            .as_ref()
            .is_some_and(|(r, s)| *r == root && s.snapshot == snapshot)
    }
}

// ---- file system helpers --------------------------------------------------------------------

/// `lstat` with the identity, attributes and change time of the object itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Meta {
    kind: Kind,
    size: u64,
    modified: u64,
    stamp: Stamp,
}

impl Meta {
    /// What one open of an object said of it.
    fn of(status: Status) -> Self {
        Self {
            kind: stat_of(status).kind,
            size: status.size,
            modified: status.last_write,
            stamp: status.stamp,
        }
    }

    fn witness(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}:{}",
            self.stamp.identity.volume_serial,
            self.stamp.identity.file_index,
            self.stamp.identity.creation_time,
            self.size,
            self.modified,
            self.stamp.change_time
        )
    }
}

fn host(path: &str) -> R<String> {
    verbatim(path).map_err(GitFailure::from)
}

/// `lstat`: what is at `path`, from one open of the object as itself.
fn lstat(path: &str) -> R<Meta> {
    look(path)?.ok_or(GitFailure::new(GitError::Unavailable))
}

/// [`lstat`], or none where nothing is.
fn look(path: &str) -> R<Option<Meta>> {
    let status = file_status(&host(path)?).map_err(|_| GitFailure::new(GitError::Unavailable))?;
    Ok(status.map(Meta::of))
}

/// Whether anything (file, folder or link) is at `path`; only "not found" is `false`.
fn exists(path: &str) -> R<bool> {
    match std::fs::symlink_metadata(host(path)?) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(GitError::Unavailable.into()),
    }
}

fn inspect(path: &str, expect: Expect) -> R<String> {
    Ok(store::inspect(path, expect, &mut HostFs)?.chain)
}

fn join(parent: &str, relative: &str) -> String {
    relative
        .split('/')
        .fold(parent.to_owned(), |path, part| paths::join(&path, part))
}

/// The names in a folder, enumerated lazily (an
/// unpaired surrogate is [`ListedName::Invalid`]): callers check the deadline, cancellation and
/// the entry budget per name, so a huge folder is never read in full first.
fn list(path: &str) -> R<impl Iterator<Item = R<ListedName>>> {
    #[cfg(test)]
    crate::host_fs::followed(path);
    let entries =
        std::fs::read_dir(host(path)?).map_err(|_| GitFailure::new(GitError::Unavailable))?;
    Ok(entries.map(|entry| {
        let entry = entry.map_err(|_| GitFailure::new(GitError::Unavailable))?;
        Ok(ListedName::from_os(&entry.file_name()))
    }))
}

/// The content of a plain file with one name in a chain of plain folders, at most `cap` bytes,
/// that is still the one at the path once read ([`read_plain`]).
fn bounded_read(path: &str, cap: usize) -> R<Vec<u8>> {
    let chain = inspect(path, Expect::File)?;
    let meta = lstat(path)?;
    let bytes = read_plain(path, &meta, cap)?;
    if lstat(path)? != meta || inspect(path, Expect::File)? != chain {
        return Err(GitFailure::stale());
    }
    Ok(bytes)
}

/// The content of the file that one look at `path` found, `meta`: a plain one with one name, at
/// most `cap` bytes, read through a handle that is the same object, with the same size, write
/// time and change time, before and after. The caller answers for the folders on the way
/// ([`settled`]).
fn read_plain(path: &str, meta: &Meta, cap: usize) -> R<Vec<u8>> {
    use std::io::Read as _;
    if meta.kind != Kind::File || meta.stamp.identity.links != 1 {
        return Err(GitFailure::unsupported());
    }
    let size = usize::try_from(meta.size).map_err(|_| GitFailure::limit())?;
    if size > cap {
        return Err(GitFailure::limit());
    }
    let unavailable = |_| GitFailure::new(GitError::Unavailable);
    let mut file = std::fs::File::open(host(path)?).map_err(unavailable)?;
    let same = |file: &std::fs::File| handle_status(file).map(Meta::of) == Some(*meta);
    if !same(&file) {
        return Err(GitFailure::stale());
    }
    let mut bytes = Vec::with_capacity(size);
    let read = (&mut file).take(meta.size + 1).read_to_end(&mut bytes);
    if read.map_err(unavailable)? != size || !same(&file) {
        return Err(GitFailure::stale());
    }
    Ok(bytes)
}

/// Reads what is in `folder`, and refuses unless it is the same plain folder in a chain of plain
/// ones before and after: `read` is given the chain's identities.
fn settled<T>(folder: &str, read: impl FnOnce(&str) -> R<T>) -> R<T> {
    let chain = inspect(folder, Expect::Directory)?;
    let out = read(&chain)?;
    if inspect(folder, Expect::Directory)? != chain {
        return Err(GitFailure::stale());
    }
    Ok(out)
}

/// [`settled`] for a folder right inside one that is: the folder alone.
fn settled_inside<T>(folder: &str, read: impl FnOnce(&Meta) -> R<T>) -> R<T> {
    let meta = lstat(folder)?;
    if meta.kind != Kind::Directory {
        return Err(GitFailure::unsupported());
    }
    let out = read(&meta)?;
    // An empty folder that becomes a junction in its place is the same object.
    if lstat(folder).map(|m| (m.kind, m.stamp.identity))? != (meta.kind, meta.stamp.identity) {
        return Err(GitFailure::stale());
    }
    Ok(out)
}

/// Writes a new file of the private copy.
fn write_new(path: &str, bytes: &[u8]) -> R<()> {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(host(path)?)
        .map_err(|_| GitFailure::new(GitError::Unavailable))?;
    file.write_all(bytes)
        .map_err(|_| GitFailure::new(GitError::Unavailable))
}

/// Replaces a file of the private copy.
fn overwrite(path: &str, bytes: &[u8]) -> R<()> {
    std::fs::write(host(path)?, bytes).map_err(|_| GitFailure::new(GitError::Unavailable))
}

/// Gives a file of the private copy the last write time `time`.
fn set_modified(path: &str, time: SystemTime) -> R<()> {
    let file = std::fs::OpenOptions::new().write(true).open(host(path)?);
    file.and_then(|file| file.set_modified(time))
        .map_err(|_| GitFailure::new(GitError::Unavailable))
}

fn make_dir(path: &str) -> R<()> {
    std::fs::create_dir(host(path)?).map_err(|_| GitFailure::new(GitError::Unavailable))
}

/// Where `link`, which names `text`, leads, as a plain drive path, if it is one. A device form
/// (`\\?\`, `\??\`) must name a drive path: a volume GUID, `GLOBALROOT` or UNC target is
/// refused, never read as a relative name.
fn resolve_target(link: &str, text: &str) -> Option<String> {
    let device = text
        .strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix(r"\??\"));
    let text = device.unwrap_or(text);
    let bytes = text.as_bytes();
    let absolute = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
    if device.is_some() && !absolute {
        return None;
    }
    let (mut parts, rest): (Vec<&str>, &str) = if absolute {
        (vec![&text[..2]], &text[3..])
    } else if text.starts_with(['\\', '/']) || text.get(1..2) == Some(":") {
        return None;
    } else {
        let folder = paths::parent(link)?;
        let base: Vec<&str> = folder.trim_end_matches('\\').split('\\').collect();
        (base, text)
    };
    for part in rest.split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            part => parts.push(part),
        }
    }
    let path = if parts.len() == 1 {
        format!("{}\\", parts[0])
    } else {
        parts.join("\\")
    };
    plain_path(Path::new(&path))
}

// ---- the operation --------------------------------------------------------------------------

/// The status command, without the files it may be asked about alone: its answer starts with
/// `HEAD`.
const STATUS: [&str; 6] = [
    "status",
    "--porcelain=v2",
    "--branch",
    "-z",
    "--untracked-files=all",
    "--ignore-submodules=all",
];

/// Where Git reads the project's configuration from, in the private folder.
const SOURCE_CONFIG: &str = "source-config";

struct Run<'a> {
    root: &'a Root,
    cancel: &'a AtomicBool,
    deadline: Instant,
    temporary: Option<String>,
    write_started: bool,
    phase: GitReason,
    executable: String,
    base: Vec<String>,
    /// The repository's object folder once checked, named to the reading commands from then
    /// on.
    objects: Option<ObjectFolder>,
    nodes: usize,
    /// The combined entry budget (`GIT_LIMITS.nodes`).
    limit: usize,
    /// The memory each Git run may commit ([`Limits::memory`]).
    memory: usize,
    /// The output of a status ([`Limits::output`]).
    output: usize,
    timing: Timing,
}

/// What a witness of the metadata has seen.
#[derive(Default)]
struct Witnessed {
    hash: Sha256,
    nodes: usize,
    bytes: usize,
}

impl Run<'_> {
    fn check(&self) -> R<()> {
        self.stop().check()
    }

    /// What ends the operation, for looks on several threads.
    fn stop(&self) -> Stop<'_> {
        Stop {
            cancel: self.cancel,
            deadline: self.deadline,
        }
    }

    /// `directories.folder(root)`: the root is still the folder the grant froze.
    fn folder(&self) -> R<String> {
        self.check()?;
        if inspect(&self.root.path, Expect::Directory)? != self.root.chain {
            return Err(GitFailure::stale());
        }
        Ok(self.root.path.clone())
    }

    /// One Git run on the private copy; a reading command also finds the repository's objects
    /// once their folder is checked ([`Run::open_objects`]).
    fn invoke(&self, args: &[&str], cap: usize, io: Io<'_>) -> R<Vec<u8>> {
        let objects = self.objects.as_ref().filter(|_| !io.ignore_query);
        let reads = objects.map(ObjectFolder::path);
        self.call(args, cap, objects, |git, args, home, bounds| {
            let io = Io { reads, ..io };
            git_process::run(git, args, home, &|| self.cancelled(), bounds, io)
        })
    }

    /// The first part of what a reading command prints and whether that is not all of it
    /// ([`git_process::first_part`]), from the checked object folder: without one, refused.
    fn first_part(&self, args: &[&str], cap: usize) -> R<(Vec<u8>, bool)> {
        let objects = self.objects.as_ref();
        let objects = objects.ok_or(GitFailure::new(GitError::Invalid))?;
        self.call(args, cap, Some(objects), |git, args, home, bounds| {
            let reads = objects.path();
            git_process::first_part(git, args, home, &|| self.cancelled(), bounds, reads)
        })
    }

    /// One Git run that writes in the private copy and is never told where the repository's
    /// objects are: a command that writes objects would refresh the times of those it finds.
    fn prepare(&self, args: &[&str], cap: usize, io: Io<'_>) -> R<Vec<u8>> {
        self.call(args, cap, None, |git, args, home, bounds| {
            let io = Io { reads: None, ..io };
            git_process::run(git, args, home, &|| self.cancelled(), bounds, io)
        })
    }

    /// A read that answers none with the exit code `none` ([`git_process::query`]).
    fn query(&self, args: &[&str], none: i32) -> R<Option<Vec<u8>>> {
        #[cfg(test)]
        if QUERY_NONE.with(|q| args.first().is_some_and(|a| q.borrow().contains(a))) {
            return Ok(None);
        }
        let objects = self.objects.as_ref();
        let reads = objects.map(ObjectFolder::path);
        self.call(args, 4096, objects, |git, args, home, bounds| {
            git_process::query(git, args, home, &|| self.cancelled(), bounds, none, reads)
        })
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// One Git run on the private copy: `run`, with the executable, the full arguments, the
    /// temporary home and the bounds. The object folder it is told about, if any (`objects`),
    /// is the one checked, right before and right after it ([`ObjectFolder::unchanged`]).
    fn call<T>(
        &self,
        args: &[&str],
        cap: usize,
        objects: Option<&ObjectFolder>,
        run: impl FnOnce(&str, &[String], &Path, Bounds) -> R<T>,
    ) -> R<T> {
        self.check()?;
        let home = self
            .temporary
            .as_deref()
            .ok_or(GitFailure::new(GitError::Invalid))?;
        let mut full = self.base.clone();
        full.extend(args.iter().map(|a| (*a).to_owned()));
        if let Some(folder) = objects {
            #[cfg(test)]
            edit_objects(args, false);
            folder.unchanged()?;
            #[cfg(test)]
            edit_objects(args, true);
        }
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        let bounds = Bounds {
            output: cap,
            time: remaining.max(Duration::from_millis(1)),
            memory: self.memory,
        };
        self.timing.ran();
        let output = run(&self.executable, &full, Path::new(home), bounds)?;
        self.check()?;
        self.folder()?;
        if let Some(folder) = objects {
            folder.unchanged()?;
        }
        Ok(output)
    }

    /// The one index write (`apply --cached` on the real index). It starts only with
    /// enough of the operation left ([`write_budget`]); once started, neither the operation's
    /// cancellation nor its deadline stops it (a killed Git could leave `index.lock`
    /// behind): it has its own bound, [`WRITE_BOUND`], and a job the app's closing does not
    /// end. Its outcome is still checked afterwards. Refused memory, Git ends by itself,
    /// leaves the index as it was and can still leave `index.lock` behind.
    fn invoke_write(&mut self, args: &[&str], io: Io<'_>) -> R<Vec<u8>> {
        self.check()?;
        write_budget(self.deadline.saturating_duration_since(Instant::now()))?;
        let home = self
            .temporary
            .as_deref()
            .ok_or(GitFailure::new(GitError::Invalid))?;
        let mut full = self.base.clone();
        full.extend(args.iter().map(|a| (*a).to_owned()));
        let bounds = Bounds {
            output: OUTPUT,
            time: WRITE_BOUND,
            memory: self.memory,
        };
        self.write_started = true;
        self.timing.ran();
        #[cfg(test)]
        edit_objects(args, true);
        let home = Path::new(home);
        let output = git_process::run(&self.executable, &full, home, &|| false, bounds, io)?;
        self.check()?;
        self.folder()?;
        Ok(output)
    }

    /// `metadataWitness`: the whole refs namespace (`refs/`, `packed-refs`, `reftable/`),
    /// HEAD, config, the info rules and (with `index`) the index, by identity, times and
    /// content.
    fn metadata_witness(&self, git: &str, index: bool) -> R<String> {
        let mut names = vec!["config", "info"];
        names.extend(REFERENCES);
        if index {
            names.push("index");
        }
        self.witness(git, &names)
    }

    /// The witness of the metadata entries `names` (files or whole folders; `info`: its two
    /// files of rules), by identity, times and content.
    fn witness(&self, git: &str, names: &[&str]) -> R<String> {
        settled(git, |chain| {
            let mut seen = Witnessed::default();
            seen.hash.update(chain.as_bytes());
            for name in names {
                self.visit(&paths::join(git, name), name, 0, &mut seen)?;
            }
            Ok(hex(&seen.hash.finish()))
        })
    }

    /// Adds what is at `path`, whose name from the metadata folder is `name`, to what is seen.
    fn visit(&self, path: &str, name: &str, depth: usize, seen: &mut Witnessed) -> R<()> {
        self.check()?;
        seen.nodes += 1;
        if seen.nodes > self.limit || depth > 32 {
            return Err(GitFailure::limit());
        }
        seen.hash.update(name.as_bytes()).update(b"\0");
        let Some(meta) = look(path)? else {
            seen.hash.update(b"absent");
            return Ok(());
        };
        if meta.kind != Kind::Directory {
            seen.bytes += meta.size as usize;
            if seen.bytes > METADATA {
                return Err(GitFailure::limit());
            }
            let data = read_plain(path, &meta, METADATA)?;
            seen.hash.update(meta.witness().as_bytes()).update(&data);
            return Ok(());
        }
        settled_inside(path, |folder| {
            let identity = identity_text(folder.stamp.identity);
            seen.hash.update(identity.as_bytes()).update(b"\0");
            let mut children = Vec::new();
            if name == "info" {
                children.extend(["attributes", "exclude"].map(str::to_owned));
            } else {
                for raw in list(path)? {
                    self.check()?;
                    if children.len() + seen.nodes >= self.limit {
                        return Err(GitFailure::limit());
                    }
                    match raw?.as_str() {
                        Some(name) if names::shown(name).is_ok() => children.push(name.to_owned()),
                        _ => return Err(GitFailure::unsupported()),
                    }
                }
                children.sort();
            }
            for child in children {
                let inner = format!("{name}\\{child}");
                self.visit(&paths::join(path, &child), &inner, depth + 1, seen)?;
            }
            Ok(())
        })
    }

    /// `objects`: checked `cat-file` batches of at most a page of objects, each hashed with
    /// the `format`'s digest.
    fn objects(&self, oids: &[String], kind: ObjectKind, format: ObjectFormat) -> R<Vec<Vec<u8>>> {
        if oids.is_empty() {
            return Ok(Vec::new());
        }
        history::check_batch(oids, format)?;
        let input = history::batch_input(oids);
        let check = self.invoke(
            &["cat-file", "--batch-check"],
            8192,
            Io {
                input: &input,
                ..Io::default()
            },
        )?;
        let headers = history::batch_headers(&check, oids, kind)?;
        let mut out = Vec::with_capacity(oids.len());
        for (range, total) in history::batch_chunks(&headers)? {
            let input = history::batch_input(&oids[range.clone()]);
            let frames = self.invoke(
                &["cat-file", "--batch"],
                total,
                Io {
                    input: &input,
                    ..Io::default()
                },
            )?;
            let headers = &headers[range.clone()];
            for body in history::batch_frames(&frames, headers, &oids[range], kind, format)? {
                out.push(body.to_vec());
            }
        }
        Ok(out)
    }

    fn object(&self, oid: &str, kind: ObjectKind, format: ObjectFormat) -> R<Vec<u8>> {
        self.objects(&[oid.to_owned()], kind, format)?
            .pop()
            .ok_or_else(GitFailure::unsupported)
    }
}

/// What runs a status, a comparison or an index action off the UI thread: [`run`], unless a
/// view test scripts the replies.
pub type Runner =
    std::sync::Arc<dyn Fn(&mut GitStore, Request, &Root, &AtomicBool) -> R<Reply> + Send + Sync>;

/// Runs one operation to completion (`GitStore.inspect`); called off the UI thread with the
/// store, the root and the operation's cancellation flag.
pub fn run(store: &mut GitStore, request: Request, root: &Root, cancel: &AtomicBool) -> R<Reply> {
    run_with(store, request, root, cancel, Limits::default())
}

/// [`run`] with explicit budgets.
pub fn run_with(
    store: &mut GitStore,
    request: Request,
    root: &Root,
    cancel: &AtomicBool,
    limits: Limits,
) -> R<Reply> {
    let history_op = request.history();
    let (first_page, snapshot) = (request == Request::History, request.snapshot());
    let owns = match request {
        Request::HistoryPage { snapshot, .. }
        | Request::HistoryCommit { snapshot, .. }
        | Request::HistoryCompare { snapshot, .. } => store.owns(root.id, snapshot),
        _ => true,
    };
    if history_op && !owns {
        return Err(GitFailure::stale());
    }
    if first_page {
        store.history = None;
    }
    let mut run = Run {
        root,
        cancel,
        deadline: Instant::now() + limits.timeout,
        temporary: None,
        write_started: false,
        phase: GitReason::Layout,
        executable: String::new(),
        base: Vec::new(),
        objects: None,
        nodes: 0,
        limit: limits.nodes,
        memory: limits.memory,
        output: limits.output,
        timing: Timing::start(),
    };
    let mut checked_head = false;
    let mut publish: Publish = None;
    let result = body(store, request, &mut run, &mut checked_head, &mut publish);
    run.timing.mark(Phase::Unfinished);
    let result = result.map_err(|error| {
        if history_op && !checked_head {
            store.history = None;
            if !first_page && !matches!(error.kind, GitError::Timeout | GitError::Limit) {
                return GitFailure::stale();
            }
        }
        if run.write_started {
            return GitError::Uncertain.into();
        }
        error.or_reason(run.phase)
    });
    // `finish`: cleanup, the grant once more, then the history snapshot is published.
    let finish = (|| -> R<()> {
        // `rm(temporary, { force, maxRetries: 3 })`: a folder that cannot be removed fails
        // the operation (uncertain once the write started).
        if let Some(temporary) = run.temporary.take() {
            let target = host(&temporary)?;
            let mut removed = false;
            for attempt in 0..4u64 {
                match std::fs::remove_dir_all(&target) {
                    Ok(()) => removed = true,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => removed = true,
                    Err(_) => std::thread::sleep(Duration::from_millis(100 * (attempt + 1))),
                }
                if removed {
                    break;
                }
            }
            if !removed {
                return Err(GitError::Unavailable.into());
            }
        }
        run.check()?;
        if let Err(error) = run.folder() {
            if history_op {
                store.history = None;
            }
            return Err(error);
        }
        run.timing.mark(Phase::Cleanup);
        if let Some((witness, apply)) = publish.take() {
            let git = paths::join(&root.path, ".git");
            let republished = (|| {
                if run.witness(&git, &REFERENCES)? != witness {
                    return Err(GitFailure::stale());
                }
                run.folder()?;
                run.check()
            })();
            match republished {
                Ok(()) => apply(store),
                Err(error) => {
                    store.history = None;
                    return Err(
                        if matches!(error.kind, GitError::Timeout | GitError::Limit) {
                            error
                        } else {
                            GitFailure::stale()
                        },
                    );
                }
            }
        }
        Ok(())
    })();
    store.timing = run.timing.record();
    let ended = match finish {
        Err(_) if run.write_started => Err(GitError::Uncertain.into()),
        Err(error) => Err(error),
        Ok(()) => result,
    };
    // A status that fails leaves nothing of the last one. One that was stopped, or met a file
    // that changed or went, leaves it, or its own where it was stopped at its end: a file saved
    // meanwhile is answered from it.
    if snapshot && ended.as_ref().is_err_and(|e| !e.kind.is_passing()) {
        store.forget();
    }
    ended
}

/// A history snapshot to publish once the original's reference witness still holds.
type Publish = Option<(String, Box<dyn FnOnce(&mut GitStore)>)>;

fn body(
    store: &mut GitStore,
    request: Request,
    run: &mut Run<'_>,
    checked_head: &mut bool,
    publish: &mut Publish,
) -> R<Reply> {
    if let Request::Paths(files) = &request {
        return run.scoped(store, files);
    }
    let history_op = request.history();
    let path = run.folder()?;
    let git = run.layout(&path)?;
    let mutation = request.mutation();
    let selected = mutation.and_then(|(id, _)| {
        store
            .status
            .as_ref()
            .filter(|(r, _)| *r == run.root.id)
            .and_then(|(_, status)| status.change(id).cloned())
    });
    let authority = store.authority.clone();
    if mutation.is_some() && (selected.is_none() || authority.is_none()) {
        return Err(GitFailure::stale());
    }
    let mut witnessed: Option<String> = None;
    if history_op {
        let read = run.witness(&git, &REFERENCES)?;
        if let Some((_, state)) = &store.history
            && state.witness != read
        {
            store.history = None;
            return Err(GitFailure::stale());
        }
        witnessed = Some(read);
        *checked_head = true;
    }
    // For the base the status leaves: without it, the next save asks about everything.
    let steering = (request == Request::Status).then(|| run.steering(&git).ok());
    let metadata = if matches!(request, Request::Compare(_)) || history_op {
        String::new()
    } else {
        run.metadata_witness(&git, true)?
    };
    run.timing.mark(Phase::Witness);
    if let (Some((_, stage)), Some(change), Some(authority)) = (mutation, &selected, &authority) {
        run.permitted((&path, &git), &metadata, (change, authority), stage)?;
    }
    run.executable = git_process::resolve_executable()?;
    // Without it Git's version is asked each time, and no base is left.
    let program = Program::of(&run.executable).ok();
    let mut copy = run.private_copy(&path, &git, history_op)?;
    // A write starts from nothing that was kept.
    if mutation.is_some() {
        store.known = Known::default();
    }
    let (version, checked) = run.configured(&mut store.known, program.as_ref(), &mut copy)?;
    let format = checked.format();
    let original = copy.index.take();
    let entries = original
        .as_ref()
        .map(|(bytes, _)| index_entries::entries(bytes, format, run.limit))
        .transpose()
        .map_err(|error| error.or_reason(GitReason::Index))?;
    let private = run.references(&mut store.known, &git, &mut copy, (&version, &checked))?;
    let times = objects::times(&git).unwrap_or_default();
    run.open_objects(&git, format)?;
    run.timing.mark(Phase::Objects);
    run.phase = GitReason::Metadata;
    // `HEAD`'s branch and commit, read by Git, before the history and the write run. A status
    // tells them itself, and a comparison reads `HEAD`'s tree directly.
    let head = match request {
        Request::Compare(_) | Request::Status => None,
        _ => Some(run.head(&mut store.known, format)?),
    };
    run.timing.mark(Phase::Setup);
    if let (Some(witnessed), Some(head)) = (witnessed, &head) {
        return history_read(
            store,
            request,
            run,
            head.clone(),
            witnessed,
            publish,
            format,
        );
    }
    run.phase = GitReason::Index;
    let shadow = copy.shadow.as_str();
    let read = entries.as_ref().zip(original.as_ref());
    let expanded;
    let tracked = match read {
        Some((entries, (_, time))) if entries.sparse() => {
            run.give_index(shadow, entries.written(), *time)?;
            expanded = run.tracked(format)?;
            &expanded
        }
        Some((entries, _)) => entries.listed(),
        None => &[][..],
    };
    let names = Names::of(tracked);
    run.timing.mark(Phase::Setup);
    run.phase = GitReason::WorktreeSpecial;
    let reach = walk::reach_of(&version, &private, copy.exclude.as_deref());
    let mut tree = run.working_tree(
        &path,
        (tracked, &names),
        checked.folds_case(),
        (reach, &store.known.answers),
    )?;
    if let Request::Compare(id) = request {
        run.timing.mark(Phase::Walk);
        return compare(store, run, &path, id, format);
    }
    if let (Some((_, stage)), Some(change), Some(authority)) = (mutation, selected, authority) {
        // What the write will have Git read, it reads in the private folder first: the same
        // bytes, where they are an ordinary index.
        let bytes = original.as_ref().map(|(bytes, _)| bytes.as_slice());
        let ordinary = index::ordinary(bytes, format);
        if let Some((entries, timed)) = read {
            if ordinary.is_ok() {
                run.give_index(shadow, timed.0.clone(), timed.1)?;
            } else {
                run.closing(&path, shadow, tracked, entries, timed.1, &mut tree)?;
            }
        }
        run.timing.mark(Phase::Walk);
        let write = Write {
            path: &path,
            git: &git,
            shadow,
            tree: &tree,
            original: bytes,
            entries: ordinary,
            change: &change,
            stage,
            unborn: head.is_some_and(|head| head.oid.is_none()),
            metadata: &metadata,
            authority: &authority,
            format,
        };
        return mutate(store, run, write);
    }
    if request != Request::Status {
        return Err(GitFailure::stale());
    }
    let index = read
        .map(|(entries, (_, time))| run.closing(&path, shadow, tracked, entries, *time, &mut tree))
        .transpose()?;
    let ordinary = entries.as_ref().is_none_or(|e| e.ordinary(&names));
    run.timing.mark(Phase::Walk);
    let seen = Seen {
        program,
        shadow,
        steering: steering.flatten(),
        times,
        version,
        config: &checked,
        names,
        tree,
        index,
        ordinary,
    };
    // Nothing below reads them, and Git's run is when the most memory is held.
    drop(entries);
    drop(original);
    shown(store, run, (&path, &git), metadata, seen)
}

/// The end of a whole status of the project at `path`, whose metadata is at `git` with the
/// witness `metadata`: what Git says of what was `seen`, what allows a write of each change, and
/// what the next statuses start from.
fn shown(
    store: &mut GitStore,
    run: &mut Run<'_>,
    (path, git): (&str, &str),
    metadata: String,
    mut seen: Seen<'_>,
) -> R<Reply> {
    let (head, mut changes, more) = run.whole(store, &seen.tree, seen.config.format())?;
    store.known.keep(seen.tree.answers(path, run.stop())?);
    // An action shows in the list alone, so the files past it are not read.
    let rows = git_status::listed_mut(&mut changes);
    let files = run.authorize(path, Some(&seen.tree), seen.ordinary, rows)?;
    if metadata != run.metadata_witness(git, true)? {
        return Err(GitFailure::stale());
    }
    #[cfg(test)]
    edit_objects(&["witnessed"], true);
    // Nothing here refuses the status: without a base, a save asks about everything.
    let left = run.leave(seen, &head);
    run.check()?;
    run.timing.mark(Phase::Verify);
    let (branch, detached) = head.shown();
    let status = GitStatus {
        name: paths::basename(path).to_owned(),
        branch,
        detached,
        changes,
        more,
    };
    let status = store.publish(run.root.id, status);
    run.timing.mark(Phase::Parse);
    store.authority = Some(Authority { metadata, files });
    store.base = left.ok();
    Ok(Reply::Status(status))
}

/// The change `id` of the last status in the project at `path`: its file in `HEAD` and as it is
/// saved now.
fn compare(store: &GitStore, run: &Run<'_>, path: &str, id: u64, format: ObjectFormat) -> R<Reply> {
    let change = store
        .status
        .as_ref()
        .filter(|(r, _)| *r == run.root.id)
        .and_then(|(_, status)| status.change(id).cloned())
        .ok_or_else(GitFailure::stale)?;
    if change.untracked || change.conflict {
        return Err(GitFailure::unsupported());
    }
    let listed = change.previous.as_deref().unwrap_or(&change.name);
    let tree_rows = run.invoke(
        &["ls-tree", "-z", "HEAD", "--", listed],
        OUTPUT,
        Io::default(),
    )?;
    let tree_rows = git_status::decode(&tree_rows)?.to_owned();
    let tree_rows: Vec<&str> = tree_rows.split('\0').filter(|r| !r.is_empty()).collect();
    let mut original = Vec::new();
    if let Some(first) = tree_rows.first() {
        let (_, oid, _) = listing::tree_blob(first, format).ok_or_else(GitFailure::unsupported)?;
        if tree_rows.len() != 1 {
            return Err(GitFailure::unsupported());
        }
        original = run.blob(oid, format)?;
    }
    let working = join(path, &change.name);
    let present = exists(&working)?;
    let modified = if present {
        bounded_read(&working, TEXT)?
    } else {
        Vec::new()
    };
    if !present && change.index != 'D' && change.working != 'D' {
        return Err(GitFailure::stale());
    }
    run.check()?;
    Ok(Reply::Comparison(GitComparison {
        name: change.name,
        original: git_status::text(&original)?,
        modified: git_status::text(&modified)?,
        basis: WORKING_BASIS,
    }))
}

/// What an index write starts from.
struct Write<'a> {
    path: &'a str,
    git: &'a str,
    /// The private metadata folder.
    shadow: &'a str,
    tree: &'a Worktree,
    /// The bytes of the project's index, none where it has none, and its entries, where it is an
    /// ordinary one: the private folder holds the same bytes then.
    original: Option<&'a [u8]>,
    entries: R<Vec<IndexEntry>>,
    change: &'a GitChange,
    /// Stage, or Unstage.
    stage: bool,
    /// Whether Git read `HEAD` as an unborn branch.
    unborn: bool,
    metadata: &'a str,
    authority: &'a Authority,
    /// The repository's: of every index read here and every object name.
    format: ObjectFormat,
}

/// The index write.
fn mutate(store: &mut GitStore, run: &mut Run<'_>, write: Write<'_>) -> R<Reply> {
    let Write {
        path,
        git,
        shadow,
        tree,
        original,
        entries,
        change,
        stage,
        unborn,
        metadata,
        authority,
        format,
    } = write;
    let working = join(path, &change.name);
    let index_path = paths::join(git, "index");
    let mut file = OneFile {
        name: &change.name,
        new: change.untracked,
    };
    let fresh = run.rows_of(file, store, tree, format)?;
    let fresh = fresh.iter().find(|entry| entry.name == change.name);
    let same = fresh.is_some_and(|f| {
        f.index == change.index
            && f.working == change.working
            && f.previous == change.previous
            && !f.conflict
            && f.untracked == change.untracked
    });
    if !same {
        return Err(GitFailure::stale());
    }
    let entries = entries.map_err(|e| e.or_reason(GitReason::Index))?;
    let old = entries.iter().find(|e| e.name == change.name).cloned();
    // From here to the patch, every command that writes works in the private folder alone
    // (`prepare`), which holds the two contents the patch is made of.
    if let Some(old) = &old {
        run.keep_blob(&old.oid, format)?;
    }
    let mut target: Option<IndexEntry> = None;
    if stage && exists(&working)? {
        let input = bounded_read(&working, TEXT)?;
        let path_arg = format!("--path={}", change.name);
        let oid = run.prepare(
            &["-C", path, "hash-object", "-w", &path_arg, "--stdin"],
            256,
            Io {
                input: &input,
                ..Io::default()
            },
        )?;
        let oid = listing::printed(&oid, format)?;
        // Stored as read, or converted by a rule: then its size is checked again.
        if format.object_name("blob", &input) != oid {
            run.blob(&oid, format)?;
        }
        target = Some(IndexEntry {
            name: change.name.clone(),
            mode: old
                .as_ref()
                .map_or_else(|| "100644".to_owned(), |o| o.mode.clone()),
            oid,
        });
    } else if !stage {
        // Unstaging on an unborn branch removes the entry, which Git lists as added there;
        // otherwise it takes `HEAD`'s.
        if unborn && change.index != 'A' {
            return Err(GitFailure::stale());
        }
        if !unborn {
            let rows = run.invoke(
                &["ls-tree", "-z", "HEAD", "--", &change.name],
                OUTPUT,
                Io::default(),
            )?;
            let rows = git_status::decode(&rows)?.to_owned();
            let rows: Vec<&str> = rows.split('\0').filter(|r| !r.is_empty()).collect();
            if let Some(first) = rows.first() {
                let Some((mode, oid, _)) = listing::tree_blob(first, format)
                    .filter(|(_, _, named)| *named == change.name && rows.len() == 1)
                else {
                    return Err(GitFailure::unsupported());
                };
                target = Some(IndexEntry {
                    name: change.name.clone(),
                    mode: mode.to_owned(),
                    oid: oid.to_owned(),
                });
                run.keep_blob(oid, format)?;
            }
        }
    }
    if let (Some(old), Some(target)) = (&old, &target)
        && old.mode != target.mode
    {
        return Err(GitFailure::unsupported());
    }
    match &target {
        Some(target) => run.cache(target)?,
        None => {
            let args = ["update-index", "--force-remove", "--", &change.name];
            run.prepare(&args, OUTPUT, Io::default())?;
        }
    }
    // By now the index has the file, or no longer lists it: a rename or a conflict is between
    // files of the index and of `HEAD`.
    file.new = false;
    let prospective = run.rows_of(file, store, tree, format)?;
    if prospective.iter().any(|e| {
        (e.name == change.name || e.previous.as_deref() == Some(change.name.as_str()))
            && (e.previous.is_some() || e.conflict)
    }) {
        return Err(GitFailure::unsupported());
    }
    // The patch is between two trees of this one entry: the rest of the index is in neither.
    let before_tree = run.tree_of(shadow, old.as_ref(), format)?;
    let after_tree = run.tree_of(shadow, target.as_ref(), format)?;
    overwrite(&join(shadow, "info/attributes"), b"* -diff\n")?;
    let patch = run.prepare(
        &[
            "diff-tree",
            "-p",
            "--binary",
            "--full-index",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            &before_tree,
            &after_tree,
            "--",
            &change.name,
        ],
        OUTPUT,
        Io::default(),
    )?;
    let rendered = git_status::decode(&patch)?;
    let patch = patch::checked(rendered, old.as_ref(), target.as_ref(), format)
        .map_err(|e| e.or_reason(GitReason::Index))?;
    if let (true, Some(target)) = (stage, &target) {
        run.check_place(shadow, &target.oid, format)?;
    }
    // The whole object folder once more, and still the one the reads used.
    let objects = run.check_objects(git, format)?;
    if run.objects.as_ref() != Some(&objects) {
        return Err(GitFailure::stale());
    }
    let fixed = run.metadata_witness(git, false)?;
    if run.metadata_witness(git, true)? != metadata
        || Some(&run.action_witness(path, &change.name)?) != authority.files.get(&change.id)
    {
        return Err(GitFailure::stale());
    }
    // The configuration is still the one the format was read from, and the real index has the
    // bytes of the one the patch was made from.
    #[cfg(test)]
    for (name, bytes) in LATE_WRITES.with(std::cell::RefCell::take) {
        overwrite(&paths::join(git, name), &bytes)?;
    }
    let copied = paths::parent(shadow).map(|home| paths::join(home, SOURCE_CONFIG));
    let copied = bounded_read(&copied.ok_or(GitError::Invalid)?, 64 * 1024)?;
    if bounded_read(&paths::join(git, "config"), 64 * 1024)? != copied {
        return Err(GitFailure::stale());
    }
    let real = exists(&index_path)?
        .then(|| bounded_read(&index_path, METADATA))
        .transpose()?;
    if real.as_deref() != original {
        let special = |_| GitFailure::with(GitError::Unsupported, GitReason::Index);
        index::ordinary(real.as_deref(), format).map_err(special)?;
        return Err(GitFailure::stale());
    }
    run.folder()?;
    objects.unchanged()?;
    // Too little time left: refuse before anything is written (the snapshot stays).
    write_budget(run.deadline.saturating_duration_since(Instant::now()))?;
    store.forget();
    run.invoke_write(
        &["apply", "--cached", "--binary", "--whitespace=nowarn"],
        Io {
            input: patch.as_bytes(),
            index: Some(&index_path),
            objects: Some(objects.path()),
            ..Io::default()
        },
    )?;
    let mut actual = index::ordinary(Some(&bounded_read(&index_path, METADATA)?), format)?;
    let mut expected: Vec<IndexEntry> = entries
        .into_iter()
        .filter(|e| e.name != change.name)
        .chain(target)
        .collect();
    actual.sort_by(|a, b| a.name.cmp(&b.name));
    expected.sort_by(|a, b| a.name.cmp(&b.name));
    if actual != expected
        || fixed != run.metadata_witness(git, false)?
        || Some(&run.action_witness(path, &change.name)?) != authority.files.get(&change.id)
        || objects.unchanged().is_err()
    {
        return Err(GitError::Uncertain.into());
    }
    Ok(Reply::Mutated)
}

/// `GitHistoryStore.read`: a page, a commit's details or a historical comparison, from the
/// private copy, every object name of `format`; `head` is the private copy's `HEAD`, which a
/// snapshot's later reads must find at the commit it witnessed, and the retained state is
/// published only after the grant and the original's reference `witness` hold.
fn history_read(
    store: &mut GitStore,
    request: Request,
    run: &mut Run<'_>,
    head: Head,
    witness: String,
    publish: &mut Publish,
    format: ObjectFormat,
) -> R<Reply> {
    let root = run.root.id;
    let state = if request == Request::History {
        HistoryState {
            snapshot: store.issue(),
            witness: witness.clone(),
            head: head.oid.clone(),
            cursor: None,
            next: head.oid.clone(),
            commits: BTreeMap::new(),
            bytes: 0,
            detail: None,
        }
    } else {
        store
            .history
            .as_ref()
            .filter(|(r, _)| *r == root)
            .map(|(_, s)| s.clone())
            .ok_or_else(GitFailure::stale)?
    };
    // The private copy's `HEAD` resolves to the commit the snapshot witnessed.
    if store
        .history
        .as_ref()
        .is_some_and(|(_, s)| s.witness != witness || s.head != head.oid)
    {
        store.history = None;
        return Err(GitFailure::stale());
    }
    match request {
        Request::History | Request::HistoryPage { .. } => {
            if let Request::HistoryPage { cursor, .. } = request
                && state.cursor != Some(cursor)
            {
                return Err(GitFailure::stale());
            }
            let remaining = HISTORY_PAGE.min(HISTORY_COMMITS - state.commits.len());
            if remaining == 0 {
                return Err(GitFailure::limit());
            }
            let oids = match &state.next {
                Some(next) => history::lines(&run.invoke(
                    &[
                        "log",
                        "--first-parent",
                        "--no-notes",
                        "--no-decorate",
                        "--no-use-mailmap",
                        "--no-show-signature",
                        "--color=never",
                        "--format=%H",
                        &format!("--max-count={}", remaining + 1),
                        next,
                        "--",
                    ],
                    4096,
                    Io::default(),
                )?)?,
                None => Vec::new(),
            };
            let distinct: HashSet<&String> = oids.iter().collect();
            if oids.len() > remaining + 1
                || state.next.as_ref().is_some_and(|n| oids.first() != Some(n))
                || !oids.iter().all(|o| format.oid(o))
                || distinct.len() != oids.len()
            {
                return Err(GitFailure::unsupported());
            }
            let existing: HashSet<&String> = state.commits.values().collect();
            if oids.iter().any(|o| existing.contains(o)) {
                return Err(GitFailure::unsupported());
            }
            let listed: Vec<String> = oids.iter().take(remaining).cloned().collect();
            let mut commits = state.commits.clone();
            let mut summaries = Vec::new();
            let mut summary_bytes = 0;
            for (i, bytes) in run
                .objects(&listed, ObjectKind::Commit, format)?
                .into_iter()
                .enumerate()
            {
                let value = history::parse_commit(&bytes, format)?;
                if value.parents.first() != oids.get(i + 1) {
                    return Err(GitFailure::unsupported());
                }
                let token = store.issue();
                commits.insert(token, listed[i].clone());
                let summary = Summary {
                    id: token,
                    hash: listed[i][..12].to_owned(),
                    author: value.author,
                    date: value.date,
                    subject: value.subject,
                };
                summary_bytes += summary.bytes();
                if summary_bytes > HISTORY_PAGE_BYTES {
                    return Err(GitFailure::limit());
                }
                summaries.push(summary);
            }
            let next = oids.get(remaining).cloned();
            let limited = next.is_some() && commits.len() == HISTORY_COMMITS;
            let cursor = (next.is_some() && !limited).then(|| store.issue());
            let page = Page {
                snapshot: state.snapshot,
                commits: summaries,
                cursor,
                detached: head.reference.is_none(),
                unborn: head.oid.is_none(),
                limited,
            };
            let page_bytes = page.bytes();
            // Each listed commit retains its name and its parent's.
            let bytes = state.bytes + page_bytes + listed.len() * 2 * format.hex_len();
            if page_bytes > HISTORY_PAGE_BYTES || bytes > HISTORY_RETAINED_BYTES {
                return Err(GitFailure::limit());
            }
            let detail = store
                .history
                .as_ref()
                .filter(|(_, s)| s.snapshot == state.snapshot)
                .and_then(|(_, s)| s.detail.clone());
            if let Some((_, files)) = &detail
                && bytes + HistoryState::held_bytes(files, format) > HISTORY_RETAINED_BYTES
            {
                return Err(GitFailure::limit());
            }
            let updated = HistoryState {
                snapshot: state.snapshot,
                witness: witness.clone(),
                head: state.head,
                cursor,
                next,
                commits,
                bytes,
                detail,
            };
            *publish = Some((
                witness,
                Box::new(move |store: &mut GitStore| store.history = Some((root, updated))),
            ));
            Ok(Reply::Page(page))
        }
        Request::HistoryCommit { commit, .. } => {
            let oid = state
                .commits
                .get(&commit)
                .cloned()
                .ok_or_else(GitFailure::stale)?;
            let commit_bytes = run.object(&oid, ObjectKind::Commit, format)?;
            let value = history::parse_commit(&commit_bytes, format)?;
            let parent = value.parents.first().cloned();
            if let Some(parent) = &parent {
                run.object(parent, ObjectKind::Commit, format)?;
            }
            let mut args = vec![
                "diff-tree",
                "-r",
                "--raw",
                "-z",
                "--no-commit-id",
                "--no-abbrev",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--color=never",
            ];
            match &parent {
                Some(parent) => {
                    args.push(parent);
                    args.push(&oid);
                }
                None => {
                    args.push("--root");
                    args.push(&oid);
                }
            }
            args.push("--");
            let raw = run.invoke(&args, OUTPUT, Io::default())?;
            let files: Vec<Changed> = history::changed_files(&raw, format, &mut || store.issue())?;
            let detail = Detail {
                id: commit,
                hash: oid[..12].to_owned(),
                author: value.author,
                date: value.date,
                subject: value.subject,
                message: value.message,
                parents: value.parents.iter().map(|p| p[..12].to_owned()).collect(),
                files: files
                    .iter()
                    .map(|f| history::File {
                        id: f.id,
                        name: f.name.clone(),
                        status: f.status,
                    })
                    .collect(),
            };
            if state.bytes + HistoryState::held_bytes(&files, format) + detail.bytes()
                > HISTORY_RETAINED_BYTES
            {
                return Err(GitFailure::limit());
            }
            let mut updated = state;
            updated.detail = Some((commit, files));
            *publish = Some((
                witness,
                Box::new(move |store: &mut GitStore| store.history = Some((root, updated))),
            ));
            Ok(Reply::Commit(detail))
        }
        Request::HistoryCompare { commit, file, .. } => {
            state.commits.get(&commit).ok_or_else(GitFailure::stale)?;
            let changed = state
                .detail
                .as_ref()
                .filter(|(c, _)| *c == commit)
                .and_then(|(_, files)| files.iter().find(|f| f.id == file).cloned())
                .ok_or_else(GitFailure::stale)?;
            let plain = |mode: &str| matches!(mode, "000000" | "100644" | "100755");
            if !plain(&changed.before.mode) || !plain(&changed.after.mode) {
                return Err(GitFailure::with(
                    GitError::Unsupported,
                    GitReason::HistoryMode,
                ));
            }
            let content = |side: &history::Side| -> R<String> {
                if side.mode == "000000" {
                    return Ok(String::new());
                }
                let bytes = run.object(&side.oid, ObjectKind::Blob, format)?;
                history::literal(&bytes)
                    .map_err(|_| GitFailure::with(GitError::Unsupported, GitReason::HistoryBinary))
            };
            let original = content(&changed.before)?;
            let modified = content(&changed.after)?;
            Ok(Reply::Comparison(GitComparison {
                name: changed.name,
                original,
                modified,
                basis: HISTORY_BASIS,
            }))
        }
        _ => Err(GitError::Invalid.into()),
    }
}

/// A test's change to a private copy, given the copy's metadata folder.
#[cfg(test)]
type PrivateEdit = Box<dyn FnOnce(&str)>;

/// A test's change to the repository around the first run of a command that reads its objects
/// in place: the command, whether the change comes after the check right before the run (or
/// before it), and the change.
#[cfg(test)]
type ObjectsEdit = (&'static str, bool, Box<dyn FnOnce()>);

#[cfg(test)]
thread_local! {
    /// The last private folder this thread created (tests check its removal).
    static LAST_TEMPORARY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// A private configuration that replaces the one rendered from the repository's (tests of
    /// the write's format check).
    static PRIVATE_CONFIG: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// Metadata files (by name in the real `.git`) written over after the write's last witness
    /// check (tests of its checks of the configuration and the index).
    static LATE_WRITES: std::cell::RefCell<Vec<(&'static str, Vec<u8>)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// A change to the private copy once it is made, before Git reads it (tests of what the
    /// copy's `HEAD` must resolve to).
    static PRIVATE_EDIT: std::cell::RefCell<Option<PrivateEdit>> = const { std::cell::RefCell::new(None) };
    /// A change made while Git reads the repository's objects in place (tests of the check
    /// around each of those runs), or once a status found the metadata as it was (`witnessed`).
    static OBJECTS_EDIT: std::cell::RefCell<Option<ObjectsEdit>> = const { std::cell::RefCell::new(None) };
    /// The Git queries (by their command; `for-each-ref`: an empty listing) that answer none
    /// without running (tests of a read of `HEAD` that fails as if the branch were missing).
    static QUERY_NONE: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Makes the change [`OBJECTS_EDIT`] holds for the command `args`, once; `checked`: the object
/// folder was just checked for it.
#[cfg(test)]
fn edit_objects(args: &[&str], checked: bool) {
    let held = OBJECTS_EDIT.with(|e| {
        e.borrow_mut()
            .take_if(|(command, after, _)| args.first() == Some(command) && *after == checked)
    });
    if let Some((_, _, edit)) = held {
        edit();
    }
}

#[cfg(test)]
mod tests_answer;
#[cfg(test)]
mod tests_in_place;
#[cfg(test)]
mod tests_index;
#[cfg(test)]
mod tests_known;
#[cfg(test)]
mod tests_many;
#[cfg(test)]
mod tests_memory;
#[cfg(test)]
mod tests_places;
#[cfg(test)]
mod tests_reads;
#[cfg(test)]
mod tests_scoped;
#[cfg(test)]
mod tests_tracked;
#[cfg(test)]
mod tests_writes;

#[cfg(test)]
mod tests {
    use super::scratch::scratch_base;
    use super::*;
    use geppio_core::git::config::{RefStorage, RepositoryConfig};
    use geppio_core::git::format::{ObjectEntry, fan_out};

    const SHA1: ObjectFormat = ObjectFormat::Sha1;
    const SHA256: ObjectFormat = ObjectFormat::Sha256;

    #[test]
    fn branches_and_patches() {
        // The branch and the detached object Git prints for `HEAD`.
        assert_eq!(
            listing::branch(b"refs/heads/feature/x\n"),
            Ok("refs/heads/feature/x".to_owned())
        );
        assert!(listing::branch(b"refs/tags/v1\n").is_err());
        let head = |reference: Option<&str>, oid: Option<String>| Head {
            reference: reference.map(str::to_owned),
            oid,
        };
        let detached = "8f283991ce48".to_owned() + &"a".repeat(52);
        assert_eq!(
            listing::object(format!("{detached}\n").as_bytes(), SHA256).as_ref(),
            Ok(&detached)
        );
        assert!(listing::object(detached.as_bytes(), SHA1).is_err());
        assert_eq!(
            head(None, Some(detached.clone())).shown(),
            ("8f283991ce48".into(), true)
        );
        assert_eq!(
            head(Some("refs/heads/feature/x"), Some(detached)).shown(),
            ("feature/x".into(), false)
        );
        assert_eq!(
            head(Some("refs/heads/main"), None).shown(),
            ("main".into(), false)
        );
        let a = "1".repeat(40);
        let b = "2".repeat(40);
        let entry = |oid: &str| IndexEntry {
            name: "a.txt".into(),
            mode: "100644".into(),
            oid: oid.into(),
        };
        let patch = format!(
            "diff --git a/a.txt b/a.txt\nindex {a}..{b} 100644\nGIT binary patch\nliteral 1\nIcmZpc00001\n\nliteral 1\nIcmZpc00001\n\n"
        );
        let checked = patch::checked(&patch, Some(&entry(&a)), Some(&entry(&b)), SHA1).unwrap();
        assert!(checked.contains(&format!("\nindex {a}..{b}\nGIT binary patch\n")));
        assert!(
            patch::checked(
                &format!("{patch}diff --git a/b b/b\n"),
                None,
                Some(&entry(&b)),
                SHA1
            )
            .is_err()
        );
        assert!(
            patch::checked(
                "diff --git a/a b/a\n--- a/a\n+++ b/a\n",
                Some(&entry(&a)),
                Some(&entry(&b)),
                SHA1
            )
            .is_err()
        );
        // The proven empty-file creation needs no binary section.
        let created = "diff --git a/a.txt b/a.txt\nnew file mode 100644\nindex 0000000000000000000000000000000000000000..e69de29bb2d1d6434b8b29ae775ad8c2e48c5391\n";
        assert!(patch::checked(created, None, Some(&entry(SHA1.empty_blob())), SHA1).is_ok());
    }

    /// A disposable repository under the canonical temporary folder, built with the fixed
    /// `git.exe` in the isolated environment (its own private home); removed on drop.
    #[cfg(windows)]
    pub(super) struct Fixture {
        pub(super) base: String,
        pub(super) repo: String,
        pub(super) home: String,
        pub(super) executable: String,
    }

    /// What a fixture's own Git runs may use.
    #[cfg(windows)]
    pub(super) const FIXTURE_BOUNDS: Bounds = Bounds {
        output: OUTPUT,
        time: super::bounds::UNHURRIED,
        memory: geppio_core::git::limits::MEMORY,
    };

    #[cfg(windows)]
    impl Fixture {
        pub(super) fn new(tag: &str) -> Option<Self> {
            let executable = match git_process::resolve_executable() {
                Ok(executable) => executable,
                // A machine without Git has nothing to run; a Git that is there and refused is
                // a failure, not a test that passes empty.
                Err(e) => {
                    let path = git_process::executable_path(|key| std::env::var(key).ok());
                    assert!(!Path::new(&path).exists(), "{path}: {e:?}");
                    return None;
                }
            };
            let temp = scratch_base().unwrap();
            let base = paths::join(
                &temp,
                &format!("geppio-git-test-{tag}-{}", std::process::id()),
            );
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir(&base).unwrap();
            let repo = paths::join(&base, "repo-teste");
            let home = paths::join(&base, "home");
            std::fs::create_dir(&repo).unwrap();
            std::fs::create_dir(&home).unwrap();
            Some(Self {
                base,
                repo,
                home,
                executable,
            })
        }

        /// Git on the real repository (fixture setup only), isolated like the host's runs.
        pub(super) fn git(&self, args: &[&str], input: &[u8]) -> Vec<u8> {
            let mut full: Vec<String> = vec![
                // A fixture may be a folder of any depth.
                "-c".into(),
                "core.longpaths=true".into(),
                "-c".into(),
                "maintenance.auto=false".into(),
                "-c".into(),
                "user.name=GeppIO Teste".into(),
                "-c".into(),
                "user.email=teste@example.invalid".into(),
                "-C".into(),
                self.repo.clone(),
            ];
            full.extend(args.iter().map(|a| (*a).to_owned()));
            git_process::run(
                &self.executable,
                &full,
                Path::new(&self.home),
                &|| false,
                FIXTURE_BOUNDS,
                Io {
                    input,
                    ..Io::default()
                },
            )
            .unwrap_or_else(|e| panic!("fixture git {args:?}: {e:?}"))
        }

        /// A query of plain Git on the real repository (controls only): its output, or none
        /// on the exit code `none` without output.
        pub(super) fn query(&self, args: &[&str], none: i32) -> R<Option<Vec<u8>>> {
            let mut full = vec!["-C".to_owned(), self.repo.clone()];
            full.extend(args.iter().map(|a| (*a).to_owned()));
            git_process::query(
                &self.executable,
                &full,
                Path::new(&self.home),
                &|| false,
                FIXTURE_BOUNDS,
                none,
                None,
            )
        }

        pub(super) fn write(&self, name: &str, text: &str) {
            let path = join(&self.repo, name);
            if let Some(parent) = paths::parent(&path) {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, text).unwrap();
        }

        /// `repo-teste` of the captures: three commits, then one staged, one modified and
        /// one untracked file.
        pub(super) fn repo_teste(&self) {
            self.repo_teste_in(SHA1);
        }

        /// [`Self::repo_teste`] in the object format `format`, its references in files, both
        /// named so that Git's default never decides them.
        pub(super) fn repo_teste_in(&self, format: ObjectFormat) {
            self.repo_teste_with(format, RefStorage::Files);
        }

        /// `git init` of the object format and ref storage named, on branch `main`; checks
        /// what Git made.
        pub(super) fn init(&self, format: ObjectFormat, storage: RefStorage) {
            self.git(
                &[
                    "init",
                    "--quiet",
                    "--initial-branch=main",
                    &format!("--object-format={}", format.value()),
                    &format!("--ref-format={}", storage.value()),
                ],
                b"",
            );
            let made = self.git(
                &["rev-parse", "--show-object-format", "--show-ref-format"],
                b"",
            );
            assert_eq!(
                String::from_utf8(made).unwrap(),
                format!("{}\n{}\n", format.value(), storage.value())
            );
        }

        /// [`Self::repo_teste`] in the object format and ref storage named.
        pub(super) fn repo_teste_with(&self, format: ObjectFormat, storage: RefStorage) {
            self.init(format, storage);
            let commits: [(&str, &[(&str, &str)]); 3] = [
                (
                    "Cria o projeto\n",
                    &[
                        ("LEIA-ME.md", "# Repositório de teste\n"),
                        ("package.json", "{ \"name\": \"repo-teste\" }\n"),
                    ],
                ),
                (
                    "Adiciona o módulo principal\n",
                    &[
                        ("src/main.ts", "export function main() {\n  return 1\n}\n"),
                        ("src/util.ts", "export const x = 1\n"),
                    ],
                ),
                (
                    "Documenta o guia de uso\n\nExplica como abrir o projeto no GeppIO.\n",
                    &[("docs/guia.md", "# Guia\n\nAbra a pasta no GeppIO Code.\n")],
                ),
            ];
            for (message, files) in commits {
                for (name, text) in files {
                    self.write(name, text);
                }
                self.git(&["add", "--all"], b"");
                self.git(&["commit", "--quiet", "--file=-"], message.as_bytes());
            }
            self.write(
                "LEIA-ME.md",
                "# Repositório de teste\n\nAlteração preparada.\n",
            );
            self.git(&["add", "--", "LEIA-ME.md"], b"");
            self.write("src/main.ts", "export function main() {\n  return 2\n}\n");
            self.write("docs/notas.txt", "notas novas\n");
        }

        pub(super) fn root(&self) -> Root {
            Root {
                id: NodeId(1),
                path: self.repo.clone(),
                chain: inspect(&self.repo, Expect::Directory).expect("plain temp folder"),
            }
        }
    }

    #[cfg(windows)]
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }

    #[cfg(windows)]
    pub(super) fn status_of(store: &mut GitStore, root: &Root) -> GitStatus {
        snapshot_of(store, root, Limits::default()).status().clone()
    }

    /// The snapshot of a status with `limits`, as the store shares it.
    #[cfg(windows)]
    pub(super) fn snapshot_of(
        store: &mut GitStore,
        root: &Root,
        limits: Limits,
    ) -> Arc<GitSnapshot> {
        match run_with(
            store,
            Request::Status,
            root,
            &AtomicBool::new(false),
            limits,
        ) {
            Ok(Reply::Status(status)) => status,
            other => panic!("status: {other:?}"),
        }
    }

    /// A status's changes as the real Git's porcelain rows (`XY name`), sorted.
    #[cfg(windows)]
    pub(super) fn rows(status: &GitStatus) -> Vec<String> {
        let mut rows: Vec<String> = status
            .changes
            .iter()
            .map(|c| format!("{}{} {}", c.index, c.working, c.name))
            .collect();
        rows.sort();
        rows
    }

    #[cfg(windows)]
    fn columns(status: &GitStatus) -> Vec<(String, char, char)> {
        status
            .changes
            .iter()
            .map(|c| (c.name.clone(), c.index, c.working))
            .collect()
    }

    /// A status records where its time went: the phases that start Git or write files, the Git
    /// programs it starts (on the first status only the version, the configuration listing, the
    /// formats, one ignore check for the new folder and the two reads of `HEAD`; the status each
    /// time) and the files its private copy took; a folder that is not a repository stops before
    /// it starts or copies anything.
    #[cfg(windows)]
    #[test]
    fn a_status_records_its_phases_and_the_programs_it_ran() {
        let Some(fixture) = Fixture::new("timing") else {
            return;
        };
        fixture.repo_teste();
        fixture.write("nova/um.txt", "um\n");
        let root = fixture.root();
        let mut store = GitStore::new();
        status_of(&mut store, &root);
        let spent = store.take_timing();
        // Three setup runs, the ignore check about `nova`, the status, the branch and the
        // commit of `HEAD`.
        assert_eq!(spent.programs, 3 + 1 + 1 + 2, "{spent:?}");
        // `HEAD`, the index and the branch, and no object.
        assert_eq!((spent.files, spent.bytes > 0), (3, true), "{spent:?}");
        for phase in [
            Phase::Copy,
            Phase::Objects,
            Phase::Setup,
            Phase::Ignore,
            Phase::Status,
            Phase::Cleanup,
        ] {
            assert!(spent.of(phase) > 0, "{phase:?} in {spent:?}");
        }
        assert_eq!(store.take_timing(), Phases::default(), "taken once");
        // What Git said of itself, of the configuration and of the new folder still stands, and
        // so does that the status's commit is one: the next status only asks about the files.
        status_of(&mut store, &root);
        assert_eq!(store.take_timing().programs, 1);
        // A folder that is not a repository stops before any program runs.
        let plain = Root {
            id: NodeId(2),
            path: fixture.home.clone(),
            chain: inspect(&fixture.home, Expect::Directory).expect("plain temp folder"),
        };
        let failed = run(&mut store, Request::Status, &plain, &AtomicBool::new(false));
        assert_eq!(failed.map_err(|f| f.kind), Err(GitError::NotRepository));
        let spent = store.take_timing();
        assert_eq!((spent.programs, spent.files), (0, 0), "{spent:?}");
    }

    /// Status, staging, unstaging, comparison and history through the isolated boundary on
    /// a real repository; the original metadata is never written except by the index write.
    #[cfg(windows)]
    #[test]
    fn a_real_repository_through_the_isolated_boundary() {
        let Some(fixture) = Fixture::new("flow") else {
            return;
        };
        fixture.repo_teste();
        let root = fixture.root();
        let mut store = GitStore::new();
        let status = status_of(&mut store, &root);
        assert_eq!(status.name, "repo-teste");
        assert_eq!((status.branch.as_str(), status.detached), ("main", false));
        assert_eq!(
            columns(&status),
            [
                ("LEIA-ME.md".to_owned(), 'M', ' '),
                ("src/main.ts".to_owned(), ' ', 'M'),
                ("docs/notas.txt".to_owned(), '?', '?'),
            ]
        );
        let by =
            |s: &GitStatus, name: &str| s.changes.iter().find(|c| c.name == name).cloned().unwrap();
        let main = by(&status, "src/main.ts");
        assert!(main.stage && !main.unstage, "{main:?}");
        assert!(by(&status, "LEIA-ME.md").unstage);
        assert!(by(&status, "docs/notas.txt").stage);

        // HEAD → disk for the unstaged file.
        let cancel = AtomicBool::new(false);
        match run(&mut store, Request::Compare(main.id), &root, &cancel) {
            Ok(Reply::Comparison(c)) => {
                assert_eq!(c.original, "export function main() {\n  return 1\n}\n");
                assert_eq!(c.modified, "export function main() {\n  return 2\n}\n");
                assert_eq!(c.basis, WORKING_BASIS);
            }
            other => panic!("compare: {other:?}"),
        }

        // Stage the modification, unstage the staged file, stage the untracked one.
        assert_eq!(
            run(&mut store, Request::Stage(main.id), &root, &cancel),
            Ok(Reply::Mutated)
        );
        let status = status_of(&mut store, &root);
        assert_eq!(by(&status, "src/main.ts").index, 'M');
        let leia = by(&status, "LEIA-ME.md");
        assert_eq!(
            run(&mut store, Request::Unstage(leia.id), &root, &cancel),
            Ok(Reply::Mutated)
        );
        let status = status_of(&mut store, &root);
        assert_eq!(
            (
                by(&status, "LEIA-ME.md").index,
                by(&status, "LEIA-ME.md").working
            ),
            (' ', 'M')
        );
        let notas = by(&status, "docs/notas.txt");
        assert_eq!(
            run(&mut store, Request::Stage(notas.id), &root, &cancel),
            Ok(Reply::Mutated)
        );
        let status = status_of(&mut store, &root);
        assert_eq!(by(&status, "docs/notas.txt").index, 'A');
        // The real Git agrees with the index the write left.
        let real = fixture.git(&["status", "--porcelain=v1", "-z"], b"");
        let real = String::from_utf8(real).unwrap();
        assert!(
            real.contains(" M LEIA-ME.md\0")
                && real.contains("A  docs/notas.txt\0")
                && real.contains("M  src/main.ts\0"),
            "{real:?}"
        );
        // A stale token, and a mutation without a fresh snapshot, refuse.
        assert_eq!(
            run(&mut store, Request::Stage(main.id), &root, &cancel),
            Err(GitFailure::stale())
        );

        // History: three first-parent commits, details and a historical comparison.
        let page = match run(&mut store, Request::History, &root, &cancel) {
            Ok(Reply::Page(page)) => page,
            other => panic!("history: {other:?}"),
        };
        let subjects: Vec<&str> = page.commits.iter().map(|c| c.subject.as_str()).collect();
        assert_eq!(
            subjects,
            [
                "Documenta o guia de uso",
                "Adiciona o módulo principal",
                "Cria o projeto"
            ]
        );
        assert!(page.cursor.is_none() && !page.unborn && !page.detached);
        assert_eq!(page.commits[0].hash.len(), 12);
        assert_eq!(page.commits[0].author, "GeppIO Teste");
        let second = page.commits[1].id;
        let detail = match run(
            &mut store,
            Request::HistoryCommit {
                snapshot: page.snapshot,
                commit: second,
            },
            &root,
            &cancel,
        ) {
            Ok(Reply::Commit(detail)) => detail,
            other => panic!("commit: {other:?}"),
        };
        assert_eq!(detail.parents.len(), 1);
        let names: Vec<(&str, char)> = detail
            .files
            .iter()
            .map(|f| (f.name.as_str(), f.status))
            .collect();
        assert_eq!(names, [("src/main.ts", 'A'), ("src/util.ts", 'A')]);
        match run(
            &mut store,
            Request::HistoryCompare {
                snapshot: page.snapshot,
                commit: second,
                file: detail.files[0].id,
            },
            &root,
            &cancel,
        ) {
            Ok(Reply::Comparison(c)) => {
                assert_eq!(
                    (c.original.as_str(), c.modified.as_str()),
                    ("", "export function main() {\n  return 1\n}\n")
                );
                assert_eq!(c.basis, HISTORY_BASIS);
            }
            other => panic!("history compare: {other:?}"),
        }
        // The last private copy (with Git's read-only objects) is gone.
        let last = LAST_TEMPORARY
            .with(|t| t.borrow().clone())
            .expect("a private copy");
        assert!(!exists(&last).unwrap(), "private copies are removed");
    }

    #[cfg(windows)]
    pub(super) fn history_of(store: &mut GitStore, root: &Root) -> R<Reply> {
        run(store, Request::History, root, &AtomicBool::new(false))
    }

    /// A SHA-256 repository through the same boundary, with the results of the SHA-1 one:
    /// status with its branch, a comparison, a history page, a commit's details and a
    /// historical comparison; from loose objects and references, then from one pack and
    /// packed references, then on a detached `HEAD`. Stage and Unstage are offered as there.
    #[cfg(windows)]
    #[test]
    fn a_sha256_repository_through_the_isolated_boundary() {
        let Some(fixture) = Fixture::new("sha256") else {
            return;
        };
        fixture.repo_teste_in(SHA256);
        let shown = fixture.git(&["rev-parse", "--show-object-format"], b"");
        assert_eq!(shown, b"sha256\n");
        let root = fixture.root();
        let mut store = GitStore::new();
        let cancel = AtomicBool::new(false);
        let by =
            |s: &GitStatus, name: &str| s.changes.iter().find(|c| c.name == name).cloned().unwrap();
        for packed in [false, true] {
            if packed {
                fixture.git(&["-c", "gc.auto=0", "repack", "-a", "-d", "--quiet"], b"");
                fixture.git(&["pack-refs", "--all"], b"");
                assert!(!exists(&join(&fixture.repo, ".git/refs/heads/main")).unwrap());
                // One pack named for SHA-256, and no loose object left.
                let objects = join(&fixture.repo, ".git/objects");
                let packs: Vec<String> = std::fs::read_dir(paths::join(&objects, "pack"))
                    .unwrap()
                    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .filter(|name| {
                        name.ends_with(".pack")
                            && SHA256.object_entry(Some("pack"), name) == ObjectEntry::Object
                    })
                    .collect();
                assert_eq!(packs.len(), 1, "{packs:?}");
                for folder in std::fs::read_dir(&objects).unwrap() {
                    let folder = folder.unwrap();
                    if fan_out(&folder.file_name().to_string_lossy()) {
                        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
                    }
                }
            }
            let status = status_of(&mut store, &root);
            assert_eq!((status.branch.as_str(), status.detached), ("main", false));
            assert_eq!(
                columns(&status),
                [
                    ("LEIA-ME.md".to_owned(), 'M', ' '),
                    ("src/main.ts".to_owned(), ' ', 'M'),
                    ("docs/notas.txt".to_owned(), '?', '?'),
                ]
            );
            let main = by(&status, "src/main.ts");
            assert!(main.stage && !main.unstage, "{main:?}");
            assert!(by(&status, "LEIA-ME.md").unstage);
            assert!(by(&status, "docs/notas.txt").stage);
            assert!(status.changes.iter().all(|c| c.action_reason.is_none()));
            match run(&mut store, Request::Compare(main.id), &root, &cancel) {
                Ok(Reply::Comparison(c)) => assert_eq!(
                    (c.original.as_str(), c.modified.as_str()),
                    (
                        "export function main() {\n  return 1\n}\n",
                        "export function main() {\n  return 2\n}\n"
                    )
                ),
                other => panic!("compare: {other:?}"),
            }
            let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
                panic!("history");
            };
            let subjects: Vec<&str> = page.commits.iter().map(|c| c.subject.as_str()).collect();
            assert_eq!(
                subjects,
                [
                    "Documenta o guia de uso",
                    "Adiciona o módulo principal",
                    "Cria o projeto"
                ]
            );
            assert!(page.cursor.is_none() && !page.unborn && !page.detached);
            assert_eq!(page.commits[0].hash.len(), 12);
            let second = page.commits[1].id;
            let detail = match run(
                &mut store,
                Request::HistoryCommit {
                    snapshot: page.snapshot,
                    commit: second,
                },
                &root,
                &cancel,
            ) {
                Ok(Reply::Commit(detail)) => detail,
                other => panic!("commit: {other:?}"),
            };
            let names: Vec<(&str, char)> = detail
                .files
                .iter()
                .map(|f| (f.name.as_str(), f.status))
                .collect();
            assert_eq!(names, [("src/main.ts", 'A'), ("src/util.ts", 'A')]);
            assert_eq!(detail.parents.len(), 1);
            match run(
                &mut store,
                Request::HistoryCompare {
                    snapshot: page.snapshot,
                    commit: second,
                    file: detail.files[0].id,
                },
                &root,
                &cancel,
            ) {
                Ok(Reply::Comparison(c)) => assert_eq!(
                    (c.original.as_str(), c.modified.as_str()),
                    ("", "export function main() {\n  return 1\n}\n")
                ),
                other => panic!("history compare: {other:?}"),
            }
        }
        // A detached `HEAD` names a SHA-256 commit.
        fixture.git(&["checkout", "--quiet", "--detach"], b"");
        let head = fixture.git(&["rev-parse", "HEAD"], b"");
        let status = status_of(&mut store, &root);
        assert!(status.detached);
        assert_eq!(status.branch.as_bytes(), &head[..12]);
        let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
            panic!("detached history");
        };
        assert!(page.detached && page.commits.len() == 3);
        let last = LAST_TEMPORARY
            .with(|t| t.borrow().clone())
            .expect("a private copy");
        assert!(!exists(&last).unwrap(), "private copies are removed");
    }

    /// In either format, an object or a reference named with the other format's length
    /// refuses the operation as metadata: a loose object or a pack refuses status; a branch
    /// or a detached `HEAD` Git cannot read, and any `packed-refs` row of the other length
    /// (where Git could miss the branch and take it for unborn), refuse status and history; in
    /// `reftable`, a table of the other format does too. A loose tag of the other length is
    /// left to Git, which never reads it here. With each one removed the repository reads
    /// again.
    #[cfg(windows)]
    #[test]
    fn a_name_of_the_other_format_refuses() {
        let refused = GitFailure::with(GitError::Unsupported, GitReason::Metadata);
        for (format, other) in [(SHA1, SHA256), (SHA256, SHA1)] {
            let (Some(fixture), Some(tables), Some(foreign_tables)) = (
                Fixture::new(&format!("other-{}", format.value())),
                Fixture::new(&format!("other-reftable-{}", format.value())),
                Fixture::new(&format!("other-reftable-of-{}", other.value())),
            ) else {
                return;
            };
            fixture.repo_teste_in(format);
            let root = fixture.root();
            let mut store = GitStore::new();
            let status = |store: &mut GitStore| {
                run(store, Request::Status, &root, &AtomicBool::new(false)).map(|_| ())
            };
            let git = join(&fixture.repo, ".git");
            let foreign = "e".repeat(other.hex_len());
            // A loose object, then a pack, named for the other format.
            let folder = paths::join(&git, "objects\\ee");
            std::fs::create_dir_all(&folder).unwrap();
            let loose = paths::join(&folder, &foreign[2..]);
            std::fs::write(&loose, b"x").unwrap();
            assert_eq!(status(&mut store), Err(refused), "{format:?}");
            std::fs::remove_file(&loose).unwrap();
            let pack = join(&git, &format!("objects/pack/pack-{foreign}.idx"));
            std::fs::create_dir_all(paths::parent(&pack).unwrap()).unwrap();
            std::fs::write(&pack, b"x").unwrap();
            assert_eq!(status(&mut store), Err(refused), "{format:?}");
            std::fs::remove_file(&pack).unwrap();
            assert_eq!(status(&mut store), Ok(()));
            // A branch, a symbolic branch's target and a detached `HEAD` naming the other
            // length, which Git cannot read.
            let history = |store: &mut GitStore| history_of(store, &root).map(|_| ());
            let branch = join(&git, "refs/heads/main");
            let named = std::fs::read_to_string(&branch).unwrap();
            let object = named.trim_end().to_owned();
            let outra = join(&git, "refs/heads/outra");
            std::fs::write(&branch, format!("{foreign}\n")).unwrap();
            assert_eq!(status(&mut store), Err(refused), "{format:?}");
            assert_eq!(history(&mut store), Err(refused), "{format:?}");
            std::fs::write(&branch, "ref: refs/heads/outra\n").unwrap();
            std::fs::write(&outra, format!("{foreign}\n")).unwrap();
            assert_eq!(status(&mut store), Err(refused), "{format:?}");
            assert_eq!(history(&mut store), Err(refused), "{format:?}");
            std::fs::remove_file(&outra).unwrap();
            std::fs::write(&branch, &named).unwrap();
            let head = join(&git, "HEAD");
            let symbolic = std::fs::read(&head).unwrap();
            std::fs::write(&head, format!("{foreign}\n")).unwrap();
            assert_eq!(status(&mut store), Err(refused), "{format:?}");
            assert_eq!(history(&mut store), Err(refused), "{format:?}");
            std::fs::write(&head, &symbolic).unwrap();
            // Any `packed-refs` row of the other length, the branch's or a tag's, with the
            // branch packed or loose. With the branch packed, plain Git shows why: a SHA-1 Git
            // misses it and takes it for unborn, a SHA-256 one fails.
            let packed = join(&git, "packed-refs");
            let header = "# pack-refs with: peeled fully-peeled sorted \n";
            let tagged = format!("{header}{object} refs/heads/main\n{foreign} refs/tags/v1\n");
            let by_git = match format {
                ObjectFormat::Sha1 => Ok(None),
                ObjectFormat::Sha256 => Err(GitFailure::new(GitError::Unavailable)),
            };
            for (file, loose) in [
                (format!("{header}{foreign} refs/heads/main\n"), false),
                (tagged.clone(), false),
                (tagged, true),
                (
                    format!("{header}{object} refs/heads/main\n^{foreign}\n"),
                    true,
                ),
            ] {
                if loose {
                    std::fs::write(&branch, &named).unwrap();
                } else if exists(&branch).unwrap() {
                    std::fs::remove_file(&branch).unwrap();
                }
                std::fs::write(&packed, &file).unwrap();
                if !loose {
                    let read = fixture.query(&["rev-parse", "--verify", "-q", "HEAD"], 1);
                    assert_eq!(read, by_git, "plain Git, {format:?} {file:?}");
                }
                assert_eq!(status(&mut store), Err(refused), "{format:?} {file:?}");
                assert_eq!(history(&mut store), Err(refused), "{format:?} {file:?}");
            }
            // The branch packed alone reads.
            std::fs::remove_file(&branch).unwrap();
            std::fs::write(&packed, format!("{header}{object} refs/heads/main\n")).unwrap();
            assert_eq!(status(&mut store), Ok(()), "{format:?}");
            assert_eq!(history(&mut store), Ok(()), "{format:?}");
            std::fs::remove_file(&packed).unwrap();
            std::fs::write(&branch, &named).unwrap();
            let tag = join(&git, "refs/tags/v1");
            std::fs::create_dir_all(paths::parent(&tag).unwrap()).unwrap();
            std::fs::write(&tag, format!("{foreign}\n")).unwrap();
            assert_eq!(status(&mut store), Ok(()), "{format:?}");
            assert_eq!(history(&mut store), Ok(()), "{format:?}");
            std::fs::remove_file(&tag).unwrap();
            assert_eq!(status(&mut store), Ok(()));
            assert_eq!(history(&mut store), Ok(()));
            // In `reftable`, a table of the other format named in the list.
            tables.repo_teste_with(format, RefStorage::Reftable);
            foreign_tables.repo_teste_with(other, RefStorage::Reftable);
            let root = tables.root();
            let list = join(&tables.repo, ".git/reftable/tables.list");
            let own = std::fs::read(&list).unwrap();
            let theirs = join(&foreign_tables.repo, ".git/reftable");
            let named = std::fs::read_to_string(paths::join(&theirs, "tables.list")).unwrap();
            let table = named.lines().last().unwrap();
            std::fs::copy(
                paths::join(&theirs, table),
                join(&tables.repo, &format!(".git/reftable/{table}")),
            )
            .unwrap();
            let mut store = GitStore::new();
            let cancel = AtomicBool::new(false);
            for listed in [
                format!("{table}\n"),
                format!("{}{table}\n", String::from_utf8_lossy(&own)),
            ] {
                std::fs::write(&list, listed).unwrap();
                assert_eq!(
                    run(&mut store, Request::Status, &root, &cancel).map(|_| ()),
                    Err(refused),
                    "{format:?}"
                );
                assert_eq!(history_of(&mut store, &root).map(|_| ()), Err(refused));
            }
            std::fs::write(&list, &own).unwrap();
            assert_eq!(status_of(&mut store, &root).changes.len(), 3);
        }
    }

    /// In either format, a `packed-refs` file that Git's halving lookup could misread refuses
    /// as metadata before Git reads the branch: a comment inside (a long one, before or after
    /// another record), where plain Git misses the packed branch and finds it missing, as the
    /// control shows, or empty lines inside. Status and history refuse, and so does Unstage
    /// under an authority of that metadata, leaving the index the same, byte for byte. Put
    /// back, the repository reads again.
    #[cfg(windows)]
    #[test]
    fn a_packed_refs_file_git_could_misread_refuses() {
        let refused = GitFailure::with(GitError::Unsupported, GitReason::Metadata);
        let cancel = AtomicBool::new(false);
        for format in ObjectFormat::ALL {
            let Some(fixture) = Fixture::new(&format!("packed-layout-{}", format.value())) else {
                return;
            };
            fixture.repo_teste_in(format);
            fixture.git(&["pack-refs", "--all"], b"");
            let root = fixture.root();
            let mut store = GitStore::new();
            let git = join(&fixture.repo, ".git");
            let (packed, index) = (join(&git, "packed-refs"), join(&git, "index"));
            let original = std::fs::read(&packed).unwrap();
            let object = String::from_utf8(fixture.git(&["rev-parse", "HEAD"], b"")).unwrap();
            let object = object.trim_end();
            let header = "# pack-refs with: peeled fully-peeled sorted \n";
            let (a, main) = (
                format!("{object} refs/heads/a\n"),
                format!("{object} refs/heads/main\n"),
            );
            let comment = format!("#{}\n", "z".repeat(1000));
            for (file, misread) in [
                (format!("{header}{a}{comment}{main}"), true),
                (format!("{header}{comment}{main}"), true),
                (format!("{header}{a}{}{main}", "\n".repeat(40)), false),
                (format!("{header}{}{main}", "\n".repeat(20)), false),
            ] {
                let status = status_of(&mut store, &root);
                let leia = status.changes.iter().find(|c| c.name == "LEIA-ME.md");
                let leia = leia.unwrap().id;
                std::fs::write(&packed, &file).unwrap();
                if misread {
                    let read = fixture.query(&["rev-parse", "--verify", "-q", "HEAD"], 1);
                    let found = fixture.query(&["show-ref", "--exists", "refs/heads/main"], 2);
                    assert_eq!((read, found), (Ok(None), Ok(None)), "plain Git, {file:?}");
                }
                let metadata = probe(&root, &cancel).metadata_witness(&git, true).unwrap();
                store.authority.as_mut().unwrap().metadata = metadata;
                let before = std::fs::read(&index).unwrap();
                let unstaged = run(&mut store, Request::Unstage(leia), &root, &cancel);
                assert_eq!(unstaged, Err(refused), "{format:?} {file:?}");
                assert_eq!(std::fs::read(&index).unwrap(), before);
                let status = run(&mut store, Request::Status, &root, &cancel).map(|_| ());
                assert_eq!(status, Err(refused), "{format:?} {file:?}");
                assert_eq!(history_of(&mut store, &root).map(|_| ()), Err(refused));
                std::fs::write(&packed, &original).unwrap();
            }
            assert_eq!(status_of(&mut store, &root).changes.len(), 3);
            assert!(history_of(&mut store, &root).is_ok());
        }
    }

    /// A `HEAD` whose branch names a tree or a file, or which is detached at one, refuses
    /// status and history as metadata, in either format: Git peels it to no commit and finds
    /// the branch there. A branch naming an annotated tag reads as the tag's commit, as Git
    /// reads it.
    #[cfg(windows)]
    #[test]
    fn a_head_that_names_no_commit_refuses() {
        let refused = GitFailure::with(GitError::Unsupported, GitReason::Metadata);
        for format in ObjectFormat::ALL {
            let Some(fixture) = Fixture::new(&format!("no-commit-{}", format.value())) else {
                return;
            };
            fixture.repo_teste_in(format);
            fixture.git(&["tag", "-a", "-m", "Marca", "v1"], b"");
            let root = fixture.root();
            let mut store = GitStore::new();
            let name = |revision: &str| {
                String::from_utf8(fixture.git(&["rev-parse", revision], b"")).unwrap()
            };
            let (commit, tree, blob, tag) = (
                name("HEAD"),
                name("HEAD^{tree}"),
                name("HEAD:LEIA-ME.md"),
                name("v1"),
            );
            let expected = columns(&status_of(&mut store, &root));
            let git = join(&fixture.repo, ".git");
            let (branch, head) = (join(&git, "refs/heads/main"), join(&git, "HEAD"));
            let symbolic = std::fs::read(&head).unwrap();
            for (path, object) in [(&branch, &tree), (&branch, &blob), (&head, &tree)] {
                std::fs::write(path, object).unwrap();
                let status = run(&mut store, Request::Status, &root, &AtomicBool::new(false));
                assert_eq!(status.map(|_| ()), Err(refused), "{format:?} {object}");
                assert_eq!(history_of(&mut store, &root).map(|_| ()), Err(refused));
                std::fs::write(&head, &symbolic).unwrap();
                std::fs::write(&branch, &commit).unwrap();
            }
            std::fs::write(&branch, &tag).unwrap();
            let status = status_of(&mut store, &root);
            assert_eq!(
                (status.branch.as_str(), columns(&status)),
                ("main", expected)
            );
            let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
                panic!("history from the tag's commit");
            };
            assert_eq!(page.commits[0].hash, commit[..12]);
        }
    }

    /// A current branch that points to another branch reads again, in both ref storages and
    /// both object formats: Git resolves it, and the branch shown is the one it names; with
    /// that branch missing it is an unborn branch, as Git reads it. In files, a branch whose
    /// file holds its commit in uppercase or followed by more text is that commit for Git.
    #[cfg(windows)]
    #[test]
    fn a_branch_that_points_to_another_branch_reads_again() {
        for storage in [RefStorage::Files, RefStorage::Reftable] {
            for format in ObjectFormat::ALL {
                let tag = format!("symbolic-{}-{}", storage.value(), format.value());
                let Some(fixture) = Fixture::new(&tag) else {
                    return;
                };
                fixture.repo_teste_with(format, storage);
                let root = fixture.root();
                let mut store = GitStore::new();
                let commit = String::from_utf8(fixture.git(&["rev-parse", "HEAD"], b"")).unwrap();
                let expected = columns(&status_of(&mut store, &root));
                fixture.git(&["branch", "outra"], b"");
                fixture.git(
                    &["symbolic-ref", "refs/heads/main", "refs/heads/outra"],
                    b"",
                );
                let status = status_of(&mut store, &root);
                assert_eq!((status.branch.as_str(), status.detached), ("outra", false));
                assert_eq!(columns(&status), expected, "{tag}");
                let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
                    panic!("history");
                };
                assert!(page.commits.len() == 3 && !page.unborn && !page.detached);
                fixture.git(&["update-ref", "-d", "refs/heads/outra"], b"");
                // Git's own view of an unborn branch: every entry of the index is added.
                let status = status_of(&mut store, &root);
                assert_eq!(status.branch, "outra");
                assert_eq!(rows(&status), real_status(&fixture), "{tag}");
                assert!(rows(&status).contains(&"A  package.json".to_owned()));
                let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
                    panic!("unborn history");
                };
                assert!(page.unborn && page.commits.is_empty() && !page.detached);
                if storage == RefStorage::Files {
                    let branch = join(&fixture.repo, ".git/refs/heads/main");
                    for odd in [commit.to_uppercase(), format!("{} x\n", commit.trim_end())] {
                        std::fs::write(&branch, &odd).unwrap();
                        let status = status_of(&mut store, &root);
                        assert_eq!(status.branch, "main", "{odd:?}");
                        assert_eq!(columns(&status), expected, "{odd:?}");
                        assert!(history_of(&mut store, &root).is_ok(), "{odd:?}");
                    }
                }
            }
        }
    }

    /// A run of `root` that runs no Git, for the witnesses a test gives a forged snapshot.
    #[cfg(windows)]
    pub(super) fn probe<'a>(root: &'a Root, cancel: &'a AtomicBool) -> Run<'a> {
        let limits = Limits::default();
        Run {
            root,
            cancel,
            deadline: Instant::now() + limits.timeout,
            temporary: None,
            write_started: false,
            phase: GitReason::Layout,
            executable: String::new(),
            base: Vec::new(),
            objects: None,
            nodes: 0,
            limit: limits.nodes,
            memory: limits.memory,
            output: limits.output,
            timing: Timing::start(),
        }
    }

    /// The real Git's porcelain status of the fixture, its rows sorted.
    #[cfg(windows)]
    pub(super) fn real_status(fixture: &Fixture) -> Vec<String> {
        let out = fixture.git(
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
            b"",
        );
        let mut rows: Vec<String> = String::from_utf8(out)
            .unwrap()
            .split('\0')
            .filter(|r| !r.is_empty())
            .map(str::to_owned)
            .collect();
        rows.sort();
        rows
    }

    /// Stage and Unstage in a SHA-256 repository, as in a SHA-1 one: before it has an index (a
    /// new file staged and unstaged on its unborn branch), then a modified, a new and a deleted
    /// file, and an empty file created and deleted. After each write the index is an ordinary
    /// SHA-256 one, and the real Git's status is compared at four points. An index then written
    /// without its checksum reads, Git agreeing, and offers neither action.
    #[cfg(windows)]
    #[test]
    fn stage_and_unstage_in_a_sha256_repository() {
        let Some(fixture) = Fixture::new("sha256-write") else {
            return;
        };
        let root = fixture.root();
        let mut store = GitStore::new();
        let cancel = AtomicBool::new(false);
        let index = join(&fixture.repo, ".git/index");
        let act = |store: &mut GitStore, name: &str, stage: bool| {
            let status = status_of(store, &root);
            let Some(change) = status.changes.iter().find(|c| c.name == name) else {
                panic!("no change of {name} in {status:?}");
            };
            let request = if stage {
                assert!(change.stage, "{change:?}");
                Request::Stage(change.id)
            } else {
                assert!(change.unstage, "{change:?}");
                Request::Unstage(change.id)
            };
            assert_eq!(
                run(store, request, &root, &cancel),
                Ok(Reply::Mutated),
                "{name}"
            );
            let written = std::fs::read(&index).unwrap();
            assert!(index::ordinary(Some(&written), SHA256).is_ok(), "{name}");
        };
        fixture.init(SHA256, RefStorage::Files);
        fixture.write("novo.txt", "novo\n");
        assert!(!exists(&index).unwrap());
        act(&mut store, "novo.txt", true);
        assert_eq!(real_status(&fixture), ["A  novo.txt"]);
        act(&mut store, "novo.txt", false);
        assert_eq!(real_status(&fixture), ["?? novo.txt"]);
        std::fs::remove_file(join(&fixture.repo, "novo.txt")).unwrap();
        fixture.repo_teste_in(SHA256);
        act(&mut store, "src/main.ts", true);
        act(&mut store, "LEIA-ME.md", false);
        act(&mut store, "docs/notas.txt", true);
        std::fs::remove_file(join(&fixture.repo, "src/util.ts")).unwrap();
        act(&mut store, "src/util.ts", true);
        fixture.write("vazio.txt", "");
        act(&mut store, "vazio.txt", true);
        assert_eq!(
            real_status(&fixture),
            [
                " M LEIA-ME.md",
                "A  docs/notas.txt",
                "A  vazio.txt",
                "D  src/util.ts",
                "M  src/main.ts"
            ]
        );
        let staged = fixture.git(&["ls-files", "--stage", "--", "vazio.txt"], b"");
        assert!(
            String::from_utf8(staged)
                .unwrap()
                .contains(SHA256.empty_blob())
        );
        act(&mut store, "src/util.ts", false);
        std::fs::remove_file(join(&fixture.repo, "vazio.txt")).unwrap();
        act(&mut store, "vazio.txt", true);
        act(&mut store, "docs/notas.txt", false);
        assert_eq!(
            real_status(&fixture),
            [
                " D src/util.ts",
                " M LEIA-ME.md",
                "?? docs/notas.txt",
                "M  src/main.ts"
            ]
        );
        assert!(!exists(&join(&fixture.repo, ".git/index.lock")).unwrap());
        let before = real_status(&fixture);
        let time = std::fs::metadata(&index).unwrap().modified().unwrap();
        let mut unchecked = std::fs::read(&index).unwrap();
        let end = unchecked.len() - SHA256.bytes();
        unchecked[end..].fill(0);
        std::fs::write(&index, &unchecked).unwrap();
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&index)
            .unwrap();
        file.set_modified(time).unwrap();
        let status = status_of(&mut store, &root);
        assert_eq!(status.changes.len(), before.len());
        for change in &status.changes {
            assert!(!change.stage && !change.unstage, "{change:?}");
            assert_eq!(change.action_reason, Some(NOT_ORDINARY));
        }
        assert_eq!(real_status(&fixture), before);
    }

    /// An index of the other format, with its checksum or written without one, refuses as a
    /// special index: a write that a snapshot of the same metadata allowed, status and
    /// history stop right after the version and configuration runs, before the object folder
    /// is checked, instead of letting Git misread it, and the index is the same, byte for byte.
    /// (Without its checksum, a SHA-256 index read in a SHA-1 repository reaches the check of
    /// its entries; a SHA-1 one in a SHA-256 repository ends in content, not in a zero
    /// trailer of that length, and fails the checksum.) Replaced after the write's last
    /// witness check, where no witness can see it, the real index is read once more before
    /// the write: one of the other format refuses as special, one of the format with other
    /// entries as stale, and nothing is written. The repository's own index reads again.
    #[cfg(windows)]
    #[test]
    fn an_index_of_the_other_format_refuses_the_write() {
        let special = GitFailure::with(GitError::Unsupported, GitReason::Index);
        for (format, other) in [(SHA256, SHA1), (SHA1, SHA256)] {
            let (Some(fixture), Some(foreign)) = (
                Fixture::new(&format!("index-{}", format.value())),
                Fixture::new(&format!("index-of-{}", other.value())),
            ) else {
                return;
            };
            fixture.repo_teste_in(format);
            foreign.repo_teste_in(other);
            let root = fixture.root();
            let mut store = GitStore::new();
            let cancel = AtomicBool::new(false);
            let git = join(&fixture.repo, ".git");
            let index = join(&git, "index");
            let own = std::fs::read(&index).unwrap();
            // Each index written keeps the time Git gave the first, so Git still checks the
            // content of the files changed in the same second (a newer index would hide them).
            let time = std::fs::metadata(&index).unwrap().modified().unwrap();
            let put = |bytes: &[u8]| {
                std::fs::write(&index, bytes).unwrap();
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .open(&index)
                    .unwrap();
                file.set_modified(time).unwrap();
            };
            let checked = std::fs::read(join(&foreign.repo, ".git/index")).unwrap();
            let mut unchecked = checked.clone();
            let end = unchecked.len() - other.bytes();
            unchecked[end..].fill(0);
            for (foreign_index, name, stage) in [
                (checked.clone(), "src/main.ts", true),
                (unchecked, "LEIA-ME.md", false),
            ] {
                put(&own);
                let status = status_of(&mut store, &root);
                let Some(change) = status.changes.iter().find(|c| c.name == name) else {
                    panic!("no change of {name} in {status:?}");
                };
                assert!(
                    change.stage == stage && change.unstage != stage,
                    "{change:?}"
                );
                let request = if stage {
                    Request::Stage(change.id)
                } else {
                    Request::Unstage(change.id)
                };
                // The snapshot's witness follows the foreign index, so only its format refuses.
                put(&foreign_index);
                let metadata = probe(&root, &cancel).metadata_witness(&git, true).unwrap();
                store.authority.as_mut().unwrap().metadata = metadata;
                assert_eq!(
                    run(&mut store, request, &root, &cancel),
                    Err(special),
                    "{format:?} {name}"
                );
                let spent = store.take_timing();
                assert_eq!(
                    (spent.of(Phase::Objects), spent.programs),
                    (0, 2),
                    "{spent:?}"
                );
                assert_eq!(std::fs::read(&index).unwrap(), foreign_index);
                assert!(!exists(&join(&git, "index.lock")).unwrap());
                assert_eq!(
                    run(&mut store, Request::Status, &root, &cancel).map(|_| ()),
                    Err(special)
                );
                // The write asked for the version and the configuration again, and both stand.
                let spent = store.take_timing();
                assert_eq!(
                    (spent.of(Phase::Objects), spent.programs),
                    (0, 0),
                    "{spent:?}"
                );
                assert_eq!(history_of(&mut store, &root).map(|_| ()), Err(special));
                let spent = store.take_timing();
                assert_eq!(
                    (spent.of(Phase::Objects), spent.programs),
                    (0, 0),
                    "{spent:?}"
                );
            }
            put(&own);
            fixture.git(&["add", "--", "docs/notas.txt"], b"");
            let other_entries = std::fs::read(&index).unwrap();
            for (replacement, refusal) in [(checked, special), (other_entries, GitFailure::stale())]
            {
                put(&own);
                let status = status_of(&mut store, &root);
                let main = status
                    .changes
                    .iter()
                    .find(|c| c.name == "src/main.ts")
                    .unwrap();
                LATE_WRITES.with(|c| c.borrow_mut().push(("index", replacement.clone())));
                let result = run(&mut store, Request::Stage(main.id), &root, &cancel);
                let reached = LATE_WRITES.with(|c| c.borrow().is_empty());
                assert!(reached, "the write's last check was reached: {result:?}");
                assert_eq!(result, Err(refusal), "{format:?}");
                assert_eq!(std::fs::read(&index).unwrap(), replacement);
                assert!(!exists(&join(&git, "index.lock")).unwrap());
            }
            put(&own);
            assert_eq!(status_of(&mut store, &root).changes.len(), 3);
        }
    }

    /// A private configuration of the other format (as if it were rendered wrong) never
    /// reaches the write: the private copy's Git names another format right after the
    /// configuration run, so Stage and Unstage stop after the version, configuration and format
    /// runs, before the object folder is checked, with the configuration's message, and the
    /// index is the same, byte for byte. With the configuration rendered from the repository's
    /// the same write passes.
    #[cfg(windows)]
    #[test]
    fn a_private_configuration_of_the_other_format_writes_nothing() {
        let special = GitFailure::with(GitError::Unsupported, GitReason::Configuration);
        for (format, other) in [(SHA256, SHA1), (SHA1, SHA256)] {
            let Some(fixture) = Fixture::new(&format!("private-{}", format.value())) else {
                return;
            };
            fixture.repo_teste_in(format);
            let root = fixture.root();
            let mut store = GitStore::new();
            let cancel = AtomicBool::new(false);
            let index = join(&fixture.repo, ".git/index");
            let named = format!(
                "core.repositoryformatversion\n1\0extensions.objectformat\n{}\0",
                other.value()
            );
            let wrong = RepositoryConfig::parse(&named).unwrap().render();
            for (name, stage) in [("src/main.ts", true), ("LEIA-ME.md", false)] {
                let status = status_of(&mut store, &root);
                let id = status.changes.iter().find(|c| c.name == name).unwrap().id;
                let request = if stage {
                    Request::Stage(id)
                } else {
                    Request::Unstage(id)
                };
                let before = std::fs::read(&index).unwrap();
                PRIVATE_CONFIG.with(|c| *c.borrow_mut() = Some(wrong.clone()));
                let result = run(&mut store, request, &root, &cancel);
                PRIVATE_CONFIG.with(|c| *c.borrow_mut() = None);
                assert_eq!(result, Err(special), "{format:?} {name}");
                let spent = store.take_timing();
                assert_eq!(
                    (spent.of(Phase::Objects), spent.programs),
                    (0, 3),
                    "{spent:?}"
                );
                assert_eq!(std::fs::read(&index).unwrap(), before);
                assert!(!exists(&join(&fixture.repo, ".git/index.lock")).unwrap());
            }
            let status = status_of(&mut store, &root);
            let main = status
                .changes
                .iter()
                .find(|c| c.name == "src/main.ts")
                .unwrap();
            assert_eq!(
                run(&mut store, Request::Stage(main.id), &root, &cancel),
                Ok(Reply::Mutated)
            );
        }
    }

    /// An `index` that is not a plain file refuses as a special index, and a `HEAD` or
    /// `packed-refs` that is a folder as metadata, before any Git program runs; with each put
    /// back the repository reads again.
    #[cfg(windows)]
    #[test]
    fn an_index_head_or_packed_refs_of_another_kind_refuses() {
        let Some(fixture) = Fixture::new("kinds") else {
            return;
        };
        fixture.repo_teste();
        fixture.git(&["pack-refs", "--all"], b"");
        let root = fixture.root();
        let mut store = GitStore::new();
        let cancel = AtomicBool::new(false);
        for (name, reason) in [
            ("index", GitReason::Index),
            ("HEAD", GitReason::Metadata),
            ("packed-refs", GitReason::Metadata),
        ] {
            let path = join(&fixture.repo, &format!(".git/{name}"));
            let bytes = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(&path).unwrap();
            assert_eq!(
                run(&mut store, Request::Status, &root, &cancel).map(|_| ()),
                Err(GitFailure::with(GitError::Unsupported, reason)),
                "{name}"
            );
            assert_eq!(store.take_timing().programs, 0, "{name}");
            std::fs::remove_dir(&path).unwrap();
            std::fs::write(&path, bytes).unwrap();
            let result = run(&mut store, Request::Status, &root, &cancel);
            assert!(result.is_ok(), "{name}: {result:?}");
        }
    }

    /// The repository's configuration changed after the write's last witness check, where no
    /// witness can see it, is not the one the format was read from: the write is stale and
    /// nothing is written. Put back, the same write passes.
    #[cfg(windows)]
    #[test]
    fn a_configuration_changed_before_the_write_writes_nothing() {
        let Some(fixture) = Fixture::new("late-config") else {
            return;
        };
        fixture.repo_teste_in(SHA256);
        let root = fixture.root();
        let mut store = GitStore::new();
        let cancel = AtomicBool::new(false);
        let index = join(&fixture.repo, ".git/index");
        let config = join(&fixture.repo, ".git/config");
        let original = std::fs::read(&config).unwrap();
        let mut changed = original.clone();
        changed.extend(b"# changed\n");
        let status = status_of(&mut store, &root);
        let main = status.changes.iter().find(|c| c.name == "src/main.ts");
        let before = std::fs::read(&index).unwrap();
        LATE_WRITES.with(|c| c.borrow_mut().push(("config", changed.clone())));
        let result = run(&mut store, Request::Stage(main.unwrap().id), &root, &cancel);
        let reached = LATE_WRITES.with(|c| c.borrow().is_empty());
        assert!(reached, "{result:?}");
        assert_eq!(result, Err(GitFailure::stale()));
        assert_eq!(std::fs::read(&config).unwrap(), changed);
        assert_eq!(std::fs::read(&index).unwrap(), before);
        assert!(!exists(&join(&fixture.repo, ".git/index.lock")).unwrap());
        std::fs::write(&config, &original).unwrap();
        let status = status_of(&mut store, &root);
        let main = status.changes.iter().find(|c| c.name == "src/main.ts");
        assert_eq!(
            run(&mut store, Request::Stage(main.unwrap().id), &root, &cancel),
            Ok(Reply::Mutated)
        );
    }

    /// A hostile repository configuration (an fsmonitor hook, hooks, an alias and a hooks
    /// path) never runs: the control run of plain Git with the same configuration does.
    #[cfg(windows)]
    #[test]
    fn hostile_repository_configuration_never_runs() {
        let Some(fixture) = Fixture::new("hostile") else {
            return;
        };
        fixture.repo_teste();
        let marker = paths::join(&fixture.base, "ran.txt");
        let script = paths::join(&fixture.base, "hook.sh");
        let unix = |p: &str| p.replace('\\', "/");
        std::fs::write(
            &script,
            format!("#!/bin/sh\necho ran >> '{}'\nexit 1\n", unix(&marker)),
        )
        .unwrap();
        let hooks = join(&fixture.repo, ".git/hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        for hook in [
            "post-index-change",
            "pre-commit",
            "post-checkout",
            "reference-transaction",
        ] {
            std::fs::write(
                paths::join(&hooks, hook),
                format!("#!/bin/sh\necho {hook} >> '{}'\n", unix(&marker)),
            )
            .unwrap();
        }
        let config = join(&fixture.repo, ".git/config");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str(&format!(
            "[core]\n\tfsmonitor = {}\n\thooksPath = {}\n[alias]\n\tstatus = !sh '{}'\n",
            unix(&script),
            unix(&hooks),
            unix(&script)
        ));
        std::fs::write(&config, text).unwrap();
        let root = fixture.root();
        let mut store = GitStore::new();
        let cancel = AtomicBool::new(false);
        let status = status_of(&mut store, &root);
        let main = status
            .changes
            .iter()
            .find(|c| c.name == "src/main.ts")
            .unwrap()
            .id;
        assert_eq!(
            run(&mut store, Request::Stage(main), &root, &cancel),
            Ok(Reply::Mutated)
        );
        let status = status_of(&mut store, &root);
        let leia = status
            .changes
            .iter()
            .find(|c| c.name == "LEIA-ME.md")
            .unwrap()
            .id;
        assert_eq!(
            run(&mut store, Request::Unstage(leia), &root, &cancel),
            Ok(Reply::Mutated)
        );
        status_of(&mut store, &root);
        let result = run(&mut store, Request::History, &root, &cancel);
        assert!(matches!(result, Ok(Reply::Page(_))), "{result:?}");
        assert!(
            std::fs::metadata(&marker).is_err(),
            "no hostile program ran through the isolated boundary"
        );
        // Control: plain Git on the same repository runs the fsmonitor hook.
        fixture.git(&["status", "--porcelain=v1"], b"");
        assert!(
            std::fs::metadata(&marker).is_ok(),
            "the hostile configuration is effective outside the boundary"
        );
    }

    /// A filter, or an extension other than the object format's, in the repository
    /// configuration refuses the whole snapshot with the configuration message; SHA-1 named
    /// with version 1 reads; a folder without `.git` is not a repository.
    #[cfg(windows)]
    #[test]
    fn filters_and_missing_metadata_refuse() {
        let Some(fixture) = Fixture::new("refuse") else {
            return;
        };
        let root = fixture.root();
        let mut store = GitStore::new();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            run(&mut store, Request::Status, &root, &cancel),
            Err(GitError::NotRepository.into())
        );
        fixture.repo_teste();
        let config = join(&fixture.repo, ".git/config");
        let original = std::fs::read_to_string(&config).unwrap();
        assert!(original.contains("repositoryformatversion = 0"));
        let named = format!(
            "{}[extensions]\n\tobjectformat = sha1\n",
            original.replace("repositoryformatversion = 0", "repositoryformatversion = 1")
        );
        std::fs::write(&config, &named).unwrap();
        assert_eq!(status_of(&mut store, &root).changes.len(), 3);
        std::fs::write(&config, format!("{named}\tpartialclone = origin\n")).unwrap();
        assert_eq!(
            run(&mut store, Request::Status, &root, &cancel),
            Err(GitFailure::with(
                GitError::Unsupported,
                GitReason::Configuration
            ))
        );
        // The configuration is read again, since its bytes are others, and refused before the
        // object folder is checked.
        let spent = store.take_timing();
        assert_eq!(
            (spent.of(Phase::Objects), spent.programs),
            (0, 1),
            "{spent:?}"
        );
        std::fs::write(&config, &original).unwrap();
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str("[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n");
        std::fs::write(&config, text).unwrap();
        let refused = run(&mut store, Request::Status, &root, &cancel).unwrap_err();
        assert_eq!(
            refused,
            GitFailure::with(GitError::Unsupported, GitReason::Configuration)
        );
        assert!(
            geppio_i18n::text(geppio_i18n::Locale::PtBr, refused.message())
                .starts_with("Configuração Git não suportada")
        );
        // A cancelled operation is stale and leaves nothing behind.
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            run(&mut store, Request::Status, &root, &cancelled),
            Err(GitFailure::stale())
        );
    }

    /// Link targets: a device form must name a drive path (a volume GUID, `GLOBALROOT` or
    /// UNC target is never read as a relative name); relative targets resolve lexically.
    #[test]
    fn link_targets_resolve_only_to_drive_paths() {
        let link = r"C:\r\a\link";
        assert_eq!(resolve_target(link, r"\\?\Volume{0123-4567}\x"), None);
        assert_eq!(resolve_target(link, r"\??\Volume{0123-4567}\x"), None);
        assert_eq!(resolve_target(link, r"\\?\GLOBALROOT\Device\x"), None);
        assert_eq!(resolve_target(link, r"\\?\UNC\server\share\x"), None);
        assert_eq!(resolve_target(link, r"\\server\share\x"), None);
        assert_eq!(resolve_target(link, r"\x"), None);
        assert_eq!(resolve_target(link, r"D:x"), None);
        assert_eq!(
            resolve_target(link, r"\??\C:\r\a\file.txt").as_deref(),
            Some(r"C:\r\a\file.txt")
        );
        assert_eq!(
            resolve_target(link, r"..\b.txt").as_deref(),
            Some(r"C:\r\b.txt")
        );
        assert_eq!(
            resolve_target(link, r"sub/./c.txt").as_deref(),
            Some(r"C:\r\a\sub\c.txt")
        );
    }

    /// Layout, metadata redirects, a held index lock and a visible junction refuse with
    /// their own categories; nothing is written to the repository.
    #[cfg(windows)]
    #[test]
    fn layouts_redirects_locks_and_junctions_refuse() {
        let Some(fixture) = Fixture::new("layout") else {
            return;
        };
        fixture.repo_teste();
        let root = fixture.root();
        let cancel = AtomicBool::new(false);
        let git = join(&fixture.repo, ".git");
        let refused = |reason| GitFailure::with(GitError::Unsupported, reason);
        let mut store = GitStore::new();
        // A held index lock refuses the write as busy; the lock is never removed.
        let status = status_of(&mut store, &root);
        let main = status
            .changes
            .iter()
            .find(|c| c.name == "src/main.ts")
            .unwrap()
            .id;
        let lock = paths::join(&git, "index.lock");
        std::fs::write(&lock, b"").unwrap();
        assert_eq!(
            run(&mut store, Request::Stage(main), &root, &cancel),
            Err(GitError::Busy.into())
        );
        assert!(exists(&lock).unwrap());
        std::fs::remove_file(&lock).unwrap();
        // A shallow clone and an alternates redirect.
        let shallow = paths::join(&git, "shallow");
        std::fs::write(&shallow, b"").unwrap();
        assert_eq!(
            run(&mut store, Request::Status, &root, &cancel),
            Err(refused(GitReason::Layout))
        );
        std::fs::remove_file(&shallow).unwrap();
        let info = join(&git, "objects/info");
        std::fs::create_dir_all(&info).unwrap();
        let alternates = paths::join(&info, "alternates");
        std::fs::write(&alternates, b"C:/elsewhere\n").unwrap();
        assert_eq!(
            run(&mut store, Request::Status, &root, &cancel),
            Err(refused(GitReason::Metadata))
        );
        std::fs::remove_file(&alternates).unwrap();
        // A visible junction in the working tree is never followed.
        let outside = paths::join(&fixture.base, "outside");
        std::fs::create_dir(&outside).unwrap();
        let junction = paths::join(&fixture.repo, "atalho");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J", &junction, &outside])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if made {
            let result = run(&mut store, Request::Status, &root, &cancel);
            let _ = std::process::Command::new("cmd")
                .args(["/c", "rmdir", &junction])
                .status();
            assert_eq!(result, Err(refused(GitReason::WorktreeRedirect)));
        }
        // With everything restored the repository reads again.
        assert_eq!(status_of(&mut store, &root).changes.len(), 3);
    }

    /// A folder with more entries than the budget stops the walk at the budget (the
    /// listing is read entry by entry, never in full first).
    #[cfg(windows)]
    #[test]
    fn a_folder_over_the_entry_budget_stops_at_the_budget() {
        let Some(fixture) = Fixture::new("budget") else {
            return;
        };
        fixture.repo_teste();
        let crowded = paths::join(&fixture.repo, "muitos");
        std::fs::create_dir(&crowded).unwrap();
        for i in 0..400 {
            std::fs::write(paths::join(&crowded, &format!("f{i}.txt")), b"x").unwrap();
        }
        let root = fixture.root();
        let mut store = GitStore::new();
        let limits = Limits {
            nodes: 300,
            ..Limits::default()
        };
        assert_eq!(
            run_with(
                &mut store,
                Request::Status,
                &root,
                &AtomicBool::new(false),
                limits
            ),
            Err(GitFailure::with(GitError::Limit, GitReason::WorktreeBudget))
        );
        // Within the default budget the same tree reads.
        assert_eq!(status_of(&mut store, &root).changes.len(), 403);
    }

    /// Config includes, a textconv driver, `filter=`/`diff=` attributes, `core.sshCommand`
    /// and `credential.helper` stay inert through every operation; plain Git on the same
    /// repository does run the included fsmonitor and the textconv driver.
    #[cfg(windows)]
    #[test]
    fn includes_drivers_attributes_and_helpers_never_run() {
        let Some(fixture) = Fixture::new("drivers") else {
            return;
        };
        fixture.repo_teste();
        let unix = |p: &str| p.replace('\\', "/");
        let marker = paths::join(&fixture.base, "ran.txt");
        let script = paths::join(&fixture.base, "hook.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\necho ran >> '{}'\n", unix(&marker)),
        )
        .unwrap();
        let included = paths::join(&fixture.base, "evil.conf");
        std::fs::write(
            &included,
            format!(
                "[core]\n\tfsmonitor = {0}\n[filter \"lfs\"]\n\tclean = {0}\n\tsmudge = {0}\n",
                unix(&script)
            ),
        )
        .unwrap();
        fixture.write(".gitattributes", "* filter=lfs diff=astextplain\n");
        let config = join(&fixture.repo, ".git/config");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str(&format!(
            "[include]\n\tpath = {inc}\n[includeIf \"gitdir/i:{repo}/\"]\n\tpath = {inc}\n[diff \"astextplain\"]\n\ttextconv = {s}\n[core]\n\tsshCommand = {s}\n[credential]\n\thelper = !{s}\n",
            inc = unix(&included),
            repo = unix(&fixture.repo),
            s = unix(&script),
        ));
        std::fs::write(&config, text).unwrap();
        let root = fixture.root();
        let mut store = GitStore::new();
        let cancel = AtomicBool::new(false);
        let status = status_of(&mut store, &root);
        let main = status
            .changes
            .iter()
            .find(|c| c.name == "src/main.ts")
            .unwrap()
            .id;
        let result = run(&mut store, Request::Compare(main), &root, &cancel);
        assert!(matches!(result, Ok(Reply::Comparison(_))), "{result:?}");
        assert_eq!(
            run(&mut store, Request::Stage(main), &root, &cancel),
            Ok(Reply::Mutated)
        );
        let status = status_of(&mut store, &root);
        let main = status
            .changes
            .iter()
            .find(|c| c.name == "src/main.ts")
            .unwrap()
            .id;
        assert_eq!(
            run(&mut store, Request::Unstage(main), &root, &cancel),
            Ok(Reply::Mutated)
        );
        let Ok(Reply::Page(page)) = run(&mut store, Request::History, &root, &cancel) else {
            panic!("history");
        };
        let commit = page.commits[1].id;
        let Ok(Reply::Commit(detail)) = run(
            &mut store,
            Request::HistoryCommit {
                snapshot: page.snapshot,
                commit,
            },
            &root,
            &cancel,
        ) else {
            panic!("commit");
        };
        let result = run(
            &mut store,
            Request::HistoryCompare {
                snapshot: page.snapshot,
                commit,
                file: detail.files[0].id,
            },
            &root,
            &cancel,
        );
        assert!(matches!(result, Ok(Reply::Comparison(_))), "{result:?}");
        assert!(
            std::fs::metadata(&marker).is_err(),
            "no include, driver, filter or helper ran through the boundary"
        );
        // Controls: the include's fsmonitor and the textconv driver are live for plain Git.
        fixture.git(&["status", "--porcelain=v1"], b"");
        assert!(
            std::fs::metadata(&marker).is_ok(),
            "the include is effective"
        );
        std::fs::remove_file(&marker).unwrap();
        fixture.git(
            &[
                "-c",
                "core.fsmonitor=false",
                "diff",
                "HEAD",
                "--",
                "src/main.ts",
            ],
            b"",
        );
        assert!(
            std::fs::metadata(&marker).is_ok(),
            "the textconv driver is effective"
        );
    }

    /// Stages (`true`) or unstages `name` from a fresh status, which must offer it; the index
    /// written is an ordinary one of `format`.
    #[cfg(windows)]
    pub(super) fn act(
        store: &mut GitStore,
        fixture: &Fixture,
        name: &str,
        stage: bool,
        format: ObjectFormat,
    ) {
        let root = fixture.root();
        let status = status_of(store, &root);
        let Some(change) = status.changes.iter().find(|c| c.name == name) else {
            panic!("no change of {name} in {status:?}");
        };
        assert!(
            if stage { change.stage } else { change.unstage },
            "{change:?}"
        );
        let request = if stage {
            Request::Stage(change.id)
        } else {
            Request::Unstage(change.id)
        };
        let cancel = AtomicBool::new(false);
        assert_eq!(
            run(store, request, &root, &cancel),
            Ok(Reply::Mutated),
            "{name}"
        );
        let written = std::fs::read(join(&fixture.repo, ".git/index")).unwrap();
        assert!(index::ordinary(Some(&written), format).is_ok(), "{name}");
    }

    /// A repository with `reftable` references, in both object formats (SHA-256 with
    /// `reftable` is Git 3.0's default), through the same boundary: on its unborn branch,
    /// status, an empty history, Stage and Unstage; then status with its branch, a comparison,
    /// the history with a commit's details, Stage and Unstage, the real Git agreeing. After Git
    /// compacts its tables into one it reads the same, with a table the list does not name and
    /// another file beside the list.
    #[cfg(windows)]
    #[test]
    fn a_reftable_repository_through_the_isolated_boundary() {
        for format in ObjectFormat::ALL {
            let Some(fixture) = Fixture::new(&format!("reftable-{}", format.value())) else {
                return;
            };
            let root = fixture.root();
            let mut store = GitStore::new();
            let cancel = AtomicBool::new(false);
            fixture.init(format, RefStorage::Reftable);
            fixture.write("novo.txt", "novo\n");
            let status = status_of(&mut store, &root);
            assert_eq!((status.branch.as_str(), status.detached), ("main", false));
            let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
                panic!("unborn history");
            };
            assert!(page.unborn && page.commits.is_empty() && !page.detached);
            act(&mut store, &fixture, "novo.txt", true, format);
            assert_eq!(real_status(&fixture), ["A  novo.txt"]);
            act(&mut store, &fixture, "novo.txt", false, format);
            assert_eq!(real_status(&fixture), ["?? novo.txt"]);
            std::fs::remove_file(join(&fixture.repo, "novo.txt")).unwrap();
            fixture.repo_teste_with(format, RefStorage::Reftable);
            let expected = [
                ("LEIA-ME.md".to_owned(), 'M', ' '),
                ("src/main.ts".to_owned(), ' ', 'M'),
                ("docs/notas.txt".to_owned(), '?', '?'),
            ];
            let status = status_of(&mut store, &root);
            assert_eq!((status.branch.as_str(), status.detached), ("main", false));
            assert_eq!(columns(&status), expected);
            let main = status.changes.iter().find(|c| c.name == "src/main.ts");
            match run(
                &mut store,
                Request::Compare(main.unwrap().id),
                &root,
                &cancel,
            ) {
                Ok(Reply::Comparison(c)) => assert_eq!(
                    (c.original.as_str(), c.modified.as_str()),
                    (
                        "export function main() {\n  return 1\n}\n",
                        "export function main() {\n  return 2\n}\n"
                    )
                ),
                other => panic!("compare: {other:?}"),
            }
            let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
                panic!("history");
            };
            let subjects: Vec<&str> = page.commits.iter().map(|c| c.subject.as_str()).collect();
            assert_eq!(
                subjects,
                [
                    "Documenta o guia de uso",
                    "Adiciona o módulo principal",
                    "Cria o projeto"
                ]
            );
            assert!(!page.unborn && !page.detached);
            let commit = Request::HistoryCommit {
                snapshot: page.snapshot,
                commit: page.commits[1].id,
            };
            let Ok(Reply::Commit(detail)) = run(&mut store, commit, &root, &cancel) else {
                panic!("commit");
            };
            let names: Vec<(&str, char)> = detail
                .files
                .iter()
                .map(|f| (f.name.as_str(), f.status))
                .collect();
            assert_eq!(names, [("src/main.ts", 'A'), ("src/util.ts", 'A')]);
            // Compacted, with a table the list does not name and another file beside it.
            fixture.git(&["pack-refs", "--all"], b"");
            let reftable = join(&fixture.repo, ".git/reftable");
            let list = std::fs::read_to_string(paths::join(&reftable, "tables.list")).unwrap();
            assert_eq!(list.lines().count(), 1, "{list}");
            let unlisted = "0x0000000000ff-0x0000000000ff-00000000.ref";
            std::fs::write(paths::join(&reftable, unlisted), b"not a table").unwrap();
            std::fs::write(paths::join(&reftable, "notas.tmp"), b"").unwrap();
            assert_eq!(columns(&status_of(&mut store, &root)), expected);
            act(&mut store, &fixture, "src/main.ts", true, format);
            act(&mut store, &fixture, "LEIA-ME.md", false, format);
            act(&mut store, &fixture, "docs/notas.txt", true, format);
            assert_eq!(
                real_status(&fixture),
                [" M LEIA-ME.md", "A  docs/notas.txt", "M  src/main.ts"]
            );
            assert!(matches!(history_of(&mut store, &root), Ok(Reply::Page(_))));
            let last = LAST_TEMPORARY
                .with(|t| t.borrow().clone())
                .expect("a private copy");
            assert!(!exists(&last).unwrap(), "private copies are removed");
        }
    }

    /// In `reftable`, a branch that moves rewrites only the tables, which both witnesses
    /// cover: the status snapshot no longer authorizes Stage, and the history snapshot's next
    /// read is stale, nothing written; a lock file beside the list makes a run stale until it
    /// goes. With the branch back and a fresh status, the same Stage passes.
    #[cfg(windows)]
    #[test]
    fn a_branch_move_in_reftable_invalidates_the_authority() {
        let Some(fixture) = Fixture::new("reftable-move") else {
            return;
        };
        fixture.repo_teste_with(SHA256, RefStorage::Reftable);
        let root = fixture.root();
        let mut store = GitStore::new();
        let cancel = AtomicBool::new(false);
        let git = join(&fixture.repo, ".git");
        let index = paths::join(&git, "index");
        let status = status_of(&mut store, &root);
        let main = status.changes.iter().find(|c| c.name == "src/main.ts");
        let main = main.unwrap().id;
        let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
            panic!("history");
        };
        let head = String::from_utf8(fixture.git(&["rev-parse", "HEAD"], b"")).unwrap();
        // Only the tables change: `HEAD`, `refs/heads` and the index stay as they were.
        let fixed =
            || ["HEAD", "refs/heads", "index"].map(|path| std::fs::read(join(&git, path)).unwrap());
        let before = fixed();
        let before_index = std::fs::read(&index).unwrap();
        fixture.git(&["update-ref", "refs/heads/main", "HEAD~1"], b"");
        assert_eq!(fixed(), before);
        assert_eq!(
            run(&mut store, Request::Stage(main), &root, &cancel),
            Err(GitFailure::stale())
        );
        assert_eq!(std::fs::read(&index).unwrap(), before_index);
        let commit = Request::HistoryCommit {
            snapshot: page.snapshot,
            commit: page.commits[0].id,
        };
        assert_eq!(
            run(&mut store, commit, &root, &cancel),
            Err(GitFailure::stale())
        );
        fixture.git(&["update-ref", "refs/heads/main", head.trim_end()], b"");
        let lock = join(&git, "reftable/tables.list.lock");
        std::fs::write(&lock, b"").unwrap();
        assert_eq!(
            run(&mut store, Request::Status, &root, &cancel).map(|_| ()),
            Err(GitFailure::stale())
        );
        std::fs::remove_file(&lock).unwrap();
        act(&mut store, &fixture, "src/main.ts", true, SHA256);
    }

    /// A private copy whose `HEAD` does not resolve to the commit witnessed refuses. A
    /// `reftable` copy without its list or with an empty one (where Git's own status lists
    /// every file as added) or without its tables refuses status, history and Unstage as
    /// metadata, writing nothing. In both ref storages, a branch whose commit `rev-parse` does
    /// not give is unborn only when `show-ref` finds it missing and Git's full listing of the
    /// references does not hold it: otherwise status and Unstage refuse as metadata, and even
    /// then the write refuses an Unstage of a change that is not an added file, which it would
    /// remove; and a history snapshot whose next read's copy resolves `HEAD` to another commit
    /// is stale.
    #[cfg(windows)]
    #[test]
    fn a_private_copy_whose_head_does_not_resolve_refuses() {
        let refused = GitFailure::with(GitError::Unsupported, GitReason::Metadata);
        let cancel = AtomicBool::new(false);
        let Some(fixture) = Fixture::new("unresolved") else {
            return;
        };
        fixture.repo_teste_with(SHA256, RefStorage::Reftable);
        let root = fixture.root();
        let mut store = GitStore::new();
        let index = join(&fixture.repo, ".git/index");
        // The copy without its list (0), with an empty list (1), without its tables (2).
        let unresolved = |kind: u8| -> PrivateEdit {
            Box::new(move |shadow: &str| {
                let folder = join(shadow, "reftable");
                let list = paths::join(&folder, "tables.list");
                match kind {
                    0 => std::fs::remove_file(&list).unwrap(),
                    1 => std::fs::write(&list, b"").unwrap(),
                    _ => {
                        for entry in std::fs::read_dir(&folder).unwrap() {
                            let entry = entry.unwrap();
                            if entry.file_name() != "tables.list" {
                                std::fs::remove_file(entry.path()).unwrap();
                            }
                        }
                    }
                }
            })
        };
        // The control: Git's own status of the copy without its list, and with an empty one.
        let control = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = |kind: u8| -> PrivateEdit {
            let seen = control.clone();
            let (executable, home) = (fixture.executable.clone(), fixture.home.clone());
            let repo = fixture.repo.clone();
            let edit = unresolved(kind);
            Box::new(move |shadow: &str| {
                edit(shadow);
                let args = [
                    format!("--git-dir={shadow}"),
                    format!("--work-tree={repo}"),
                    "status".to_owned(),
                    "--porcelain=v1".to_owned(),
                ];
                let home = Path::new(&home);
                // The private folder has no index of its own yet.
                let own = join(&repo, ".git/index");
                let io = Io {
                    index: Some(&own),
                    ..Io::default()
                };
                let output =
                    git_process::run(&executable, &args, home, &|| false, FIXTURE_BOUNDS, io);
                seen.borrow_mut().push(output.unwrap());
            })
        };
        let consumed = || PRIVATE_EDIT.with(|e| e.borrow().is_none());
        for kind in 0..3 {
            let status = status_of(&mut store, &root);
            let leia = status.changes.iter().find(|c| c.name == "LEIA-ME.md");
            let leia = leia.unwrap().id;
            let before = std::fs::read(&index).unwrap();
            let edit = if kind < 2 {
                observed(kind)
            } else {
                unresolved(kind)
            };
            PRIVATE_EDIT.with(|e| *e.borrow_mut() = Some(edit));
            assert_eq!(
                run(&mut store, Request::Unstage(leia), &root, &cancel),
                Err(refused),
                "{kind}"
            );
            assert!(consumed(), "{kind}");
            assert_eq!(std::fs::read(&index).unwrap(), before);
            for request in [Request::Status, Request::History] {
                PRIVATE_EDIT.with(|e| *e.borrow_mut() = Some(unresolved(kind)));
                let result = run(&mut store, request.clone(), &root, &cancel).map(|_| ());
                assert_eq!(result, Err(refused), "{kind} {request:?}");
                assert!(consumed(), "{kind} {request:?}");
            }
        }
        for output in control.borrow().iter() {
            let output = String::from_utf8(output.clone()).unwrap();
            assert!(output.contains("A  package.json"), "{output}");
        }
        assert_eq!(control.borrow().len(), 2);
        // A branch that exists, in both ref storages: `rev-parse` gives no commit (a read that
        // failed), then `show-ref` finds it missing too; Git's full listing of the references
        // (here from a real table, or `packed-refs` and loose files) still holds it, so both
        // refuse. With the listing empty as well, the branch reads as unborn: a status, which
        // still finds the commit, refuses, and so does an Unstage that would remove the entry.
        let Some(files) = Fixture::new("unresolved-files") else {
            return;
        };
        files.repo_teste_with(SHA256, RefStorage::Files);
        for fixture in [&fixture, &files] {
            let root = fixture.root();
            let mut store = GitStore::new();
            let index = join(&fixture.repo, ".git/index");
            let before = std::fs::read(&index).unwrap();
            for none in [&["rev-parse"][..], &["rev-parse", "show-ref"]] {
                let status = status_of(&mut store, &root);
                let leia = status.changes.iter().find(|c| c.name == "LEIA-ME.md");
                let leia = leia.unwrap().id;
                QUERY_NONE.with(|q| *q.borrow_mut() = none.to_vec());
                let unstaged = run(&mut store, Request::Unstage(leia), &root, &cancel);
                let status = run(&mut store, Request::Status, &root, &cancel).map(|_| ());
                QUERY_NONE.with(|q| q.borrow_mut().clear());
                assert_eq!(
                    (unstaged.map(|_| ()), status),
                    (Err(refused), Err(refused)),
                    "{none:?}"
                );
            }
            let shown = status_of(&mut store, &root);
            let leia = shown.changes.iter().find(|c| c.name == "LEIA-ME.md");
            QUERY_NONE.with(|q| *q.borrow_mut() = vec!["rev-parse", "show-ref", "for-each-ref"]);
            let removal = run(
                &mut store,
                Request::Unstage(leia.unwrap().id),
                &root,
                &cancel,
            );
            let status = run(&mut store, Request::Status, &root, &cancel).map(|_| ());
            QUERY_NONE.with(|q| q.borrow_mut().clear());
            assert_eq!(status, Err(refused));
            assert!(
                rows(&shown).contains(&"M  LEIA-ME.md".to_owned()),
                "{shown:?}"
            );
            assert_eq!(removal, Err(GitFailure::stale()));
            assert_eq!(std::fs::read(&index).unwrap(), before);
        }
        // A history snapshot's next read finds `HEAD` at another commit in its copy.
        for storage in [RefStorage::Files, RefStorage::Reftable] {
            let Some(fixture) = Fixture::new(&format!("witnessed-{}", storage.value())) else {
                return;
            };
            fixture.repo_teste_with(SHA256, storage);
            let root = fixture.root();
            let mut store = GitStore::new();
            let head = String::from_utf8(fixture.git(&["rev-parse", "HEAD"], b"")).unwrap();
            let parent = String::from_utf8(fixture.git(&["rev-parse", "HEAD~1"], b"")).unwrap();
            let saved = paths::join(&fixture.base, "saved-reftable");
            if storage == RefStorage::Reftable {
                fixture.git(&["update-ref", "refs/heads/main", parent.trim_end()], b"");
                let tables = join(&fixture.repo, ".git/reftable");
                std::fs::create_dir(&saved).unwrap();
                for entry in std::fs::read_dir(&tables).unwrap() {
                    let entry = entry.unwrap();
                    std::fs::copy(
                        entry.path(),
                        paths::join(&saved, &entry.file_name().to_string_lossy()),
                    )
                    .unwrap();
                }
                fixture.git(&["update-ref", "refs/heads/main", head.trim_end()], b"");
            }
            let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
                panic!("history");
            };
            let older: Box<dyn FnOnce(&str)> = match storage {
                RefStorage::Files => Box::new(move |shadow: &str| {
                    std::fs::write(join(shadow, "refs/heads/main"), parent).unwrap();
                }),
                RefStorage::Reftable => Box::new(move |shadow: &str| {
                    let tables = join(shadow, "reftable");
                    std::fs::remove_dir_all(&tables).unwrap();
                    std::fs::create_dir(&tables).unwrap();
                    for entry in std::fs::read_dir(&saved).unwrap() {
                        let entry = entry.unwrap();
                        let name = entry.file_name().to_string_lossy().into_owned();
                        std::fs::copy(entry.path(), paths::join(&tables, &name)).unwrap();
                    }
                }),
            };
            let commit = Request::HistoryCommit {
                snapshot: page.snapshot,
                commit: page.commits[1].id,
            };
            PRIVATE_EDIT.with(|e| *e.borrow_mut() = Some(older));
            assert_eq!(
                run(&mut store, commit, &root, &cancel),
                Err(GitFailure::stale())
            );
            assert!(store.history.is_none(), "{storage:?}");
            let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
                panic!("history again");
            };
            let commit = Request::HistoryCommit {
                snapshot: page.snapshot,
                commit: page.commits[1].id,
            };
            let result = run(&mut store, commit, &root, &cancel);
            assert!(matches!(result, Ok(Reply::Commit(_))), "{result:?}");
        }
    }

    /// A private configuration of the other ref storage (as if it were rendered wrong) never
    /// reaches the write: the private copy's Git names another ref storage right after the
    /// configuration run, so Stage stops after the version, configuration and format runs,
    /// before the object folder is checked, with the configuration's message, and the index is
    /// the same, byte for byte; a status refuses at the same point.
    #[cfg(windows)]
    #[test]
    fn a_private_configuration_of_the_other_ref_storage_writes_nothing() {
        let refused = GitFailure::with(GitError::Unsupported, GitReason::Configuration);
        let cancel = AtomicBool::new(false);
        for storage in [RefStorage::Files, RefStorage::Reftable] {
            let Some(fixture) = Fixture::new(&format!("private-{}", storage.value())) else {
                return;
            };
            fixture.repo_teste_with(SHA256, storage);
            let root = fixture.root();
            let mut store = GitStore::new();
            let other = match storage {
                RefStorage::Files => "extensions.refstorage\nreftable\0",
                RefStorage::Reftable => "",
            };
            let listing = format!(
                "core.repositoryformatversion\n1\0extensions.objectformat\nsha256\0{other}"
            );
            let wrong = RepositoryConfig::parse(&listing).unwrap().render();
            let status = status_of(&mut store, &root);
            let main = status.changes.iter().find(|c| c.name == "src/main.ts");
            let before = std::fs::read(join(&fixture.repo, ".git/index")).unwrap();
            PRIVATE_CONFIG.with(|c| *c.borrow_mut() = Some(wrong.clone()));
            let result = run(&mut store, Request::Stage(main.unwrap().id), &root, &cancel);
            let spent = store.take_timing();
            let status = run(&mut store, Request::Status, &root, &cancel).map(|_| ());
            let status_spent = store.take_timing();
            PRIVATE_CONFIG.with(|c| *c.borrow_mut() = None);
            assert_eq!(result, Err(refused), "{storage:?}");
            assert_eq!(status, Err(refused), "{storage:?}");
            // The write asks for everything again; the status only for the formats.
            for (spent, programs) in [(spent, 3), (status_spent, 1)] {
                assert_eq!(
                    (spent.of(Phase::Objects), spent.programs),
                    (0, programs),
                    "{spent:?}"
                );
            }
            assert_eq!(
                std::fs::read(join(&fixture.repo, ".git/index")).unwrap(),
                before
            );
        }
    }

    /// The private copy of `reftable/` holds `tables.list` and exactly the tables it names: a
    /// table the list does not name and another file stay out. A named table missing from the
    /// folder, or a lock file (the list's or a table's, in either letter case), makes the run
    /// stale; a list missing or malformed, the folder missing or a junction in its place, and
    /// a hard-linked table refuse as metadata. With each put back, the repository reads again.
    #[cfg(windows)]
    #[test]
    fn the_reftable_copy_takes_only_the_listed_tables() {
        let Some(fixture) = Fixture::new("reftable-copy") else {
            return;
        };
        fixture.repo_teste_with(SHA256, RefStorage::Reftable);
        fixture.git(&["pack-refs", "--all"], b"");
        let root = fixture.root();
        let mut store = GitStore::new();
        let cancel = AtomicBool::new(false);
        let reftable = join(&fixture.repo, ".git/reftable");
        let list_path = paths::join(&reftable, "tables.list");
        let list = std::fs::read_to_string(&list_path).unwrap();
        let table = list.trim_end().to_owned();
        assert_eq!(list.lines().count(), 1, "{list}");
        let unlisted = paths::join(&reftable, "0x0000000000ff-0x0000000000ff-00000000.ref");
        std::fs::write(&unlisted, b"not a table").unwrap();
        std::fs::write(paths::join(&reftable, "notas.tmp"), b"").unwrap();
        // What the copy holds.
        let copied = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = copied.clone();
        let listed: PrivateEdit = Box::new(move |shadow: &str| {
            for entry in std::fs::read_dir(join(shadow, "reftable")).unwrap() {
                let name = entry.unwrap().file_name().to_string_lossy().into_owned();
                seen.borrow_mut().push(name);
            }
        });
        PRIVATE_EDIT.with(|e| *e.borrow_mut() = Some(listed));
        assert_eq!(status_of(&mut store, &root).changes.len(), 3);
        let mut expected = vec!["tables.list".to_owned(), table.clone()];
        expected.sort();
        copied.borrow_mut().sort();
        assert_eq!(*copied.borrow(), expected);
        let status = |store: &mut GitStore| run(store, Request::Status, &root, &cancel).map(|_| ());
        let metadata = Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata));
        // Stale: a named table missing, a lock file.
        let missing = "0x000000000010-0x000000000010-0badc0de.ref";
        std::fs::write(&list_path, format!("{table}\n{missing}\n")).unwrap();
        assert_eq!(status(&mut store), Err(GitFailure::stale()));
        std::fs::write(&list_path, &list).unwrap();
        for lock in [
            "tables.list.lock".to_owned(),
            format!("{table}.lock"),
            "X.LOCK".into(),
        ] {
            let path = paths::join(&reftable, &lock);
            std::fs::write(&path, b"").unwrap();
            assert_eq!(status(&mut store), Err(GitFailure::stale()), "{lock}");
            std::fs::remove_file(&path).unwrap();
        }
        // Metadata: the list malformed or missing, the folder missing or a junction.
        std::fs::write(&list_path, "x\n").unwrap();
        assert_eq!(status(&mut store), metadata);
        std::fs::remove_file(&list_path).unwrap();
        assert_eq!(status(&mut store), metadata);
        std::fs::write(&list_path, &list).unwrap();
        let away = join(&fixture.repo, ".git/reftable-away");
        std::fs::rename(&reftable, &away).unwrap();
        assert_eq!(status(&mut store), metadata);
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J", &reftable, &away])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if made {
            let result = status(&mut store);
            let _ = std::process::Command::new("cmd")
                .args(["/c", "rmdir", &reftable])
                .status();
            assert_eq!(result, metadata, "junction");
        }
        std::fs::rename(&away, &reftable).unwrap();
        // A hard-linked table.
        let linked = paths::join(&fixture.base, "linked.ref");
        std::fs::hard_link(paths::join(&reftable, &table), &linked).unwrap();
        assert_eq!(status(&mut store), metadata);
        std::fs::remove_file(&linked).unwrap();
        assert_eq!(status_of(&mut store, &root).changes.len(), 3);
    }

    /// In both ref storages, the history's snapshot witnesses every reference: a tag created
    /// while the current branch stays makes its next read stale and drops it; a new snapshot
    /// reads. A `HEAD` that names a reference outside the branches refuses status and history
    /// as metadata.
    #[cfg(windows)]
    #[test]
    fn the_history_witness_covers_every_reference() {
        let refused = GitFailure::with(GitError::Unsupported, GitReason::Metadata);
        let cancel = AtomicBool::new(false);
        for storage in [RefStorage::Files, RefStorage::Reftable] {
            let Some(fixture) = Fixture::new(&format!("references-{}", storage.value())) else {
                return;
            };
            fixture.repo_teste_with(SHA256, storage);
            let root = fixture.root();
            let mut store = GitStore::new();
            let detail = |store: &mut GitStore| {
                let Ok(Reply::Page(page)) = history_of(store, &root) else {
                    panic!("history");
                };
                Request::HistoryCommit {
                    snapshot: page.snapshot,
                    commit: page.commits[1].id,
                }
            };
            let commit = detail(&mut store);
            fixture.git(&["tag", "v1"], b"");
            assert_eq!(
                run(&mut store, commit, &root, &cancel),
                Err(GitFailure::stale()),
                "{storage:?}"
            );
            assert!(store.history.is_none(), "{storage:?}");
            let commit = detail(&mut store);
            let result = run(&mut store, commit, &root, &cancel);
            assert!(matches!(result, Ok(Reply::Commit(_))), "{result:?}");
            fixture.git(&["symbolic-ref", "HEAD", "refs/tags/v1"], b"");
            let status = run(&mut store, Request::Status, &root, &cancel).map(|_| ());
            assert_eq!(status, Err(refused), "{storage:?}");
            assert_eq!(history_of(&mut store, &root).map(|_| ()), Err(refused));
            fixture.git(&["symbolic-ref", "HEAD", "refs/heads/main"], b"");
            assert_eq!(status_of(&mut store, &root).branch, "main");
        }
    }

    /// A detached `HEAD` in both ref storages and both object formats: status shows its
    /// commit's first 12 digits as detached, the history pages from it, and Unstage takes
    /// `HEAD`'s entry back.
    #[cfg(windows)]
    #[test]
    fn a_detached_head_in_both_ref_formats() {
        for storage in [RefStorage::Files, RefStorage::Reftable] {
            for format in ObjectFormat::ALL {
                let tag = format!("detached-{}-{}", storage.value(), format.value());
                let Some(fixture) = Fixture::new(&tag) else {
                    return;
                };
                fixture.repo_teste_with(format, storage);
                fixture.git(&["checkout", "--quiet", "--detach"], b"");
                let head = fixture.git(&["rev-parse", "HEAD"], b"");
                let root = fixture.root();
                let mut store = GitStore::new();
                let status = status_of(&mut store, &root);
                assert!(status.detached, "{tag}");
                assert_eq!(status.branch.as_bytes(), &head[..12]);
                assert_eq!(status.changes.len(), 3);
                let Ok(Reply::Page(page)) = history_of(&mut store, &root) else {
                    panic!("detached history");
                };
                assert!(page.detached && !page.unborn && page.commits.len() == 3);
                act(&mut store, &fixture, "LEIA-ME.md", false, format);
                assert_eq!(
                    real_status(&fixture),
                    [" M LEIA-ME.md", " M src/main.ts", "?? docs/notas.txt"]
                );
            }
        }
    }
}
