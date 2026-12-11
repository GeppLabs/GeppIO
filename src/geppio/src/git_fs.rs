//! The Git owner of a window:
//! status, comparison, the two index actions and first-parent history of the Explorer's
//! selected root, run off the UI thread one operation at a time.
//!
//! **Boundary.** Every operation:
//! - revalidates the root's identity chain (the Explorer's grant) before, after every Git
//!   command and after cleanup, and stops on cancellation or after 15 seconds;
//! - accepts only an exact top-level `.git` directory: linked worktrees, shallow clones,
//!   alternates, grafts, replace refs and every link or special file in the metadata refuse;
//! - copies only `HEAD`, `index`, `packed-refs`, `refs/`, loose objects, matching pack/idx
//!   pairs and bounded `info/exclude`/`info/attributes` into a fresh private folder under the
//!   host's temporary folder (never inside the project), and runs Git with that copy as its
//!   `--git-dir` and a configuration rebuilt from a few validated local `core` values and the
//!   object format (`fsmonitor = false`, no hooks, aliases, filters, drivers, includes or
//!   network);
//! - parses the original configuration as data only (`config --no-includes --file`,
//!   [`RepositoryConfig`]) before the folders are copied: SHA-1 or SHA-256 objects with
//!   references in files; any other extension, filters, `core.worktree`, external excludes or
//!   attributes, a bare repository and an unknown format refuse. Every object name read
//!   afterwards, from the copy's walk to each parser of Git's output, has the format's
//!   length, each object the history reads is hashed with its digest, and the index's
//!   framing and trailer are checked by the format before Git reads it ([`index::framed`]);
//!   the index write runs only once the private copy's Git names the same format;
//! - walks the working tree breadth-first, asking Git's `check-ignore` per level, so
//!   ignored untracked trees are never entered, and checks folder, rule-file and link
//!   witnesses around status;
//! - removes its private folder at the end.
//!
//! **The one write** ("Preparar"/"Despreparar"), in either object format once the private
//! copy's Git names the configured one, witnesses the metadata and the selected file,
//! prepares a single full-index binary patch between two private trees ([`patch::checked`]),
//! checks the real object folder, that the configuration is still the one copied and that
//! the real index parses with the format, and only then runs `apply --cached` with
//! `GIT_INDEX_FILE` and `GIT_OBJECT_DIRECTORY` pointing at the real index and objects. Git
//! takes the index lock and checks the preimage itself; the result is checked entry by entry
//! afterwards, and any failure after the write started is reported as uncertain.
//!
//! Paths stay here; results carry repository-relative names and fixed messages only.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use geppio_core::explorer::NodeId;
use geppio_core::explorer::store;
use geppio_core::git::config::RepositoryConfig;
use geppio_core::git::format::{ObjectEntry, ObjectFormat, fan_out};
use geppio_core::git::history::{self, Changed, Detail, HistoryState, ObjectKind, Page, Summary};
use geppio_core::git::index::{self, IndexEntry};
use geppio_core::git::limits::{
    HISTORY_COMMITS, HISTORY_PAGE, HISTORY_PAGE_BYTES, HISTORY_RETAINED_BYTES, METADATA, NODES,
    OUTPUT, TEXT, TIMEOUT_MS,
};
use geppio_core::git::listing;
use geppio_core::git::patch;
use geppio_core::git::sha::{Sha256, hex};
use geppio_core::git::status::{self as git_status, HISTORY_BASIS, WORKING_BASIS, relative_name};
use geppio_core::git::{GitChange, GitComparison, GitError, GitFailure, GitReason, GitStatus};
use geppio_core::host::Expect;
use geppio_fs::ListedName;
use geppio_fs::name as names;
use geppio_fs::path::native as paths;
use geppio_platform::{Stamp, file_identity, file_stamp, handle_stamp};

use crate::git_parse::{branch_of, supported_version};
use crate::git_process::{self, Io};
use crate::git_timing::{Phase, Phases, Timing};
use crate::host_fs::{HostFs, plain_path, verbatim};
use crate::i18n::Msg;

type R<T> = Result<T, GitFailure>;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Status,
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
    fn history(self) -> bool {
        matches!(
            self,
            Request::History
                | Request::HistoryPage { .. }
                | Request::HistoryCommit { .. }
                | Request::HistoryCompare { .. }
        )
    }
    fn mutation(self) -> Option<(u64, bool)> {
        match self {
            Request::Stage(id) => Some((id, true)),
            Request::Unstage(id) => Some((id, false)),
            _ => None,
        }
    }
}

/// A successful result (`GitResult` with `ok: true`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Status(GitStatus),
    Comparison(GitComparison),
    Mutated,
    Page(Page),
    Commit(Detail),
}

/// What a status snapshot authorizes: the metadata witness and each eligible change's file
/// witness.
#[derive(Clone, Debug)]
struct Authority {
    metadata: String,
    files: HashMap<u64, String>,
}

/// The per-window owner (`GitStore`): the last status snapshot and its authority, and the
/// retained history. It travels with the operation that holds it.
#[derive(Clone, Debug, Default)]
pub struct GitStore {
    status: Option<(NodeId, GitStatus)>,
    authority: Option<Authority>,
    history: Option<(NodeId, HistoryState)>,
    issued: u64,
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

    /// `revoke`: drops every snapshot (root change, release, a superseded operation).
    pub fn revoke(&mut self) {
        self.status = None;
        self.authority = None;
        self.history = None;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Directory,
    File,
    Link,
    Other,
}

/// `lstat` with the identity, attributes and change time of the object itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Meta {
    kind: Kind,
    size: u64,
    modified: u64,
    stamp: Stamp,
}

impl Meta {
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

#[cfg(windows)]
fn modified(meta: &std::fs::Metadata) -> u64 {
    std::os::windows::fs::MetadataExt::last_write_time(meta)
}

#[cfg(not(windows))]
fn modified(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64)
}

fn lstat(path: &str) -> R<Meta> {
    let target = host(path)?;
    let meta =
        std::fs::symlink_metadata(&target).map_err(|_| GitFailure::new(GitError::Unavailable))?;
    let kind = meta.file_type();
    let kind = if kind.is_symlink() {
        Kind::Link
    } else if kind.is_dir() {
        Kind::Directory
    } else if kind.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    let stamp = file_stamp(&target).ok_or(GitFailure::new(GitError::Unavailable))?;
    Ok(Meta {
        kind,
        size: meta.len(),
        modified: modified(&meta),
        stamp,
    })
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
    let entries =
        std::fs::read_dir(host(path)?).map_err(|_| GitFailure::new(GitError::Unavailable))?;
    Ok(entries.map(|entry| {
        let entry = entry.map_err(|_| GitFailure::new(GitError::Unavailable))?;
        Ok(ListedName::from_os(&entry.file_name()))
    }))
}

/// `boundedRead`: a single-link regular file in a plain folder chain, at most `cap` bytes,
/// read through a handle that must stay the same object, size, write time and change time.
fn bounded_read(path: &str, cap: usize) -> R<Vec<u8>> {
    use std::io::Read as _;
    let chain = inspect(path, Expect::File)?;
    let before = lstat(path)?;
    if before.size > cap as u64 {
        return Err(GitFailure::limit());
    }
    let target = host(path)?;
    let mut file =
        std::fs::File::open(&target).map_err(|_| GitFailure::new(GitError::Unavailable))?;
    let initial = handle_stamp(&file).ok_or(GitFailure::new(GitError::Unavailable))?;
    if initial.identity != before.stamp.identity {
        return Err(GitFailure::stale());
    }
    let mut bytes = Vec::with_capacity(before.size as usize);
    (&mut file)
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| GitFailure::new(GitError::Unavailable))?;
    if bytes.len() > cap {
        return Err(GitFailure::limit());
    }
    let after = handle_stamp(&file).ok_or(GitFailure::new(GitError::Unavailable))?;
    let size = file
        .metadata()
        .map_err(|_| GitFailure::new(GitError::Unavailable))?;
    drop(file);
    let last = lstat(path)?;
    if after != initial
        || size.len() != before.size
        || modified(&size) != before.modified
        || last != before
        || inspect(path, Expect::File)? != chain
    {
        return Err(GitFailure::stale());
    }
    Ok(bytes)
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

fn make_dir(path: &str) -> R<()> {
    std::fs::create_dir(host(path)?).map_err(|_| GitFailure::new(GitError::Unavailable))
}

/// The witness of a file that may be missing (`fileWitness`): a missing file is the chain of
/// its nearest existing folder; a present one is its identity, times, chain and digest.
fn file_witness(path: &str) -> R<String> {
    if !exists(path)? {
        let mut parent = paths::parent(path);
        while let Some(folder) = parent {
            if exists(folder)? {
                return Ok(format!("missing:{}", inspect(folder, Expect::Directory)?));
            }
            parent = paths::parent(folder);
        }
        return Err(GitError::Unavailable.into());
    }
    let bytes = bounded_read(path, TEXT)?;
    let meta = lstat(path)?;
    let mut digest = Sha256::new();
    digest.update(&bytes);
    Ok(format!(
        "{}:{}:{}",
        meta.witness(),
        inspect(path, Expect::File)?,
        hex(&digest.finish())
    ))
}

fn folder_witness(path: &str) -> R<String> {
    let chain = inspect(path, Expect::Directory)?;
    Ok(format!("{chain}:{}", lstat(path)?.witness()))
}

fn link_witness(path: &str) -> R<String> {
    let meta = lstat(path)?;
    if meta.kind != Kind::Link {
        return Err(GitFailure::stale());
    }
    let target = std::fs::read_link(host(path)?).map_err(|_| GitFailure::stale())?;
    Ok(format!("{}:{}", meta.witness(), target.to_string_lossy()))
}

/// `resolve(dirname(link), readlink(link))` as a plain drive path, if it is one.
fn resolve_link(link: &str) -> Option<String> {
    let target = std::fs::read_link(verbatim(link).ok()?).ok()?;
    resolve_target(link, target.to_str()?)
}

/// [`resolve_link`] on the text a link names. A device form (`\\?\`, `\??\`) must name a
/// drive path: a volume GUID, `GLOBALROOT` or UNC target is refused, never read as a
/// relative name.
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

/// The history head: the branch (or detached object) and its object from the original or the
/// private metadata, with a witness of everything read.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Head {
    reference: Option<String>,
    oid: Option<String>,
    witness: String,
}

/// The working tree's witnesses (`inspectWorkingTree`'s verifier).
#[derive(Default)]
struct Worktree {
    folders: Vec<(String, String)>,
    rules: Vec<(String, String)>,
    links: Vec<(String, String)>,
}

struct Run<'a> {
    root: &'a Root,
    cancel: &'a AtomicBool,
    deadline: Instant,
    temporary: Option<String>,
    write_started: bool,
    phase: GitReason,
    executable: String,
    base: Vec<String>,
    nodes: usize,
    /// The combined entry budget (`GIT_LIMITS.nodes`).
    limit: usize,
    timing: Timing,
}

impl Run<'_> {
    fn check(&self) -> R<()> {
        if self.cancel.load(Ordering::SeqCst) {
            return Err(GitFailure::stale());
        }
        if Instant::now() > self.deadline {
            return Err(GitError::Timeout.into());
        }
        Ok(())
    }

    /// `directories.folder(root)`: the root is still the folder the grant froze.
    fn folder(&self) -> R<String> {
        self.check()?;
        if inspect(&self.root.path, Expect::Directory)? != self.root.chain {
            return Err(GitFailure::stale());
        }
        Ok(self.root.path.clone())
    }

    fn invoke(&self, args: &[&str], cap: usize, io: Io<'_>) -> R<Vec<u8>> {
        self.check()?;
        let home = self
            .temporary
            .as_deref()
            .ok_or(GitFailure::new(GitError::Invalid))?;
        let mut full = self.base.clone();
        full.extend(args.iter().map(|a| (*a).to_owned()));
        let remaining = self
            .deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        let cancel = self.cancel;
        self.timing.ran();
        let output = git_process::run(
            &self.executable,
            &full,
            Path::new(home),
            &|| cancel.load(Ordering::SeqCst),
            cap,
            remaining,
            io,
        )?;
        self.check()?;
        self.folder()?;
        Ok(output)
    }

    /// The one index write (`apply --cached` on the real index). It starts only with
    /// [`WRITE_BUDGET`] of the operation left; once started, neither the operation's
    /// cancellation nor its deadline stops it (a killed Git could leave `index.lock`
    /// behind): it has its own bound, [`WRITE_BOUND`], and a job the app's closing does not
    /// end. Its outcome is still checked afterwards.
    fn invoke_write(&mut self, args: &[&str], io: Io<'_>) -> R<Vec<u8>> {
        self.check()?;
        write_budget(self.deadline.saturating_duration_since(Instant::now()))?;
        let home = self
            .temporary
            .as_deref()
            .ok_or(GitFailure::new(GitError::Invalid))?;
        let mut full = self.base.clone();
        full.extend(args.iter().map(|a| (*a).to_owned()));
        self.write_started = true;
        let output = git_process::run(
            &self.executable,
            &full,
            Path::new(home),
            &|| false,
            OUTPUT,
            WRITE_BOUND,
            io,
        )?;
        self.check()?;
        self.folder()?;
        Ok(output)
    }

    fn spend(&mut self) -> R<()> {
        self.nodes += 1;
        if self.nodes > self.limit {
            return Err(GitFailure::with(GitError::Limit, GitReason::WorktreeBudget));
        }
        Ok(())
    }

    /// The private copy's recursive walk (`walk`): every name safe, no link, single-link
    /// files only, and in `objects` only loose objects and pack/idx pairs named in `format`
    /// ([`ObjectFormat::object_entry`]; no MIDX, commit-graph, alternates, promisor or bitmap
    /// data, and a name of the other format refuses).
    fn walk(
        &mut self,
        git: &str,
        source: &str,
        target: &str,
        depth: usize,
        bytes: &mut usize,
        format: ObjectFormat,
    ) -> R<()> {
        self.check()?;
        if depth > 32 {
            return Err(GitFailure::limit());
        }
        inspect(source, Expect::Directory)?;
        // The walk descends from `<git>\objects` itself, so its spelling is exact.
        let objects = paths::join(git, "objects");
        let in_objects = source == objects || source.starts_with(&format!("{objects}\\"));
        let object_info = source.eq_ignore_ascii_case(&format!("{objects}\\info"));
        for raw in list(source)? {
            self.check()?;
            self.nodes += 1;
            if self.nodes > self.limit {
                return Err(GitFailure::limit());
            }
            let raw = raw?;
            let Some(name) = raw.as_str().filter(|n| names::shown(n).is_ok()) else {
                return Err(GitFailure::unsupported());
            };
            let child = paths::join(source, name);
            if in_objects {
                let relative: Vec<&str> = child[objects.len() + 1..].split('\\').collect();
                match format.object_entry(&relative) {
                    ObjectEntry::Copy => {}
                    ObjectEntry::Skip => continue,
                    ObjectEntry::Refuse => return Err(GitFailure::unsupported()),
                }
            }
            // Never let a racing redirect enter the private object database. Defence in
            // depth: `object_entry` already skips `objects/info`, and `body` refuses the
            // original's alternates before the copy.
            if object_info
                && ["alternates", "http-alternates"].contains(&name.to_lowercase().as_str())
            {
                return Err(GitFailure::unsupported());
            }
            let meta = lstat(&child)?;
            let single = file_identity(&host(&child)?).is_some_and(|i| i.links == 1);
            if meta.kind == Kind::Link
                || (meta.kind != Kind::Directory && (meta.kind != Kind::File || !single))
            {
                return Err(GitFailure::unsupported());
            }
            let destination = paths::join(target, name);
            if meta.kind == Kind::Directory {
                make_dir(&destination)?;
                self.walk(git, &child, &destination, depth + 1, bytes, format)?;
            } else {
                *bytes += meta.size as usize;
                if *bytes > METADATA {
                    return Err(GitFailure::limit());
                }
                let cap = (METADATA - *bytes + meta.size as usize).min(meta.size as usize);
                write_new(&destination, &bounded_read(&child, cap)?)?;
                self.timing.copied(meta.size);
            }
        }
        Ok(())
    }

    /// `metadataWitness`: the whole refs namespace, HEAD, config, packed-refs, the info
    /// rules and (with `index`) the index, by identity, times and content.
    fn metadata_witness(&self, git: &str, index: bool) -> R<String> {
        let mut hash = Sha256::new();
        hash.update(inspect(git, Expect::Directory)?.as_bytes());
        let mut nodes = 0usize;
        let mut bytes = 0usize;
        let mut names = vec![
            "HEAD",
            "config",
            "packed-refs",
            "refs",
            "info\\attributes",
            "info\\exclude",
        ];
        if index {
            names.push("index");
        }
        for name in names {
            let path = name
                .split('\\')
                .fold(git.to_owned(), |p, part| paths::join(&p, part));
            self.visit(git, &path, 0, &mut hash, &mut nodes, &mut bytes)?;
        }
        Ok(hex(&hash.finish()))
    }

    fn visit(
        &self,
        git: &str,
        path: &str,
        depth: usize,
        hash: &mut Sha256,
        nodes: &mut usize,
        bytes: &mut usize,
    ) -> R<()> {
        self.check()?;
        *nodes += 1;
        if *nodes > self.limit || depth > 32 {
            return Err(GitFailure::limit());
        }
        hash.update(&path.as_bytes()[git.len()..]).update(b"\0");
        if !exists(path)? {
            hash.update(b"absent");
            return Ok(());
        }
        let meta = lstat(path)?;
        if meta.kind == Kind::Directory {
            hash.update(inspect(path, Expect::Directory)?.as_bytes());
            let mut children = Vec::new();
            for raw in list(path)? {
                self.check()?;
                if children.len() + *nodes >= self.limit {
                    return Err(GitFailure::limit());
                }
                match raw?.as_str() {
                    Some(name) if names::shown(name).is_ok() => children.push(name.to_owned()),
                    _ => return Err(GitFailure::unsupported()),
                }
            }
            children.sort();
            for name in children {
                self.visit(
                    git,
                    &paths::join(path, &name),
                    depth + 1,
                    hash,
                    nodes,
                    bytes,
                )?;
            }
        } else {
            *bytes += meta.size as usize;
            if *bytes > METADATA {
                return Err(GitFailure::limit());
            }
            let data = bounded_read(path, (meta.size as usize).min(METADATA))?;
            hash.update(meta.witness().as_bytes()).update(&data);
        }
        Ok(())
    }

    /// `actionWitness`: the selected file and every `.gitignore`/`.gitattributes` on its way.
    fn action_witness(&self, root: &str, name: &str) -> R<String> {
        self.check()?;
        let mut hash = Sha256::new();
        hash.update(file_witness(&join(root, name))?.as_bytes());
        let parts: Vec<&str> = name.split('/').collect();
        let mut directory = root.to_owned();
        for component in std::iter::once("").chain(parts[..parts.len() - 1].iter().copied()) {
            self.check()?;
            if !component.is_empty() {
                directory = paths::join(&directory, component);
            }
            for rule in [".gitignore", ".gitattributes"] {
                self.check()?;
                hash.update(rule.as_bytes())
                    .update(b":")
                    .update(file_witness(&paths::join(&directory, rule))?.as_bytes());
            }
        }
        Ok(hex(&hash.finish()))
    }

    /// `validateObjectDestination`: the real object folder holds only loose objects and
    /// pack/idx pairs named in `format` (no accelerators, promisor files, alternates or `info`
    /// content).
    fn validate_objects(&self, objects: &str, format: ObjectFormat) -> R<()> {
        let mut nodes = 0usize;
        let mut size = 0u64;
        self.objects_walk(objects, objects, 0, &mut nodes, &mut size, format)
    }

    fn objects_walk(
        &self,
        objects: &str,
        path: &str,
        depth: usize,
        nodes: &mut usize,
        size: &mut u64,
        format: ObjectFormat,
    ) -> R<()> {
        self.check()?;
        inspect(path, Expect::Directory)?;
        for raw in list(path)? {
            self.check()?;
            *nodes += 1;
            if *nodes > self.limit || depth > 2 {
                return Err(GitFailure::limit());
            }
            let raw = raw?;
            let Some(name) = raw.as_str() else {
                return Err(GitFailure::unsupported());
            };
            let child = paths::join(path, name);
            let parts: Vec<&str> = child[objects.len() + 1..].split('\\').collect();
            let allowed = if parts.len() == 1 {
                fan_out(name) || name == "pack" || name == "info"
            } else {
                parts.len() == 2
                    && if parts[0] == "pack" {
                        format.pack_file(name)
                    } else {
                        fan_out(parts[0]) && format.loose_file(name)
                    }
            };
            if !allowed {
                return Err(GitFailure::unsupported());
            }
            let meta = lstat(&child)?;
            if meta.kind == Kind::Directory && parts.len() == 1 {
                self.objects_walk(objects, &child, depth + 1, nodes, size, format)?;
            } else {
                inspect(&child, Expect::File)?;
                *size += meta.size;
                if *size > METADATA as u64 {
                    return Err(GitFailure::limit());
                }
            }
        }
        Ok(())
    }

    /// The history head of a metadata folder: the private copy's, every name of the
    /// repository's `format`; or the original's, read before its configuration (`None`), whose
    /// names are only compared with the private copy's or witnessed
    /// ([`listing::names_object`]).
    fn history_head(&self, git: &str, format: Option<ObjectFormat>) -> R<Head> {
        self.check()?;
        let mut witness = Sha256::new();
        witness.update(inspect(git, Expect::Directory)?.as_bytes());
        let read = |path: &str, cap: usize, witness: &mut Sha256| -> R<Vec<u8>> {
            self.check()?;
            let before = lstat(path)?;
            if before.size > cap as u64 {
                return Err(GitFailure::limit());
            }
            let bytes = bounded_read(path, before.size as usize)?;
            let after = lstat(path)?;
            self.check()?;
            if before != after {
                return Err(GitFailure::stale());
            }
            witness
                .update(&path.as_bytes()[git.len()..])
                .update(before.witness().as_bytes())
                .update(&bytes);
            Ok(bytes)
        };
        let head_bytes = read(&paths::join(git, "HEAD"), 4096, &mut witness)?;
        let head = git_status::decode(&head_bytes)?;
        let head = head.strip_suffix('\n').unwrap_or(head);
        let Some(reference) = head.strip_prefix("ref: ") else {
            if !listing::names_object(head, format) {
                return Err(GitFailure::unsupported());
            }
            return Ok(Head {
                reference: None,
                oid: Some(head.to_owned()),
                witness: hex(&witness.finish()),
            });
        };
        if !reference.starts_with("refs/heads/") {
            return Err(GitFailure::unsupported());
        }
        let reference = reference.to_owned();
        if !relative_name(&reference)
            || reference.contains("..")
            || reference.contains("@{")
            || reference.contains(['~', '^', '?', '*', '[', ' '])
            || reference
                .split('/')
                .any(|p| p.starts_with('.') || p.ends_with(".lock"))
        {
            return Err(GitFailure::unsupported());
        }
        let parts: Vec<&str> = reference.split('/').collect();
        let loose = parts
            .iter()
            .fold(git.to_owned(), |p, part| paths::join(&p, part));
        let packed = paths::join(git, "packed-refs");
        let mut parent = git.to_owned();
        let mut has_parent = true;
        for part in &parts[..parts.len() - 1] {
            self.check()?;
            parent = paths::join(&parent, part);
            if !exists(&parent)? {
                has_parent = false;
                break;
            }
            witness.update(inspect(&parent, Expect::Directory)?.as_bytes());
        }
        let mut oid: Option<String> = None;
        if has_parent && exists(&loose)? {
            let bytes = read(&loose, 256, &mut witness)?;
            let text = git_status::decode(&bytes)?;
            let text = text.strip_suffix('\n').unwrap_or(text);
            if !listing::names_object(text, format) {
                return Err(GitFailure::unsupported());
            }
            oid = Some(text.to_owned());
        } else if exists(&packed)? {
            let bytes = read(&packed, METADATA, &mut witness)?;
            let mut offset = 0;
            while offset < bytes.len() {
                self.check()?;
                let end = bytes[offset..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map(|p| p + offset)
                    .ok_or_else(GitFailure::unsupported)?;
                if end - offset > 8192 {
                    return Err(GitFailure::unsupported());
                }
                let row = git_status::decode(&bytes[offset..end])?;
                offset = end + 1;
                if let Some((name, named)) = listing::packed_ref(row, format)?
                    && named == reference
                {
                    if oid.is_some() {
                        return Err(GitFailure::unsupported());
                    }
                    oid = Some(name.to_owned());
                }
            }
        }
        Ok(Head {
            reference: Some(reference),
            oid,
            witness: hex(&witness.finish()),
        })
    }

    /// `inspectWorkingTree`: a breadth-first walk where Git decides the ignores per level;
    /// tracked paths and their ancestors are always visited, ignored untracked trees never.
    fn working_tree(&mut self, root: &str, tracked: &[(String, String, u8)]) -> R<Worktree> {
        let key = |name: &str| name.to_lowercase();
        let mut held: HashMap<String, Option<(String, u8)>> = HashMap::new();
        let mut ancestors: HashSet<String> = HashSet::new();
        for (mode, name, stage) in tracked {
            let folded = key(name);
            let entry = if held.contains_key(&folded) {
                None
            } else {
                Some((mode.clone(), *stage))
            };
            held.insert(folded, entry);
            let parts: Vec<&str> = name.split('/').collect();
            for i in 1..parts.len() {
                ancestors.insert(key(&parts[..i].join("/")));
            }
        }
        let mut witness = Worktree::default();
        let mut level: Vec<(String, String, usize)> = vec![(root.to_owned(), String::new(), 0)];
        while !level.is_empty() {
            let mut children: Vec<(String, String, usize)> = Vec::new();
            let mut input_bytes = 0usize;
            for (path, name, depth) in &level {
                self.check()?;
                if *depth > 32 {
                    return Err(GitFailure::with(GitError::Limit, GitReason::WorktreeBudget));
                }
                witness.folders.push((path.clone(), folder_witness(path)?));
                for rule in [".gitignore", ".gitattributes"] {
                    let rule = paths::join(path, rule);
                    let value = file_witness(&rule).map_err(|_| {
                        GitFailure::with(GitError::Unsupported, GitReason::WorktreeRules)
                    })?;
                    witness.rules.push((rule, value));
                }
                for raw in list(path)? {
                    self.check()?;
                    self.spend()?;
                    let entry = match raw?.as_str() {
                        Some(entry) => entry.to_owned(),
                        None => {
                            return Err(GitFailure::with(
                                GitError::Unsupported,
                                GitReason::WorktreeSpecial,
                            ));
                        }
                    };
                    let git = entry.to_lowercase() == ".git";
                    if name.is_empty() && git {
                        continue;
                    }
                    if git {
                        return Err(GitFailure::with(GitError::Unsupported, GitReason::Layout));
                    }
                    let child = if name.is_empty() {
                        entry.clone()
                    } else {
                        format!("{name}/{entry}")
                    };
                    if depth + 1 > 32 {
                        return Err(GitFailure::with(GitError::Limit, GitReason::WorktreeBudget));
                    }
                    if !relative_name(&child) {
                        return Err(GitFailure::with(
                            GitError::Unsupported,
                            GitReason::WorktreeSpecial,
                        ));
                    }
                    input_bytes += child.len() + 1;
                    if input_bytes > OUTPUT {
                        return Err(GitFailure::with(GitError::Limit, GitReason::WorktreeBudget));
                    }
                    children.push((paths::join(path, &entry), child, depth + 1));
                }
            }
            let ignored = if children.is_empty() {
                HashSet::new()
            } else {
                self.ignored(root, &children)?
            };
            let mut next = Vec::new();
            for (path, name, depth) in children {
                self.check()?;
                let folded = key(&name);
                let mode = held.get(&folded);
                let parent = ancestors.contains(&folded);
                if ignored.contains(&name) && mode.is_none() && !parent {
                    continue;
                }
                // Submodule worktrees are ignored completely, as the fixed status flag does.
                if matches!(mode, Some(Some((m, 0))) if m == "160000") && !parent {
                    continue;
                }
                let meta = lstat(&path)?;
                match meta.kind {
                    Kind::Link => {
                        let redirect =
                            || GitFailure::with(GitError::Unsupported, GitReason::WorktreeRedirect);
                        if parent {
                            return Err(redirect());
                        }
                        // Only an ordinary file inside the root, confirmed without following
                        // a linked ancestor; folder, dangling and outside links refuse.
                        let target = resolve_link(&path).ok_or_else(redirect)?;
                        if target.to_lowercase() == root.to_lowercase()
                            || !paths::inside(root, &target)
                        {
                            return Err(redirect());
                        }
                        inspect(&target, Expect::File).map_err(|_| redirect())?;
                        witness.links.push((path.clone(), link_witness(&path)?));
                    }
                    Kind::Directory => next.push((path, name, depth)),
                    Kind::File => {}
                    Kind::Other => {
                        return Err(GitFailure::with(
                            GitError::Unsupported,
                            GitReason::WorktreeSpecial,
                        ));
                    }
                }
            }
            level = next;
        }
        Ok(witness)
    }

    /// One `check-ignore` batch for a level of the walk.
    fn ignored(&self, root: &str, children: &[(String, String, usize)]) -> R<HashSet<String>> {
        let mut input = Vec::new();
        for (_, name, _) in children {
            input.extend_from_slice(name.as_bytes());
            input.push(0);
        }
        let requested: HashSet<&str> = children.iter().map(|(_, n, _)| n.as_str()).collect();
        self.timing.mark(Phase::Walk);
        let output = self.invoke(
            &["-C", root, "check-ignore", "--no-index", "--stdin", "-z"],
            OUTPUT,
            Io {
                input: &input,
                ignore_query: true,
                ..Io::default()
            },
        )?;
        self.timing.mark(Phase::Ignore);
        let rules = || GitFailure::with(GitError::Unsupported, GitReason::WorktreeRules);
        let text = git_status::decode(&output).map_err(|_| rules())?;
        let mut names: Vec<&str> = text.split('\0').collect();
        if names.pop() != Some("") || names.iter().any(|n| !requested.contains(n)) {
            return Err(rules());
        }
        Ok(names.into_iter().map(str::to_owned).collect())
    }

    fn verify(&self, tree: &Worktree) -> R<()> {
        for (path, value) in &tree.folders {
            self.check()?;
            if folder_witness(path)? != *value {
                return Err(GitFailure::stale());
            }
        }
        for (path, value) in &tree.rules {
            self.check()?;
            if file_witness(path)? != *value {
                return Err(GitFailure::stale());
            }
        }
        for (path, value) in &tree.links {
            self.check()?;
            if link_witness(path)? != *value {
                return Err(GitFailure::stale());
            }
        }
        Ok(())
    }

    fn status(&mut self, store: &mut GitStore, tree: &Worktree) -> R<Vec<GitChange>> {
        self.verify(tree)?;
        self.timing.mark(Phase::Verify);
        let output = self.invoke(
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignore-submodules=all",
            ],
            OUTPUT,
            Io::default(),
        )?;
        self.timing.mark(Phase::Status);
        let changes = git_status::parse(&output, &mut || store.issue())?;
        self.timing.mark(Phase::Parse);
        self.verify(tree)?;
        Ok(changes)
    }

    fn blob(&self, oid: &str) -> R<Vec<u8>> {
        self.invoke(&["cat-file", "blob", oid], TEXT, Io::default())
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

/// The host's temporary folder as a canonical drive path.
fn scratch_base() -> R<String> {
    let temp = std::fs::canonicalize(std::env::temp_dir())
        .map_err(|_| GitFailure::new(GitError::Unavailable))?;
    plain_path(&temp).ok_or(GitFailure::unsupported())
}

/// `mkdtemp(<base>\geppio-git-read-XXXXXX)`: a new folder, created exclusively.
fn make_temporary(base: &str) -> R<String> {
    use std::hash::{BuildHasher as _, Hasher as _};
    for attempt in 0..16u32 {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u32(attempt);
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        let suffix: String = format!("{:016x}", hasher.finish())[..10].to_owned();
        let path = paths::join(base, &format!("{COPY_PREFIX}{suffix}"));
        match std::fs::create_dir(host(&path)?) {
            Ok(()) => {
                #[cfg(test)]
                LAST_TEMPORARY.with(|t| *t.borrow_mut() = Some(path.clone()));
                // The marker lets a later run recognise this folder as its own leftover.
                if write_new(&paths::join(&path, COPY_MARKER), COPY_MARKER_TEXT).is_err() {
                    let _ = std::fs::remove_dir_all(host(&path)?);
                    return Err(GitError::Unavailable.into());
                }
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(GitError::Unavailable.into()),
        }
    }
    Err(GitError::Unavailable.into())
}

/// The private copies' folder prefix, marker file and its exact content.
const COPY_PREFIX: &str = "geppio-git-read-";
const COPY_MARKER: &str = "geppio-git-copy";
const COPY_MARKER_TEXT: &[u8] = b"geppio-git-copy v1\n";
/// A leftover is only removed once it is this old (an operation of another running instance
/// lasts at most its deadline plus the write's bound).
const STALE_AGE: Duration = Duration::from_secs(120);

/// When this process started using Git (set by the window's session at startup): copies
/// created before it can only be leftovers of earlier runs.
static STARTED: std::sync::OnceLock<std::time::SystemTime> = std::sync::OnceLock::new();
static SWEPT: AtomicBool = AtomicBool::new(false);

/// Records the process start for [`sweep_stale`] (first call wins).
pub fn note_start() {
    STARTED.get_or_init(std::time::SystemTime::now);
}

/// Removes, once per process, the private copies earlier runs left in `base` (a crash or a
/// forced exit skips the cleanup).
fn sweep_once(base: &str) {
    if SWEPT.swap(true, Ordering::SeqCst) {
        return;
    }
    let started = *STARTED.get_or_init(std::time::SystemTime::now);
    sweep_stale(base, started, std::time::SystemTime::now());
}

/// The sweep: only direct `geppio-git-read-*` folders that are plain directories (never a
/// link or junction, which is not followed), carry this code's marker file with its exact
/// content, were created before `started` and were last written [`STALE_AGE`] before `now`.
/// Removal never follows links. Returns how many were removed.
fn sweep_stale(base: &str, started: std::time::SystemTime, now: std::time::SystemTime) -> usize {
    let Some(entries) = host(base).ok().and_then(|b| std::fs::read_dir(b).ok()) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|n| n.starts_with(COPY_PREFIX)) else {
            continue;
        };
        let path = paths::join(base, name);
        let Ok(target) = host(&path) else {
            continue;
        };
        let Ok(meta) = std::fs::symlink_metadata(&target) else {
            continue;
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            continue;
        }
        let old = |time: std::io::Result<std::time::SystemTime>, limit: std::time::SystemTime| {
            time.is_ok_and(|t| t < limit)
        };
        let fresh_limit = now.checked_sub(STALE_AGE).unwrap_or(std::time::UNIX_EPOCH);
        if !old(meta.created(), started) || !old(meta.modified(), fresh_limit) {
            continue;
        }
        let marker = paths::join(&path, COPY_MARKER);
        let plain = host(&marker)
            .ok()
            .and_then(|m| std::fs::symlink_metadata(m).ok())
            .is_some_and(|m| m.is_file() && !m.file_type().is_symlink() && m.len() < 64);
        let ours = plain
            && host(&marker)
                .ok()
                .and_then(|m| std::fs::read(m).ok())
                .is_some_and(|text| text == COPY_MARKER_TEXT);
        if ours && std::fs::remove_dir_all(&target).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// The operation's budgets: its deadline and the combined entry budget.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub timeout: Duration,
    pub nodes: usize,
}

impl Default for Limits {
    /// `GIT_LIMITS.timeout` and `GIT_LIMITS.nodes`.
    fn default() -> Self {
        Self {
            timeout: Duration::from_millis(TIMEOUT_MS),
            nodes: NODES,
        }
    }
}

/// The least operation time left for the index write to start: below it the write is
/// refused as a timeout rather than started and cut short.
pub const WRITE_BUDGET: Duration = Duration::from_secs(5);
/// The index write's own bound once started (not the operation's deadline).
pub const WRITE_BOUND: Duration = Duration::from_secs(30);

/// Whether `remaining` lets the index write start ([`WRITE_BUDGET`]).
pub fn write_budget(remaining: Duration) -> R<()> {
    if remaining < WRITE_BUDGET {
        return Err(GitError::Timeout.into());
    }
    Ok(())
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
    let owns = match request {
        Request::HistoryPage { snapshot, .. }
        | Request::HistoryCommit { snapshot, .. }
        | Request::HistoryCompare { snapshot, .. } => store.owns(root.id, snapshot),
        _ => true,
    };
    if history_op && !owns {
        return Err(GitFailure::stale());
    }
    if request == Request::History {
        store.history = None;
    }
    if request == Request::Status {
        store.status = None;
        store.authority = None;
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
        nodes: 0,
        limit: limits.nodes,
        timing: Timing::start(),
    };
    let mut checked_head = false;
    let mut publish: Publish = None;
    let result = body(store, request, &mut run, &mut checked_head, &mut publish);
    run.timing.mark(Phase::Unfinished);
    let result = result.map_err(|error| {
        if history_op && !checked_head {
            store.history = None;
            if request != Request::History
                && !matches!(error.kind, GitError::Timeout | GitError::Limit)
            {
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
        if let Some((head, apply)) = publish.take() {
            let git = paths::join(&root.path, ".git");
            let republished = (|| {
                if run.history_head(&git, None)?.witness != head.witness {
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
    match finish {
        Err(_) if run.write_started => Err(GitError::Uncertain.into()),
        Err(error) => Err(error),
        Ok(()) => result,
    }
}

type Publish = Option<(Head, Box<dyn FnOnce(&mut GitStore)>)>;

fn body(
    store: &mut GitStore,
    request: Request,
    run: &mut Run<'_>,
    checked_head: &mut bool,
    publish: &mut Publish,
) -> R<Reply> {
    let history_op = request.history();
    let path = run.folder()?;
    let git = paths::join(&path, ".git");
    if !exists(&git)? {
        let bare = ["HEAD", "objects", "config"]
            .iter()
            .map(|name| exists(&paths::join(&path, name)))
            .collect::<R<Vec<bool>>>()?;
        if bare.iter().all(|b| *b) {
            return Err(GitFailure::unsupported());
        }
        return Err(GitError::NotRepository.into());
    }
    let kind = lstat(&git)?.kind;
    if kind != Kind::Directory {
        return Err(GitFailure::unsupported());
    }
    inspect(&git, Expect::Directory)?;
    run.phase = GitReason::Metadata;
    // Parents are validated before any path-bearing child is probed.
    for name in ["info", "refs", "objects", "objects\\info"] {
        let child = join(&git, &name.replace('\\', "/"));
        if exists(&child)? {
            inspect(&child, Expect::Directory)?;
        }
    }
    for name in ["commondir", "gitdir", "shallow"] {
        if exists(&paths::join(&git, name))? {
            return Err(GitFailure::with(GitError::Unsupported, GitReason::Layout));
        }
    }
    for name in [
        "info/grafts",
        "objects/info/alternates",
        "objects/info/http-alternates",
        "refs/replace",
    ] {
        if exists(&join(&git, name))? {
            return Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata));
        }
    }
    let mutation = request.mutation();
    let selected = mutation.and_then(|(id, _)| {
        store
            .status
            .as_ref()
            .filter(|(r, _)| *r == run.root.id)
            .and_then(|(_, status)| status.changes.iter().find(|c| c.id == id).cloned())
    });
    let authority = store.authority.clone();
    if mutation.is_some() && (selected.is_none() || authority.is_none()) {
        return Err(GitFailure::stale());
    }
    let mut head: Option<Head> = None;
    if history_op {
        let read = run.history_head(&git, None)?;
        if let Some((_, state)) = &store.history
            && state.witness != read.witness
        {
            store.history = None;
            return Err(GitFailure::stale());
        }
        head = Some(read);
        *checked_head = true;
    }
    let metadata = if matches!(request, Request::Compare(_)) || history_op {
        String::new()
    } else {
        run.metadata_witness(&git, true)?
    };
    run.timing.mark(Phase::Witness);
    if let (Some(change), Some(authority)) = (&selected, &authority) {
        if metadata != authority.metadata
            || Some(&run.action_witness(&path, &change.name)?) != authority.files.get(&change.id)
        {
            return Err(GitFailure::stale());
        }
        let allowed = match mutation {
            Some((_, true)) => change.stage,
            _ => change.unstage,
        };
        if !allowed {
            return Err(GitFailure::unsupported());
        }
        if exists(&paths::join(&git, "index.lock"))? {
            return Err(GitError::Busy.into());
        }
    }
    if request == Request::Status {
        store.status = None;
        store.authority = None;
    }
    run.executable = git_process::resolve_executable()?;
    // The temporary folder may be an alias or lie inside the selected tree: never create
    // scratch files inside the grant.
    let scratch = scratch_base()?;
    if paths::inside(&path, &scratch) {
        return Err(GitFailure::unsupported());
    }
    sweep_once(&scratch);
    let temporary = make_temporary(&scratch)?;
    run.temporary = Some(temporary.clone());
    let shadow = paths::join(&temporary, "repository");
    make_dir(&shadow)?;
    let mut bytes = 0usize;
    let mut folders = Vec::new();
    let mut copied_index = None;
    for name in ["HEAD", "index", "packed-refs", "refs", "objects"] {
        let source = paths::join(&git, name);
        let target = paths::join(&shadow, name);
        if !exists(&source)? {
            if matches!(name, "HEAD" | "objects" | "refs") {
                return Err(GitFailure::unsupported());
            }
            continue;
        }
        let meta = lstat(&source)?;
        // The index is a plain file, and only `refs` and `objects` are folders.
        if name == "index" && meta.kind != Kind::File {
            return Err(GitFailure::with(GitError::Unsupported, GitReason::Index));
        }
        if meta.kind == Kind::Directory {
            if !matches!(name, "refs" | "objects") {
                return Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata));
            }
            // Filled once the configuration gave the format of the names inside.
            make_dir(&target)?;
            folders.push((name, source, target));
            continue;
        }
        bytes += meta.size as usize;
        if bytes > METADATA {
            return Err(GitFailure::limit());
        }
        let copied = bounded_read(&source, (meta.size as usize).min(METADATA))?;
        write_new(&target, &copied)?;
        run.timing.copied(meta.size);
        if name == "index" {
            // Git trusts the index time to detect racily clean entries: a newer copy could
            // hide a same-size edit, so the copy keeps the original time rounded down to the
            // second. The real index is untouched.
            let original = std::fs::symlink_metadata(host(&source)?)
                .and_then(|m| m.modified())
                .map_err(|_| GitFailure::new(GitError::Unavailable))?;
            let seconds = original
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let rounded = std::time::UNIX_EPOCH + Duration::from_secs(seconds);
            std::fs::OpenOptions::new()
                .write(true)
                .open(host(&target)?)
                .and_then(|f| f.set_modified(rounded))
                .map_err(|_| GitFailure::new(GitError::Unavailable))?;
            copied_index = Some(copied);
        }
        run.timing.mark(Phase::copy_of(name));
    }
    let info = paths::join(&shadow, "info");
    make_dir(&info)?;
    for name in ["exclude", "attributes"] {
        let source = join(&git, &format!("info/{name}"));
        if exists(&source)? {
            write_new(
                &paths::join(&info, name),
                &bounded_read(&source, 64 * 1024)?,
            )?;
        }
    }
    let source_config = paths::join(&temporary, "source-config");
    write_new(
        &source_config,
        &bounded_read(&paths::join(&git, "config"), 64 * 1024)?,
    )?;
    let worktree = if history_op {
        let empty = paths::join(&temporary, "empty-worktree");
        make_dir(&empty)?;
        empty
    } else {
        path.clone()
    };
    run.base = vec![
        format!("--git-dir={shadow}"),
        format!("--work-tree={worktree}"),
    ];
    let config = paths::join(&shadow, "config");
    write_new(&config, RepositoryConfig::base().render().as_bytes())?;
    run.timing.mark(Phase::Copy);
    // Even version and configuration parsing are bound to the private metadata, so the
    // temporary folder never discovers another repository above it. Both read only the base
    // configuration and the copied one as data: no object, index or reference.
    let version = run.invoke(&["--version"], OUTPUT, Io::default())?;
    if !supported_version(git_status::decode(&version)?) {
        return Err(GitError::Version.into());
    }
    run.phase = GitReason::Configuration;
    let records = run.invoke(
        &[
            "config",
            "--no-includes",
            "--null",
            "--file",
            &source_config,
            "--list",
        ],
        OUTPUT,
        Io::default(),
    )?;
    let checked = RepositoryConfig::parse(git_status::decode(&records)?)?;
    let format = checked.format();
    // Git reads the copied index only with the format's framing and trailer.
    let special = GitFailure::with(GitError::Unsupported, GitReason::Index);
    if let Some(copied) = &copied_index {
        index::framed(copied, format).map_err(|_| special)?;
    }
    let private = checked.render();
    #[cfg(test)]
    let private = PRIVATE_CONFIG
        .with(|c| c.borrow().clone())
        .unwrap_or(private);
    overwrite(&config, private.as_bytes())?;
    // The write runs only where the private copy's Git names the configured format.
    if mutation.is_some() {
        let shown = run.invoke(&["rev-parse", "--show-object-format"], 256, Io::default())?;
        if git_status::decode(&shown)?.trim_end() != format.value() {
            return Err(GitFailure::with(
                GitError::Unsupported,
                GitReason::Configuration,
            ));
        }
    }
    run.timing.mark(Phase::Setup);
    run.phase = GitReason::Metadata;
    for (name, source, target) in folders {
        run.walk(&git, &source, &target, 0, &mut bytes, format)?;
        run.timing.mark(Phase::copy_of(name));
    }
    // Defence in depth: the walk never copies `objects/info`, and the original's alternates
    // were refused above.
    for name in ["alternates", "http-alternates"] {
        if exists(&join(&shadow, &format!("objects/info/{name}")))? {
            return Err(GitFailure::unsupported());
        }
    }
    run.phase = GitReason::Index;
    let cap = listing::staged_cap(format);
    let entries = match run.invoke(&["ls-files", "--stage", "-z"], cap, Io::default()) {
        Err(e) if e.kind == GitError::Unavailable => {
            return Err(GitFailure::with(GitError::Unsupported, GitReason::Index));
        }
        other => other?,
    };
    let entries = git_status::decode(&entries)?;
    let rows: Vec<&str> = entries.split('\0').filter(|r| !r.is_empty()).collect();
    if rows.len() > run.limit {
        return Err(GitFailure::limit());
    }
    let mut tracked: Vec<(String, String, u8)> = Vec::with_capacity(rows.len());
    for row in rows {
        let (mode, name, stage) =
            listing::staged(row, format).ok_or_else(GitFailure::unsupported)?;
        tracked.push((mode.to_owned(), name.to_owned(), stage));
    }
    run.timing.mark(Phase::Setup);
    run.phase = GitReason::Metadata;
    // A status's branch, and the object it names, are checked before the walk and Git's
    // status run.
    let mut branch = None;
    if request == Request::Status {
        let head = git_status::text(&bounded_read(&paths::join(&shadow, "HEAD"), 4096)?)?;
        let (name, detached) = branch_of(&head, format)?;
        if !detached {
            branch_object(&shadow, &head, format)?;
        }
        branch = Some((name, detached));
    }
    if let Some(head) = head {
        // The private copy's names are of the format, so the equal original's are too.
        let private = run.history_head(&shadow, Some(format))?;
        if private.oid != head.oid || private.reference != head.reference {
            store.history = None;
            return Err(GitFailure::stale());
        }
        return history_read(store, request, run, head, publish, format);
    }
    run.phase = GitReason::WorktreeSpecial;
    let tree = run.working_tree(&path, &tracked)?;
    run.timing.mark(Phase::Walk);
    if let Some((branch, detached)) = branch {
        let mut changes = run.status(store, &tree)?;
        let index_path = paths::join(&shadow, "index");
        let ordinary = !exists(&index_path)?
            || bounded_read(&index_path, METADATA)
                .ok()
                .is_some_and(|bytes| index::ordinary(Some(&bytes), format).is_ok());
        let mut witnesses = HashMap::new();
        for change in &mut changes {
            run.check()?;
            let columns = [change.index, change.working];
            let eligible = ordinary
                && !change.conflict
                && change.previous.is_none()
                && columns
                    .iter()
                    .all(|c| matches!(c, ' ' | 'M' | 'A' | 'D' | '?'));
            if eligible {
                match run.action_witness(&path, &change.name) {
                    Ok(witness) => {
                        witnesses.insert(change.id, witness);
                        change.stage = change.untracked || change.working != ' ';
                        change.unstage = !change.untracked && change.index != ' ';
                    }
                    // A refusal here only withholds the action; a stale
                    // or expired operation fails at the checks that follow.
                    Err(_) => change.action_reason = Some(OUT_OF_BOUNDS),
                }
            } else {
                change.action_reason = Some(NOT_ORDINARY);
            }
        }
        if metadata != run.metadata_witness(&git, true)? {
            return Err(GitFailure::stale());
        }
        run.check()?;
        run.timing.mark(Phase::Verify);
        let status = GitStatus {
            name: paths::basename(&path).to_owned(),
            branch,
            detached,
            changes,
        };
        store.status = Some((run.root.id, status.clone()));
        store.authority = Some(Authority {
            metadata,
            files: witnesses,
        });
        return Ok(Reply::Status(status));
    }
    if let (Some((_, stage)), Some(change), Some(authority)) = (mutation, selected, authority) {
        return mutate(
            store, run, &path, &git, &shadow, &tree, &change, stage, &metadata, &authority, format,
        );
    }
    // Compare: HEAD → saved disk bytes.
    let Request::Compare(id) = request else {
        return Err(GitError::Invalid.into());
    };
    let change = store
        .status
        .as_ref()
        .filter(|(r, _)| *r == run.root.id)
        .and_then(|(_, s)| s.changes.iter().find(|c| c.id == id).cloned())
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
        original = run.blob(oid)?;
    }
    let working = join(&path, &change.name);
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

/// The private copy's branch (`HEAD` is `ref: <reference>`, checked by [`branch_of`]) names
/// an object of the format, by the rule of [`Run::history_head`]: its loose reference, less
/// its trailing LF, is a name of the format, and its `packed-refs` row parses with the
/// format. Anything else (another length, a symbolic branch, other text) refuses as metadata:
/// Git would read it as a broken branch and list every file as added. An unborn branch
/// passes.
fn branch_object(shadow: &str, head: &str, format: ObjectFormat) -> R<()> {
    let head = head.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let Some(reference) = head.strip_prefix("ref: ") else {
        return Ok(());
    };
    let loose = join(shadow, reference);
    let packed = paths::join(shadow, "packed-refs");
    let named = if exists(&loose)? && lstat(&loose)?.kind == Kind::File {
        let bytes = bounded_read(&loose, 256)?;
        let text = git_status::decode(&bytes)?;
        listing::names_object(text.strip_suffix('\n').unwrap_or(text), Some(format))
    } else if exists(&packed)? {
        let bytes = bounded_read(&packed, METADATA)?;
        let suffix = format!(" {reference}");
        String::from_utf8_lossy(&bytes)
            .split('\n')
            .filter(|row| row.ends_with(&suffix))
            .all(|row| {
                matches!(listing::packed_ref(row, Some(format)),
                    Ok(Some((_, named))) if named == reference)
            })
    } else {
        true
    };
    if !named {
        return Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata));
    }
    Ok(())
}

/// The index write, in a repository whose object format is `format`, every index read and
/// every object name of that format.
#[allow(clippy::too_many_arguments)]
fn mutate(
    store: &mut GitStore,
    run: &mut Run<'_>,
    path: &str,
    git: &str,
    shadow: &str,
    tree: &Worktree,
    change: &GitChange,
    stage: bool,
    metadata: &str,
    authority: &Authority,
    format: ObjectFormat,
) -> R<Reply> {
    let working = join(path, &change.name);
    let index_path = paths::join(git, "index");
    let fresh = run.status(store, tree)?;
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
    let shadow_index = paths::join(shadow, "index");
    let entries = if exists(&shadow_index)? {
        index::ordinary(Some(&bounded_read(&shadow_index, METADATA)?), format)
            .map_err(|e| e.or_reason(GitReason::Index))?
    } else {
        Vec::new()
    };
    let old = entries.iter().find(|e| e.name == change.name).cloned();
    if let Some(old) = &old {
        run.blob(&old.oid)?;
    }
    let mut target: Option<IndexEntry> = None;
    if stage && exists(&working)? {
        let input = bounded_read(&working, TEXT)?;
        let path_arg = format!("--path={}", change.name);
        let oid = run.invoke(
            &["-C", path, "hash-object", "-w", &path_arg, "--stdin"],
            256,
            Io {
                input: &input,
                ..Io::default()
            },
        )?;
        let oid = listing::printed(&oid, format)?;
        run.blob(&oid)?;
        target = Some(IndexEntry {
            name: change.name.clone(),
            mode: old
                .as_ref()
                .map_or_else(|| "100644".to_owned(), |o| o.mode.clone()),
            oid,
        });
    } else if !stage {
        let head = git_status::text(&bounded_read(&paths::join(shadow, "HEAD"), 4096)?)?;
        // The same checks as the status branch before the name joins a path.
        let (_, detached) = branch_of(&head, format)?;
        let head = head.trim();
        let reference = (!detached).then(|| head[5..].to_owned());
        let packed_path = paths::join(shadow, "packed-refs");
        let packed = if exists(&packed_path)? {
            git_status::decode(&bounded_read(&packed_path, METADATA)?)?.to_owned()
        } else {
            String::new()
        };
        let unborn = match &reference {
            Some(reference) => {
                !exists(&join(shadow, reference))?
                    && !packed
                        .split('\n')
                        .any(|line| line.ends_with(&format!(" {reference}")))
            }
            None => false,
        };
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
                run.blob(oid)?;
            }
        }
    }
    if let (Some(old), Some(target)) = (&old, &target)
        && old.mode != target.mode
    {
        return Err(GitFailure::unsupported());
    }
    let before_tree = listing::printed(&run.invoke(&["write-tree"], 256, Io::default())?, format)?;
    match &target {
        Some(t) => run.invoke(
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &t.mode,
                &t.oid,
                &t.name,
            ],
            OUTPUT,
            Io::default(),
        )?,
        None => run.invoke(
            &["update-index", "--force-remove", "--", &change.name],
            OUTPUT,
            Io::default(),
        )?,
    };
    let prospective = run.status(store, tree)?;
    if prospective.iter().any(|e| {
        (e.name == change.name || e.previous.as_deref() == Some(change.name.as_str()))
            && (e.previous.is_some() || e.conflict)
    }) {
        return Err(GitFailure::unsupported());
    }
    let after_tree = listing::printed(&run.invoke(&["write-tree"], 256, Io::default())?, format)?;
    overwrite(&join(shadow, "info/attributes"), b"* -diff\n")?;
    let patch = run.invoke(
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
    let objects = paths::join(git, "objects");
    run.validate_objects(&objects, format)
        .map_err(|e| e.or_reason(GitReason::Metadata))?;
    let fixed = run.metadata_witness(git, false)?;
    if run.metadata_witness(git, true)? != metadata
        || Some(&run.action_witness(path, &change.name)?) != authority.files.get(&change.id)
    {
        return Err(GitFailure::stale());
    }
    // The configuration is still the one the format was read from, and the real index parses
    // with the format into the entries the patch was made from.
    #[cfg(test)]
    for (name, bytes) in LATE_WRITES.with(std::cell::RefCell::take) {
        overwrite(&paths::join(git, name), &bytes)?;
    }
    let copied = paths::parent(shadow).map(|home| paths::join(home, "source-config"));
    let copied = bounded_read(&copied.ok_or(GitError::Invalid)?, 64 * 1024)?;
    if bounded_read(&paths::join(git, "config"), 64 * 1024)? != copied {
        return Err(GitFailure::stale());
    }
    let real = exists(&index_path)?
        .then(|| bounded_read(&index_path, METADATA))
        .transpose()?;
    let special = GitFailure::with(GitError::Unsupported, GitReason::Index);
    if index::ordinary(real.as_deref(), format).map_err(|_| special)? != entries {
        return Err(GitFailure::stale());
    }
    run.folder()?;
    // Too little time left: refuse before anything is written (the snapshot stays).
    write_budget(run.deadline.saturating_duration_since(Instant::now()))?;
    store.status = None;
    store.authority = None;
    run.invoke_write(
        &["apply", "--cached", "--binary", "--whitespace=nowarn"],
        Io {
            input: patch.as_bytes(),
            index: Some(&index_path),
            objects: Some(&objects),
            ignore_query: false,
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
    {
        return Err(GitError::Uncertain.into());
    }
    Ok(Reply::Mutated)
}

/// `GitHistoryStore.read`: a page, a commit's details or a historical comparison, from the
/// private copy, every object name of `format`; the retained state is published only after
/// the grant and HEAD hold.
fn history_read(
    store: &mut GitStore,
    request: Request,
    run: &mut Run<'_>,
    head: Head,
    publish: &mut Publish,
    format: ObjectFormat,
) -> R<Reply> {
    let root = run.root.id;
    let state = if request == Request::History {
        HistoryState {
            snapshot: store.issue(),
            witness: head.witness.clone(),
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
    if store
        .history
        .as_ref()
        .is_some_and(|(_, s)| s.witness != head.witness)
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
                witness: head.witness.clone(),
                cursor,
                next,
                commits,
                bytes,
                detail,
            };
            *publish = Some((
                head,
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
                head,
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
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA1: ObjectFormat = ObjectFormat::Sha1;
    const SHA256: ObjectFormat = ObjectFormat::Sha256;

    #[test]
    fn versions_branches_and_patches() {
        for (text, ok) in [
            ("git version 2.40.0.windows.1\n", true),
            ("git version 2.53.0.windows.2", true),
            ("git version 2.100.1", true),
            ("git version 2.39.5", false),
            ("git version 2.4.0", false),
            ("git version 3.0.0", false),
            ("git version 2.0100.0", false),
            ("git version 2.45", false),
        ] {
            assert_eq!(supported_version(text), ok, "{text}");
        }
        for format in [SHA1, SHA256] {
            assert_eq!(
                branch_of("ref: refs/heads/main\n", format).unwrap(),
                ("main".into(), false)
            );
            assert_eq!(
                branch_of("ref: refs/heads/feature/x\n", format).unwrap().0,
                "feature/x"
            );
            for bad in [
                "ref: refs/heads/a..b",
                "ref: refs/heads/a.lock",
                "ref: refs/heads/.x",
                "ref: refs/heads/a~1",
                "ref: refs/heads/",
                "ref: refs/tags/v1",
                "abc",
            ] {
                assert!(branch_of(bad, format).is_err(), "{bad}");
            }
        }
        // A detached object's name has the format's length.
        let detached = "8f283991ce48".to_owned() + &"a".repeat(28);
        assert_eq!(
            branch_of(&detached, SHA1).unwrap(),
            ("8f283991ce48".into(), true)
        );
        assert!(branch_of(&detached, SHA256).is_err());
        let detached = "8f283991ce48".to_owned() + &"a".repeat(52);
        assert_eq!(
            branch_of(&detached, SHA256).unwrap(),
            ("8f283991ce48".into(), true)
        );
        assert!(branch_of(&detached, SHA1).is_err());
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
    struct Fixture {
        base: String,
        repo: String,
        home: String,
        executable: String,
    }

    #[cfg(windows)]
    impl Fixture {
        fn new(tag: &str) -> Option<Self> {
            let executable = git_process::resolve_executable().ok()?;
            let temp = scratch_base().ok()?;
            let base = paths::join(
                &temp,
                &format!("geppio-git-test-{tag}-{}", std::process::id()),
            );
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir(&base).ok()?;
            let repo = paths::join(&base, "repo-teste");
            let home = paths::join(&base, "home");
            std::fs::create_dir(&repo).ok()?;
            std::fs::create_dir(&home).ok()?;
            Some(Self {
                base,
                repo,
                home,
                executable,
            })
        }

        /// Git on the real repository (fixture setup only), isolated like the host's runs.
        fn git(&self, args: &[&str], input: &[u8]) -> Vec<u8> {
            let mut full: Vec<String> = vec![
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
                OUTPUT,
                Duration::from_secs(30),
                Io {
                    input,
                    ..Io::default()
                },
            )
            .unwrap_or_else(|e| panic!("fixture git {args:?}: {e:?}"))
        }

        fn write(&self, name: &str, text: &str) {
            let path = join(&self.repo, name);
            if let Some(parent) = paths::parent(&path) {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, text).unwrap();
        }

        /// `repo-teste` of the captures: three commits, then one staged, one modified and
        /// one untracked file.
        fn repo_teste(&self) {
            self.repo_teste_in(SHA1);
        }

        /// [`Self::repo_teste`] in the object format `format`, named so that Git's default
        /// never decides it.
        fn repo_teste_in(&self, format: ObjectFormat) {
            let object_format = format!("--object-format={}", format.value());
            self.git(
                &["init", "--quiet", "--initial-branch=main", &object_format],
                b"",
            );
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
                    self.git(&["add", "--", name], b"");
                }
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

        fn root(&self) -> Root {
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
    fn status_of(store: &mut GitStore, root: &Root) -> GitStatus {
        match run(store, Request::Status, root, &AtomicBool::new(false)) {
            Ok(Reply::Status(status)) => status,
            other => panic!("status: {other:?}"),
        }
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
    /// programs it starts (the version, the configuration and index listings, one ignore check
    /// per level of the walk, the status) and the files its private copy took; a folder that is
    /// not a repository stops before it starts or copies anything.
    #[cfg(windows)]
    #[test]
    fn a_status_records_its_phases_and_the_programs_it_ran() {
        let Some(fixture) = Fixture::new("timing") else {
            return;
        };
        fixture.repo_teste();
        let root = fixture.root();
        let mut store = GitStore::new();
        status_of(&mut store, &root);
        let spent = store.take_timing();
        // Three setup runs, an ignore check per level of the walk (the root's entries, then
        // those of `src` and `docs`), the status.
        assert_eq!(spent.programs, 3 + 2 + 1, "{spent:?}");
        assert!(spent.files > 3 && spent.bytes > 0, "{spent:?}");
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
    fn history_of(store: &mut GitStore, root: &Root) -> R<Reply> {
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
                    .filter(|name| SHA256.pack_file(name) && name.ends_with(".pack"))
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
    /// refuses the operation as metadata: a loose object or a pack refuses status; a branch,
    /// its `packed-refs` row or a detached `HEAD` refuses status and history, and so does a
    /// branch that names its object otherwise (symbolically, in uppercase, with more text).
    /// GeppIO reads only `HEAD`'s branch, so a tag of the other length is left to Git, except
    /// a `packed-refs` row while the branch is packed too, which history parses whole: a loose
    /// tag passes; a `packed-refs` row passes a SHA-1 Git and stops a SHA-256 one (a failed
    /// run). With each one removed the repository reads again.
    #[cfg(windows)]
    #[test]
    fn a_name_of_the_other_format_refuses() {
        let refused = GitFailure::with(GitError::Unsupported, GitReason::Metadata);
        for (format, other) in [(SHA1, SHA256), (SHA256, SHA1)] {
            let Some(fixture) = Fixture::new(&format!("other-{}", format.value())) else {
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
            // A branch, a detached `HEAD` and a packed reference naming the other length, and
            // a branch naming its object otherwise.
            let history = |store: &mut GitStore| history_of(store, &root).map(|_| ());
            let branch = join(&git, "refs/heads/main");
            let named = std::fs::read_to_string(&branch).unwrap();
            let object = named.trim_end().to_owned();
            for odd in [
                format!("{foreign}\n"),
                "ref: refs/heads/outra\n".to_owned(),
                named.to_uppercase(),
                format!("{object} x\n"),
            ] {
                std::fs::write(&branch, &odd).unwrap();
                assert_eq!(status(&mut store), Err(refused), "{format:?} {odd:?}");
                assert_eq!(history(&mut store), Err(refused), "{format:?} {odd:?}");
            }
            std::fs::write(&branch, &named).unwrap();
            let head = join(&git, "HEAD");
            let symbolic = std::fs::read(&head).unwrap();
            std::fs::write(&head, format!("{foreign}\n")).unwrap();
            assert_eq!(status(&mut store), Err(refused), "{format:?}");
            assert_eq!(history(&mut store), Err(refused), "{format:?}");
            std::fs::write(&head, &symbolic).unwrap();
            std::fs::remove_file(&branch).unwrap();
            let packed = join(&git, "packed-refs");
            let header = "# pack-refs with: peeled fully-peeled sorted \n";
            std::fs::write(&packed, format!("{header}{foreign} refs/heads/main\n")).unwrap();
            assert_eq!(status(&mut store), Err(refused), "{format:?}");
            assert_eq!(history(&mut store), Err(refused), "{format:?}");
            // A tag of the other length: with the branch packed beside it, history parses
            // every row and refuses. Status checks only the branch's row and leaves the rest
            // to Git: a SHA-1 Git finds its branch without reading the 64-hex tag row, a
            // SHA-256 Git stops on the 40-hex row, which is a failed run (unavailable).
            let tagged = format!("{header}{object} refs/heads/main\n{foreign} refs/tags/v1\n");
            std::fs::write(&packed, tagged).unwrap();
            let by_git = match format {
                ObjectFormat::Sha1 => Ok(()),
                ObjectFormat::Sha256 => Err(GitFailure::new(GitError::Unavailable)),
            };
            assert_eq!(status(&mut store), by_git, "{format:?}");
            assert_eq!(history(&mut store), Err(refused), "{format:?}");
            // With the branch loose GeppIO reads no `packed-refs`, but Git's status and
            // history runs still do (to resolve names), with the same outcome.
            std::fs::write(&branch, &named).unwrap();
            assert_eq!(status(&mut store), by_git, "{format:?}");
            assert_eq!(history(&mut store), by_git, "{format:?}");
            std::fs::remove_file(&packed).unwrap();
            let tag = join(&git, "refs/tags/v1");
            std::fs::create_dir_all(paths::parent(&tag).unwrap()).unwrap();
            std::fs::write(&tag, format!("{foreign}\n")).unwrap();
            assert_eq!(status(&mut store), Ok(()), "{format:?}");
            assert_eq!(history(&mut store), Ok(()), "{format:?}");
            std::fs::remove_file(&tag).unwrap();
            assert_eq!(status(&mut store), Ok(()));
            assert_eq!(history(&mut store), Ok(()));
        }
    }

    /// A run of `root` that runs no Git, for the witnesses a test gives a forged snapshot.
    #[cfg(windows)]
    fn probe<'a>(root: &'a Root, cancel: &'a AtomicBool) -> Run<'a> {
        Run {
            root,
            cancel,
            deadline: Instant::now() + Duration::from_millis(TIMEOUT_MS),
            temporary: None,
            write_started: false,
            phase: GitReason::Layout,
            executable: String::new(),
            base: Vec::new(),
            nodes: 0,
            limit: NODES,
            timing: Timing::start(),
        }
    }

    /// The real Git's porcelain status of the fixture, its rows sorted.
    #[cfg(windows)]
    fn real_status(fixture: &Fixture) -> Vec<String> {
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
        fixture.git(
            &[
                "init",
                "--quiet",
                "--initial-branch=main",
                "--object-format=sha256",
            ],
            b"",
        );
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
    /// is copied, instead of letting Git misread it, and the index is the same, byte for byte.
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
                let spent = store.take_timing();
                assert_eq!(
                    (spent.of(Phase::Objects), spent.programs),
                    (0, 2),
                    "{spent:?}"
                );
                assert_eq!(history_of(&mut store, &root).map(|_| ()), Err(special));
                let spent = store.take_timing();
                assert_eq!(
                    (spent.of(Phase::Objects), spent.programs),
                    (0, 2),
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
                assert!(reached, "the write's last check was reached");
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
    /// runs, before the object folder is copied, with the configuration's message, and the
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
            assert!(run(&mut store, Request::Status, &root, &cancel).is_ok());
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
        assert!(LATE_WRITES.with(|c| c.borrow().is_empty()), "reached");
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

    /// In either format, a repository whose objects Git packed with its accelerators (a
    /// reverse index, a commit graph) still offers Stage, and the write refuses it as
    /// metadata (not as the working tree's), before anything is written.
    #[cfg(windows)]
    #[test]
    fn a_packed_repository_refuses_the_write_as_metadata() {
        for format in ObjectFormat::ALL {
            let Some(fixture) = Fixture::new(&format!("packed-{}", format.value())) else {
                return;
            };
            fixture.repo_teste_in(format);
            fixture.git(&["-c", "gc.auto=0", "repack", "-a", "-d", "--quiet"], b"");
            fixture.git(&["commit-graph", "write", "--reachable"], b"");
            let root = fixture.root();
            let mut store = GitStore::new();
            let cancel = AtomicBool::new(false);
            let index = join(&fixture.repo, ".git/index");
            let before = std::fs::read(&index).unwrap();
            let status = status_of(&mut store, &root);
            let main = status.changes.iter().find(|c| c.name == "src/main.ts");
            let main = main.unwrap();
            assert!(main.stage, "{main:?}");
            assert_eq!(
                run(&mut store, Request::Stage(main.id), &root, &cancel),
                Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata)),
                "{format:?}"
            );
            assert_eq!(std::fs::read(&index).unwrap(), before);
            assert!(!exists(&join(&fixture.repo, ".git/index.lock")).unwrap());
        }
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
        assert!(matches!(
            run(&mut store, Request::History, &root, &cancel),
            Ok(Reply::Page(_))
        ));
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
        // The configuration is refused before the object folder is copied.
        let spent = store.take_timing();
        assert_eq!(
            (spent.of(Phase::Objects), spent.programs),
            (0, 2),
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

    /// The index write starts only with enough of the operation left.
    #[test]
    fn the_write_needs_a_minimum_budget() {
        assert_eq!(
            write_budget(Duration::from_millis(4_999)),
            Err(GitError::Timeout.into())
        );
        assert_eq!(write_budget(Duration::ZERO), Err(GitError::Timeout.into()));
        assert_eq!(write_budget(WRITE_BUDGET), Ok(()));
        assert!(WRITE_BUDGET < Duration::from_millis(TIMEOUT_MS) && WRITE_BOUND > WRITE_BUDGET);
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

    /// Only this code's own leftovers are swept: a marked plain folder created before the
    /// process started; never an unmarked or wrongly marked folder, never through a link.
    #[cfg(windows)]
    #[test]
    fn stale_private_copies_are_swept_without_following_links() {
        let Some(fixture) = Fixture::new("sweep") else {
            return;
        };
        let base = paths::join(&fixture.base, "temp");
        std::fs::create_dir(&base).unwrap();
        let folder = |name: &str, marker: Option<&[u8]>| {
            let path = paths::join(&base, name);
            std::fs::create_dir(&path).unwrap();
            if let Some(text) = marker {
                std::fs::write(paths::join(&path, COPY_MARKER), text).unwrap();
            }
            path
        };
        let ours = folder("geppio-git-read-ours", Some(COPY_MARKER_TEXT));
        let unmarked = folder("geppio-git-read-unmarked", None);
        let forged = folder("geppio-git-read-forged", Some(b"not ours\n"));
        let other = folder("outro-ours", Some(COPY_MARKER_TEXT));
        // A junction named like a copy, to a marked folder elsewhere: never entered.
        let elsewhere = paths::join(&fixture.base, "elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(paths::join(&elsewhere, COPY_MARKER), COPY_MARKER_TEXT).unwrap();
        let junction = paths::join(&base, "geppio-git-read-link");
        let linked = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J", &junction, &elsewhere])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        let now = std::time::SystemTime::now();
        // Created after this process started: nothing is touched.
        assert_eq!(sweep_stale(&base, now - Duration::from_secs(3600), now), 0);
        // As seen by a later process, an hour on.
        let later = now + Duration::from_secs(3600);
        assert_eq!(sweep_stale(&base, later, later), 1);
        assert!(!exists(&ours).unwrap());
        for kept in [&unmarked, &forged, &other] {
            assert!(exists(kept).unwrap(), "{kept}");
        }
        if linked {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "rmdir", &junction])
                .status();
            assert!(exists(&paths::join(&elsewhere, COPY_MARKER)).unwrap());
        }
        // The copies the store makes carry the marker.
        let copy = make_temporary(&base).unwrap();
        assert_eq!(
            std::fs::read(paths::join(&copy, COPY_MARKER)).unwrap(),
            COPY_MARKER_TEXT
        );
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
        assert!(matches!(
            run(&mut store, Request::Compare(main), &root, &cancel),
            Ok(Reply::Comparison(_))
        ));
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
        assert!(matches!(
            run(
                &mut store,
                Request::HistoryCompare {
                    snapshot: page.snapshot,
                    commit,
                    file: detail.files[0].id
                },
                &root,
                &cancel
            ),
            Ok(Reply::Comparison(_))
        ));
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
}
