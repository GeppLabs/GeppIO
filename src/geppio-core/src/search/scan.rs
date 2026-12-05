//! The read-only project traversal and its two jobs: the
//! content search and the Quick Open inventory.
//!
//! The walk is generic over [`ScanFs`], which the host implements with the Explorer's
//! identity chains, the directory enumeration and a guarded,
//! bounded read. A [`Job`] is shared between the scanning thread and the window: the
//! window reads [`Job::page`] or [`Job::quick_page`], cancels and revokes; the walker checks
//! `running` (the deadline, the revocation and the status) before
//! every step.
//!
//! Traversal rules, in order: the depth limit is checked when a folder is
//! entered; the folder's chain is revalidated before its listing, after it and after its
//! children; `.git` in any case is never counted, excluded folder names only when the entry
//! is a directory; at most `children` non-excluded entries are read per folder (one more
//! counts as skipped and ends the listing), `entries` across the scan (then the scan stops
//! as partial once the folder is done). Names that are not safe, links, junctions, other
//! reparse points and anything that is neither a plain directory nor a plain file are
//! skipped and counted, never followed; so are entries whose inspection, chain or read
//! fails. A skipped entry makes the result partial.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use super::text::{Matcher, Occurrences};
use super::{Filters, Msg, SearchLimits, Status, charged, excluded_folder, reason};
use crate::explorer::names::{RawName, safe_name};
use crate::explorer::paths;
use crate::explorer::store::Expect;
use crate::json;

/// The length of a UUID id string, which the application charges for its
/// own opaque ids so that the byte budgets match.
pub const ID_CHARS: usize = 36;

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
    pub name: RawName,
    pub kind: EntryKind,
}

/// How a step ended early: [`Halt::Skip`] counts the entry as skipped (and fails the scan
/// at the root); [`Halt::Stop`] ends the scan (`ScanStopped`): a budget, the deadline, a
/// cancel or a revocation, whose status the job already holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    Skip,
    Stop,
}

/// The read control for one file: `check` before reading `size` more
/// bytes, `consume` after reading.
pub trait ReadControl {
    fn check(&mut self, size: u64) -> Result<(), Halt>;
    fn consume(&mut self, bytes: u64) -> Result<(), Halt>;
}

/// The host's read-only calls. Every failure is [`Halt::Skip`] unless the read control
/// stopped the scan.
pub trait ScanFs {
    /// An open directory enumeration; dropping it closes the directory.
    type Dir;
    /// What a read froze about a file (its identity, stamp, size and digest).
    type Witness;
    /// The identity chain, target first.
    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt>;
    fn open_dir(&mut self, path: &str) -> Result<Self::Dir, Halt>;
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<Entry, Halt>>;
    /// A bounded read of the file whose chain is `chain`, bracketed
    /// by identity checks, decoded as UTF-8 text (the BOM removed).
    fn read(
        &mut self,
        path: &str,
        chain: &str,
        control: &mut dyn ReadControl,
    ) -> Result<(String, Self::Witness), Halt>;
}

/// Milliseconds since the job started (`performance.now()` minus the start).
pub trait Clock: Send + Sync {
    fn elapsed_ms(&self) -> u64;
}

/// The monotonic clock.
pub struct SystemClock(std::time::Instant);

impl SystemClock {
    pub fn start() -> Self {
        Self(std::time::Instant::now())
    }
}

impl Clock for SystemClock {
    fn elapsed_ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }
}

/// The traversal's accounting (`ProjectJob`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub status: Status,
    pub reason: Option<Msg>,
    pub visited: usize,
    pub skipped: usize,
}

/// A job and what it found, shared by the scanning thread and the window.
pub struct Job<S> {
    pub id: u64,
    pub limits: SearchLimits,
    state: Mutex<(Progress, S)>,
    revoked: AtomicBool,
    clock: Box<dyn Clock>,
}

impl<S> Job<S> {
    fn new(id: u64, limits: SearchLimits, data: S, clock: Box<dyn Clock>) -> Self {
        Self {
            id,
            limits,
            state: Mutex::new((
                Progress {
                    status: Status::Running,
                    reason: None,
                    visited: 0,
                    skipped: 0,
                },
                data,
            )),
            revoked: AtomicBool::new(false),
            clock,
        }
    }

    /// The progress and the data, locked.
    pub fn lock(&self) -> MutexGuard<'_, (Progress, S)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `revoke()`: the job no longer belongs to the window; the walker stops at its next
    /// check and nothing it found may be used.
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::SeqCst);
    }

    /// `job.current()`.
    pub fn current(&self) -> bool {
        !self.revoked.load(Ordering::SeqCst)
    }

    /// `deadline(job)`: a running job past its deadline becomes partial.
    fn deadline(&self, progress: &mut Progress) {
        if progress.status == Status::Running && self.clock.elapsed_ms() >= self.limits.deadline_ms
        {
            progress.status = Status::Partial;
            progress.reason = Some(reason::TIME);
        }
    }

    /// `running(job)`.
    pub fn running(&self) -> Result<(), Halt> {
        let current = self.current();
        let mut state = self.lock();
        self.deadline(&mut state.0);
        if current && state.0.status == Status::Running {
            Ok(())
        } else {
            Err(Halt::Stop)
        }
    }

    /// `stop(job, reason)`: partial with `reason` (a job that was canceled meanwhile keeps
    /// its status).
    fn stop(&self, why: Msg) -> Halt {
        let mut state = self.lock();
        if state.0.status == Status::Running {
            state.0.status = Status::Partial;
            state.0.reason = Some(why);
        }
        Halt::Stop
    }

    fn skip(&self) {
        self.lock().0.skipped += 1;
    }

    /// The progress after the deadline check (`read` applies it).
    pub fn progress(&self) -> Progress {
        let mut state = self.lock();
        self.deadline(&mut state.0);
        state.0.clone()
    }
}

/// What a revoked job lets go of at once (its matches or its inventory).
pub trait Release {
    fn release(&mut self);
}

impl<S: Release> Job<S> {
    /// [`Job::revoke`] and the retained results dropped.
    pub fn revoke_all(&self) {
        self.revoke();
        self.lock().1.release();
    }
}

/// One window's scanner of a kind (one drain loop per store): the
/// current job and whether a scan task, the current one or a revoked one still returning,
/// runs. A new scan begins only after the previous task returned; dropping the slot (the
/// window closes) revokes the job.
pub struct Slot<S: Release> {
    job: Option<Arc<Job<S>>>,
    scanning: bool,
}

impl<S: Release> Default for Slot<S> {
    fn default() -> Self {
        Self {
            job: None,
            scanning: false,
        }
    }
}

impl<S: Release> Slot<S> {
    /// The current job.
    pub fn current(&self) -> Option<Arc<Job<S>>> {
        self.job.clone()
    }
    /// A scan task still runs (a new one must wait).
    pub fn scanning(&self) -> bool {
        self.scanning
    }
    /// Revokes and drops the current job (`release`); its task stops at its next check.
    pub fn revoke(&mut self) {
        if let Some(job) = self.job.take() {
            job.revoke_all();
        }
    }
    /// Takes `job` as the current one with its scan running; `false` (nothing changes) while
    /// a previous scan task still runs.
    pub fn begin(&mut self, job: Arc<Job<S>>) -> bool {
        if self.scanning {
            return false;
        }
        self.revoke();
        self.job = Some(job);
        self.scanning = true;
        true
    }
    /// The scan task returned.
    pub fn finished(&mut self) {
        self.scanning = false;
    }
}

impl<S: Release> Drop for Slot<S> {
    fn drop(&mut self) {
        self.revoke();
    }
}

/// One file the walk reached for a job kind.
pub trait Visit<F: ScanFs>: Sized {
    fn file(
        job: &Job<Self>,
        fs: &mut F,
        path: &str,
        chain: &str,
        relative: &str,
    ) -> Result<(), Halt>;
}

/// A folder being walked.
struct Folder<'a> {
    path: &'a str,
    chain: &'a str,
    depth: usize,
    /// The relative path with a trailing `/` (empty at the root).
    prefix: &'a str,
}

/// `drain()` for one job: walks the revalidated root (`directories.folder`) and sets the
/// final status. `root` is `None` when the root could not be revalidated.
pub fn run<F: ScanFs, S: Visit<F>>(fs: &mut F, job: &Job<S>, root: Option<(&str, &str)>) {
    let result = match root {
        Some((path, chain)) => job.running().and_then(|()| {
            walk(
                fs,
                job,
                &Folder {
                    path,
                    chain,
                    depth: 0,
                    prefix: "",
                },
            )
        }),
        None => Err(Halt::Skip),
    };
    match result {
        Ok(()) => {
            if job.running().is_ok() {
                let mut state = job.lock();
                if state.0.skipped > 0 {
                    state.0.status = Status::Partial;
                    state.0.reason = Some(reason::SKIPPED);
                } else {
                    state.0.status = Status::Complete;
                }
            }
        }
        Err(Halt::Stop) => {}
        Err(Halt::Skip) => {
            if job.current() {
                let mut state = job.lock();
                if state.0.status == Status::Running {
                    state.0.status = Status::Failed;
                    state.0.reason = Some(reason::ROOT);
                }
            }
        }
    }
}

/// `walk(job, folder)`.
fn walk<F: ScanFs, S: Visit<F>>(fs: &mut F, job: &Job<S>, folder: &Folder<'_>) -> Result<(), Halt> {
    job.running()?;
    if folder.depth >= job.limits.depth {
        job.skip();
        return Ok(());
    }
    let validate = |fs: &mut F| -> Result<(), Halt> {
        job.running()?;
        if fs.inspect(folder.path, Expect::Directory)? != folder.chain {
            return Err(Halt::Skip);
        }
        job.running()
    };
    validate(fs)?;
    let mut children = Vec::new();
    let mut entry_limit = false;
    {
        let mut dir = fs.open_dir(folder.path)?;
        job.running()?;
        while let Some(entry) = fs.next_entry(&mut dir) {
            job.running()?;
            let entry = entry?;
            let lower = entry.name.as_str().map(str::to_lowercase);
            if let Some(lower) = &lower
                && (lower == ".git" || entry.kind == EntryKind::Directory && excluded_folder(lower))
            {
                continue;
            }
            if children.len() >= job.limits.children {
                job.skip();
                break;
            }
            {
                let mut state = job.lock();
                if state.0.visited >= job.limits.entries {
                    entry_limit = true;
                    break;
                }
                state.0.visited += 1;
            }
            children.push(entry);
        }
    }
    validate(fs)?;
    for child in children {
        job.running()?;
        let name = match child.name.as_str() {
            Some(name) if safe_name(name) && child.kind != EntryKind::Other => name,
            _ => {
                job.skip();
                continue;
            }
        };
        let path = paths::join(folder.path, name);
        let relative = format!("{}{name}", folder.prefix);
        let step = enter(fs, job, folder, child.kind, &path, &relative);
        match step {
            Ok(()) => {}
            Err(Halt::Stop) => return Err(Halt::Stop),
            Err(Halt::Skip) => {
                job.running()?;
                job.skip();
            }
        }
    }
    validate(fs)?;
    if entry_limit {
        return Err(job.stop(reason::ENTRIES));
    }
    Ok(())
}

/// One admitted child: its chain (which must continue the folder's), then the folder's walk
/// or the job's file step.
fn enter<F: ScanFs, S: Visit<F>>(
    fs: &mut F,
    job: &Job<S>,
    folder: &Folder<'_>,
    kind: EntryKind,
    path: &str,
    relative: &str,
) -> Result<(), Halt> {
    let expect = if kind == EntryKind::Directory {
        Expect::Directory
    } else {
        Expect::File
    };
    let chain = fs.inspect(path, expect)?;
    job.running()?;
    if !chain.ends_with(&format!("/{}", folder.chain)) {
        return Err(Halt::Skip);
    }
    if kind == EntryKind::Directory {
        let prefix = format!("{relative}/");
        walk(
            fs,
            job,
            &Folder {
                path,
                chain: &chain,
                depth: folder.depth + 1,
                prefix: &prefix,
            },
        )
    } else {
        S::file(job, fs, path, &chain, relative)
    }
}

// ---- content search ------------------------------------------------------------------------

/// One match as the window sees it (`SearchMatch`): an opaque id, the relative file and the
/// position. Paths and witnesses stay in the job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    pub id: u64,
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub length: usize,
    pub snippet: String,
    pub highlight_start: usize,
    pub highlight_end: usize,
}

/// `Buffer.byteLength(JSON.stringify(match))`, the id charged as a UUID.
pub fn match_bytes(m: &SearchMatch) -> usize {
    format!(
        r#"{{"line":{},"column":{},"length":{},"snippet":{},"highlightStart":{},"highlightEnd":{},"id":"{}","file":{}}}"#,
        m.line,
        m.column,
        m.length,
        json::quote(&m.snippet),
        m.highlight_start,
        m.highlight_end,
        "0".repeat(ID_CHARS),
        json::quote(&m.file),
    )
    .len()
}

/// A matched file as the job keeps it: its path, frozen chain and witness (shared by its
/// matches; never shown).
pub type FileTarget<W> = Arc<(String, String, W)>;

/// A retained match with its serialized size and the file it came from.
pub struct Hit<W> {
    pub found: SearchMatch,
    pub bytes: usize,
    pub target: FileTarget<W>,
}

/// The search job's data.
pub struct SearchData<W> {
    pub query: String,
    pub match_case: bool,
    pub filters: Filters,
    matcher: Option<Matcher>,
    pub files: usize,
    pub bytes: u64,
    pub result_bytes: usize,
    pub hits: Vec<Hit<W>>,
    next_id: u64,
}

/// A content search job.
pub type SearchJob<W> = Job<SearchData<W>>;

impl<W> Release for SearchData<W> {
    fn release(&mut self) {
        self.hits = Vec::new();
    }
}

impl<W> Job<SearchData<W>> {
    /// `start`: a running job for a valid query and filters (`None` otherwise).
    pub fn search(
        id: u64,
        query: &str,
        match_case: bool,
        filters: Filters,
        limits: SearchLimits,
        clock: Box<dyn Clock>,
    ) -> Option<Self> {
        if !filters.valid() {
            return None;
        }
        let matcher = Matcher::new(query, match_case)?;
        Some(Self::new(
            id,
            limits,
            SearchData {
                query: query.to_owned(),
                match_case,
                filters,
                matcher: Some(matcher),
                files: 0,
                bytes: 0,
                result_bytes: 2,
                hits: Vec::new(),
                next_id: 0,
            },
            clock,
        ))
    }

    /// `cancel`: a running job becomes canceled and keeps its matches.
    pub fn cancel(&self) {
        let mut state = self.lock();
        self.deadline(&mut state.0);
        if state.0.status == Status::Running {
            state.0.status = Status::Canceled;
            state.0.reason = Some(reason::CANCELED);
        }
    }

    /// `page(job, offset)`: up to `chunk_matches` matches from `offset`, within
    /// `chunk_bytes` including the envelope.
    pub fn page(&self, offset: usize) -> Page {
        let mut state = self.lock();
        self.deadline(&mut state.0);
        let (progress, data) = &*state;
        let found = data.hits.len();
        let mut page = Page {
            status: progress.status,
            reason: progress.reason,
            visited: progress.visited,
            files: data.files,
            skipped: progress.skipped,
            bytes: data.bytes,
            found,
            items: Vec::new(),
            next: found,
            more: false,
        };
        let mut bytes = page.envelope_bytes();
        for hit in data
            .hits
            .iter()
            .skip(offset.min(found))
            .take(self.limits.chunk_matches)
        {
            let addition = hit.bytes + usize::from(!page.items.is_empty());
            if bytes + addition > self.limits.chunk_bytes {
                break;
            }
            bytes += addition;
            page.items.push(hit.found.clone());
        }
        page.next = offset.min(found) + page.items.len();
        page.more = page.next < found;
        page
    }

    /// The match `id` and its file's path, chain and witness.
    pub fn target(&self, id: u64) -> Option<(SearchMatch, FileTarget<W>)> {
        let state = self.lock();
        state
            .1
            .hits
            .iter()
            .find(|hit| hit.found.id == id)
            .map(|hit| (hit.found.clone(), hit.target.clone()))
    }
}

/// One page of matches (`SearchPage`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub status: Status,
    pub reason: Option<Msg>,
    pub visited: usize,
    pub files: usize,
    pub skipped: usize,
    pub bytes: u64,
    pub found: usize,
    pub items: Vec<SearchMatch>,
    pub next: usize,
    pub more: bool,
}

impl Page {
    /// `Buffer.byteLength(JSON.stringify({ ok: true, value: page }))` with no items, the job
    /// id charged as a UUID and the reason as its pt-BR text ([`charged`]).
    fn envelope_bytes(&self) -> usize {
        let reason = self
            .reason
            .map(|r| format!(r#","reason":{}"#, json::quote(charged(r))))
            .unwrap_or_default();
        format!(
            r#"{{"ok":true,"value":{{"job":"{}","status":"{}","visited":{},"files":{},"skipped":{},"bytes":{},"found":{},"items":[],"next":{},"more":false{reason}}}}}"#,
            "0".repeat(ID_CHARS),
            self.status.as_str(),
            self.visited,
            self.files,
            self.skipped,
            self.bytes,
            self.found,
            self.found,
        )
        .len()
    }
}

/// The search's read control: the file and scan budgets, charged as bytes arrive.
struct SearchControl<'a, W> {
    job: &'a SearchJob<W>,
}

impl<W> ReadControl for SearchControl<'_, W> {
    fn check(&mut self, size: u64) -> Result<(), Halt> {
        self.job.running()?;
        if size > self.job.limits.file_bytes {
            return Err(Halt::Skip);
        }
        let used = self.job.lock().1.bytes;
        if size > self.job.limits.source_bytes.saturating_sub(used) {
            return Err(self.job.stop(reason::READ_BUDGET));
        }
        Ok(())
    }
    fn consume(&mut self, bytes: u64) -> Result<(), Halt> {
        self.job.lock().1.bytes += bytes;
        self.job.running()
    }
}

impl<F: ScanFs> Visit<F> for SearchData<F::Witness> {
    fn file(
        job: &Job<Self>,
        fs: &mut F,
        path: &str,
        chain: &str,
        relative: &str,
    ) -> Result<(), Halt> {
        let (filters, matcher) = {
            let state = job.lock();
            (state.1.filters.clone(), state.1.matcher.clone())
        };
        if !filters.includes(relative) {
            return Ok(());
        }
        let Some(matcher) = matcher else {
            return Ok(());
        };
        let (text, witness) = fs.read(path, chain, &mut SearchControl { job })?;
        job.running()?;
        if fs.inspect(path, Expect::File)? != chain {
            return Err(Halt::Skip);
        }
        job.running()?;
        job.lock().1.files += 1;
        let target = Arc::new((path.to_owned(), chain.to_owned(), witness));
        for position in Occurrences::with(&text, matcher, job.limits.snippet) {
            job.running()?;
            let mut state = job.lock();
            let data = &mut state.1;
            data.next_id += 1;
            let found = SearchMatch {
                id: data.next_id,
                file: relative.to_owned(),
                line: position.line,
                column: position.column,
                length: position.length,
                snippet: position.snippet,
                highlight_start: position.highlight_start,
                highlight_end: position.highlight_end,
            };
            let bytes = match_bytes(&found);
            let addition = bytes + usize::from(!data.hits.is_empty());
            if data.hits.len() >= job.limits.matches
                || data.result_bytes + addition > job.limits.result_bytes
            {
                drop(state);
                return Err(job.stop(reason::RESULTS));
            }
            data.result_bytes += addition;
            data.hits.push(Hit {
                found,
                bytes,
                target: target.clone(),
            });
            if data.hits.len() == job.limits.matches || data.result_bytes == job.limits.result_bytes
            {
                drop(state);
                return Err(job.stop(reason::RESULTS));
            }
        }
        Ok(())
    }
}

// ---- Quick Open ------------------------------------------------------------------------------

/// One inventoried file: an opaque id, the relative name and its identity chain (never
/// shown).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickTarget {
    pub id: u64,
    pub file: String,
    pub chain: String,
}

/// The inventory's data.
pub struct QuickData {
    pub targets: Vec<QuickTarget>,
    pub metadata_bytes: usize,
    metadata_limit: usize,
    next_id: u64,
}

/// A Quick Open inventory job.
pub type QuickJob = Job<QuickData>;

impl Release for QuickData {
    fn release(&mut self) {
        self.targets = Vec::new();
    }
}

/// One ranked reply (`QuickOpenPage`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickPage {
    pub status: Status,
    pub visited: usize,
    pub skipped: usize,
    pub total: usize,
    pub items: Vec<(u64, String)>,
    pub truncated: bool,
}

impl Job<QuickData> {
    /// Starts an inventory with the traversal budgets and `metadata_limit` bytes.
    pub fn quick(
        id: u64,
        limits: SearchLimits,
        metadata_limit: usize,
        clock: Box<dyn Clock>,
    ) -> Self {
        Self::new(
            id,
            limits,
            QuickData {
                targets: Vec::new(),
                metadata_bytes: 2,
                metadata_limit,
                next_id: 0,
            },
            clock,
        )
    }

    /// The inventory ranked for `query`.
    pub fn quick_page(&self, query: &str) -> QuickPage {
        let mut state = self.lock();
        self.deadline(&mut state.0);
        let (progress, data) = &*state;
        let (items, truncated) = super::quick_open::rank(&data.targets, |t| &t.file, query);
        QuickPage {
            status: progress.status,
            visited: progress.visited,
            skipped: progress.skipped,
            total: data.targets.len(),
            items: items.into_iter().map(|t| (t.id, t.file.clone())).collect(),
            truncated,
        }
    }

    /// The inventoried file `id`.
    pub fn quick_target(&self, id: u64) -> Option<QuickTarget> {
        self.lock().1.targets.iter().find(|t| t.id == id).cloned()
    }

    /// The inventory is dropped with the job.
    pub fn revoke_inventory(&self) {
        self.revoke_all();
    }
}

/// `Buffer.byteLength(JSON.stringify(target))`, the id charged as a UUID.
pub fn target_bytes(file: &str, chain: &str) -> usize {
    format!(
        r#"{{"id":"{}","file":{},"chain":{}}}"#,
        "0".repeat(ID_CHARS),
        json::quote(file),
        json::quote(chain)
    )
    .len()
}

impl<F: ScanFs> Visit<F> for QuickData {
    fn file(job: &Job<Self>, _: &mut F, _: &str, chain: &str, relative: &str) -> Result<(), Halt> {
        job.running()?;
        let mut state = job.lock();
        let data = &mut state.1;
        // The whole retained entry is charged, its private identity witness included.
        let addition = target_bytes(relative, chain) + usize::from(!data.targets.is_empty());
        if data.metadata_bytes + addition > data.metadata_limit {
            drop(state);
            return Err(job.stop(reason::METADATA));
        }
        data.metadata_bytes += addition;
        data.next_id += 1;
        let id = data.next_id;
        data.targets.push(QuickTarget {
            id,
            file: relative.to_owned(),
            chain: chain.to_owned(),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicU64;

    use crate::search::SEARCH_LIMITS;

    /// An in-memory tree: folders list their entries in insertion order; every object has a
    /// stable identity, and a chain is the identities from the target up to the root.
    #[derive(Default)]
    struct Fake {
        /// path → (kind, identity, content)
        nodes: BTreeMap<String, (EntryKind, u64, Option<Vec<u8>>)>,
        order: Vec<String>,
        next: u64,
        /// Paths whose inspection fails (unavailable).
        broken: Vec<String>,
        /// A file whose identity changes after it is read (a replacement on disk).
        replaced_after_read: Option<String>,
        reads: Vec<String>,
    }

    const ROOT: &str = r"C:\p";

    impl Fake {
        fn new() -> Self {
            let mut fake = Self::default();
            fake.add(ROOT, EntryKind::Directory, None);
            fake
        }
        fn add(&mut self, path: &str, kind: EntryKind, content: Option<&[u8]>) {
            self.next += 1;
            self.nodes.insert(
                path.to_owned(),
                (kind, self.next, content.map(<[u8]>::to_vec)),
            );
            self.order.push(path.to_owned());
        }
        fn dir(&mut self, rel: &str) {
            self.add(&format!(r"{ROOT}\{rel}"), EntryKind::Directory, None);
        }
        fn file(&mut self, rel: &str, text: &str) {
            self.add(
                &format!(r"{ROOT}\{rel}"),
                EntryKind::File,
                Some(text.as_bytes()),
            );
        }
        fn link(&mut self, rel: &str) {
            self.add(&format!(r"{ROOT}\{rel}"), EntryKind::Other, None);
        }
        fn chain(&self, path: &str) -> String {
            let mut out = Vec::new();
            let mut current = path;
            loop {
                out.push(self.nodes[current].1.to_string());
                if current == ROOT {
                    break;
                }
                current = paths::parent(current).unwrap();
            }
            out.join("/")
        }
    }

    impl ScanFs for Fake {
        type Dir = std::vec::IntoIter<Entry>;
        type Witness = usize;
        fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
            if self.broken.iter().any(|b| b == path) {
                return Err(Halt::Skip);
            }
            let (kind, _, _) = self.nodes.get(path).ok_or(Halt::Skip)?;
            let ok = match expect {
                Expect::Directory => *kind == EntryKind::Directory,
                Expect::File => *kind == EntryKind::File,
            };
            if !ok {
                return Err(Halt::Skip);
            }
            Ok(self.chain(path))
        }
        fn open_dir(&mut self, path: &str) -> Result<Self::Dir, Halt> {
            let prefix = format!("{path}\\");
            let entries: Vec<Entry> = self
                .order
                .iter()
                .filter(|p| p.starts_with(&prefix) && !p[prefix.len()..].contains('\\'))
                .map(|p| Entry {
                    name: RawName::Text(p[prefix.len()..].to_owned()),
                    kind: self.nodes[p].0,
                })
                .collect();
            Ok(entries.into_iter())
        }
        fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<Entry, Halt>> {
            dir.next().map(Ok)
        }
        fn read(
            &mut self,
            path: &str,
            chain: &str,
            control: &mut dyn ReadControl,
        ) -> Result<(String, usize), Halt> {
            if self.chain(path) != chain {
                return Err(Halt::Skip);
            }
            let bytes = self.nodes[path].2.clone().ok_or(Halt::Skip)?;
            control.check(bytes.len() as u64)?;
            control.consume(bytes.len() as u64)?;
            self.reads.push(path.to_owned());
            if self.replaced_after_read.as_deref() == Some(path) {
                self.next += 1;
                self.nodes.get_mut(path).unwrap().1 = self.next;
            }
            let decoded = crate::document::codec::decode(&bytes).map_err(|_| Halt::Skip)?;
            Ok((decoded.text, bytes.len()))
        }
    }

    struct FakeClock(Arc<AtomicU64>);
    impl Clock for FakeClock {
        fn elapsed_ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn clock() -> (Box<dyn Clock>, Arc<AtomicU64>) {
        let time = Arc::new(AtomicU64::new(0));
        (Box::new(FakeClock(time.clone())), time)
    }

    fn search(fake: &mut Fake, query: &str, case: bool, limits: SearchLimits) -> SearchJob<usize> {
        search_with(fake, query, case, Filters::default(), limits)
    }

    fn search_with(
        fake: &mut Fake,
        query: &str,
        case: bool,
        filters: Filters,
        limits: SearchLimits,
    ) -> SearchJob<usize> {
        let job = Job::search(1, query, case, filters, limits, clock().0).expect("valid");
        let chain = fake.chain(ROOT);
        run(fake, &job, Some((ROOT, &chain)));
        job
    }

    /// The `projeto-busca` capture project.
    fn project() -> Fake {
        let mut f = Fake::new();
        f.dir("dist");
        f.file(r"dist\main.js", "var valor = 1\n");
        f.dir("docs");
        f.file(
            r"docs\guia.md",
            "# Guia\n\nAltere o valor em config.ts antes de rodar.\n",
        );
        f.file(
            "LEIA-ME.md",
            "# Projeto de busca\n\nO valor inicial fica em src/config.ts.\n",
        );
        f.dir("node_modules");
        f.dir(r"node_modules\pacote");
        f.file(
            r"node_modules\pacote\index.js",
            "module.exports = { valor: 0 }\n",
        );
        f.file("notas.txt", "Acentuação: Valor, valor e VALOR.\n");
        f.file("package.json", "{ \"name\": \"projeto-busca\" }\n");
        f.dir("src");
        f.file(
            r"src\config.ts",
            "export const valor = 1\nexport const VALOR_MAXIMO = 10\n",
        );
        f.file(
            r"src\main.ts",
            "import { valor } from './config'\n\nexport function main() {\n  return valor * 2\n}\n",
        );
        f.dir(r"src\util");
        f.file(
            r"src\util\formatar.ts",
            "export function formatar(valor: number) {\n  return `Valor: ${valor}`\n}\n",
        );
        f.file(r"src\util\manual.txt", "Manual sem o termo.\n");
        f
    }

    fn where_(job: &SearchJob<usize>) -> Vec<String> {
        job.page(0)
            .items
            .iter()
            .map(|m| format!("{} {}:{}", m.file, m.line, m.column))
            .collect()
    }

    #[test]
    fn the_capture_project_finds_twelve_matches_in_eight_files() {
        let mut fake = project();
        let job = search(&mut fake, "valor", false, SEARCH_LIMITS);
        let page = job.page(0);
        assert_eq!(page.status, Status::Complete);
        assert_eq!((page.found, page.files, page.skipped), (12, 8, 0));
        assert_eq!(page.reason, None);
        assert_eq!(
            where_(&job),
            [
                "docs/guia.md 3:10",
                "LEIA-ME.md 3:3",
                "notas.txt 1:13",
                "notas.txt 1:20",
                "notas.txt 1:28",
                "src/config.ts 1:14",
                "src/config.ts 2:14",
                "src/main.ts 1:10",
                "src/main.ts 4:10",
                "src/util/formatar.ts 1:26",
                "src/util/formatar.ts 2:11",
                "src/util/formatar.ts 2:20",
            ]
        );
        // Excluded folders are never read.
        assert!(
            fake.reads
                .iter()
                .all(|p| !p.contains("node_modules") && !p.contains("dist"))
        );
        // The case toggle changes the counts.
        let job = search(&mut project(), "valor", true, SEARCH_LIMITS);
        assert_eq!(job.page(0).found, 8);
    }

    #[test]
    fn filters_apply_before_reads() {
        let mut fake = project();
        let job = search_with(
            &mut fake,
            "valor",
            false,
            Filters::new("src/", "ts"),
            SEARCH_LIMITS,
        );
        let page = job.page(0);
        assert_eq!((page.found, page.files), (7, 3));
        assert!(
            fake.reads
                .iter()
                .all(|p| p.contains(r"\src\") && p.ends_with(".ts"))
        );
        assert!(
            Job::<SearchData<usize>>::search(
                1,
                "x",
                false,
                Filters::new("/abs", ""),
                SEARCH_LIMITS,
                clock().0
            )
            .is_none()
        );
        assert!(
            Job::<SearchData<usize>>::search(
                1,
                "",
                false,
                Filters::default(),
                SEARCH_LIMITS,
                clock().0
            )
            .is_none()
        );
    }

    #[test]
    fn git_excluded_folders_links_and_refused_names() {
        let mut f = Fake::new();
        f.dir(".GIT");
        f.file(r".GIT\config", "valor");
        f.file(".git", "valor");
        f.dir("Node_Modules");
        f.file(r"Node_Modules\a.js", "valor");
        // A file named like an excluded folder is searched.
        f.file("build", "valor");
        f.file(".env", "valor");
        f.link("junction");
        f.file("con.txt", "valor");
        let job = search(&mut f, "valor", false, SEARCH_LIMITS);
        let page = job.page(0);
        assert_eq!(where_(&job), ["build 1:1", ".env 1:1"]);
        // The link and the refused name are counted; `.git` and the excluded folder are not.
        assert_eq!((page.visited, page.skipped), (4, 2));
        assert_eq!(page.status, Status::Partial);
        assert_eq!(page.reason, Some(reason::SKIPPED));
    }

    #[test]
    fn traversal_budgets_and_reasons() {
        // Depth: a folder at the limit is skipped.
        let mut f = Fake::new();
        f.dir("a");
        f.dir(r"a\b");
        f.file(r"a\b\deep.txt", "valor");
        f.file(r"a\top.txt", "valor");
        let limits = SearchLimits {
            depth: 2,
            ..SEARCH_LIMITS
        };
        let page = search(&mut f, "valor", false, limits).page(0);
        assert_eq!(
            (page.found, page.skipped, page.status),
            (1, 1, Status::Partial)
        );

        // Children: one more non-excluded entry than allowed is skipped and ends the listing.
        let mut f = Fake::new();
        for i in 0..5 {
            f.file(&format!("f{i}.txt"), "valor");
        }
        let limits = SearchLimits {
            children: 3,
            ..SEARCH_LIMITS
        };
        let page = search(&mut f, "valor", false, limits).page(0);
        assert_eq!((page.found, page.visited, page.skipped), (3, 3, 1));
        assert_eq!(page.reason, Some(reason::SKIPPED));

        // Entries: the scan stops once the folder is done.
        let limits = SearchLimits {
            entries: 2,
            ..SEARCH_LIMITS
        };
        let mut f = Fake::new();
        for i in 0..5 {
            f.file(&format!("f{i}.txt"), "valor");
        }
        let page = search(&mut f, "valor", false, limits).page(0);
        assert_eq!(
            (page.found, page.visited, page.status),
            (2, 2, Status::Partial)
        );
        assert_eq!(page.reason, Some(reason::ENTRIES));

        // Per-file bytes: an oversized file is skipped.
        let limits = SearchLimits {
            file_bytes: 4,
            ..SEARCH_LIMITS
        };
        let mut f = Fake::new();
        f.file("big.txt", "valor valor");
        f.file("ok.txt", "val");
        let page = search(&mut f, "val", false, limits).page(0);
        assert_eq!((page.found, page.skipped, page.files), (1, 1, 1));

        // Scan bytes: the budget stops the scan.
        let limits = SearchLimits {
            source_bytes: 8,
            ..SEARCH_LIMITS
        };
        let mut f = Fake::new();
        f.file("a.txt", "valor");
        f.file("b.txt", "valor");
        let page = search(&mut f, "valor", false, limits).page(0);
        assert_eq!(
            (page.found, page.bytes, page.status),
            (1, 5, Status::Partial)
        );
        assert_eq!(page.reason, Some(reason::READ_BUDGET));

        // Matches: reaching the limit stops at once.
        let limits = SearchLimits {
            matches: 3,
            ..SEARCH_LIMITS
        };
        let mut f = Fake::new();
        f.file("a.txt", "valor valor valor valor");
        let page = search(&mut f, "valor", false, limits).page(0);
        assert_eq!((page.found, page.status), (3, Status::Partial));
        assert_eq!(page.reason, Some(reason::RESULTS));

        // Unsupported text (binary, invalid UTF-8) is skipped.
        let mut f = Fake::new();
        f.add(r"C:\p\bin.dat", EntryKind::File, Some(b"valor\0"));
        f.add(r"C:\p\latin.txt", EntryKind::File, Some(b"valor \xe9"));
        let page = search(&mut f, "valor", false, SEARCH_LIMITS).page(0);
        assert_eq!((page.found, page.skipped, page.files), (0, 2, 0));
    }

    #[test]
    fn serialized_result_budget() {
        let mut f = Fake::new();
        f.file("a.txt", "valor\nvalor\nvalor");
        let one = SearchMatch {
            id: 1,
            file: "a.txt".into(),
            line: 1,
            column: 1,
            length: 5,
            snippet: "valor".into(),
            highlight_start: 0,
            highlight_end: 5,
        };
        let bytes = match_bytes(&one);
        assert_eq!(
            bytes,
            r#"{"line":1,"column":1,"length":5,"snippet":"valor","highlightStart":0,"highlightEnd":5,"id":"00000000-0000-0000-0000-000000000000","file":"a.txt"}"#.len()
        );
        // Room for two matches plus the brackets and one comma.
        let limits = SearchLimits {
            result_bytes: 2 + 2 * bytes + 1,
            ..SEARCH_LIMITS
        };
        let page = search(&mut f, "valor", false, limits).page(0);
        assert_eq!((page.found, page.reason), (2, Some(reason::RESULTS)));
    }

    #[test]
    fn pages_hold_at_most_the_chunk_budgets() {
        let mut f = Fake::new();
        f.file("a.txt", &"valor\n".repeat(250));
        let job = search(&mut f, "valor", false, SEARCH_LIMITS);
        let first = job.page(0);
        assert_eq!(
            (first.found, first.items.len(), first.next, first.more),
            (250, 100, 100, true)
        );
        let last = job.page(200);
        assert_eq!((last.items.len(), last.next, last.more), (50, 250, false));
        assert_eq!(last.items[0].line, 201);
        let limits = SearchLimits {
            chunk_bytes: 1200,
            ..SEARCH_LIMITS
        };
        let mut f = Fake::new();
        f.file("a.txt", &"valor\n".repeat(20));
        let page = search(&mut f, "valor", false, limits).page(0);
        assert!(page.items.len() < 20 && !page.items.is_empty());
        assert!(page.more);
    }

    #[test]
    fn deadline_cancel_and_revocation() {
        let mut f = project();
        let (clock, time) = clock();
        let job: SearchJob<usize> =
            Job::search(1, "valor", false, Filters::default(), SEARCH_LIMITS, clock).unwrap();
        time.store(30_000, Ordering::SeqCst);
        let chain = f.chain(ROOT);
        run(&mut f, &job, Some((ROOT, &chain)));
        let page = job.page(0);
        assert_eq!(
            (page.status, page.reason, page.found),
            (Status::Partial, Some(reason::TIME), 0)
        );

        // Cancel keeps what was found; a canceled job stays canceled.
        let job = search(&mut project(), "valor", false, SEARCH_LIMITS);
        job.cancel();
        assert_eq!(job.page(0).status, Status::Complete);
        let (clock, _) = super::tests::clock();
        let job: SearchJob<usize> =
            Job::search(2, "valor", false, Filters::default(), SEARCH_LIMITS, clock).unwrap();
        job.cancel();
        let mut f = project();
        let chain = f.chain(ROOT);
        run(&mut f, &job, Some((ROOT, &chain)));
        let page = job.page(0);
        assert_eq!(
            (page.status, page.reason),
            (Status::Canceled, Some(reason::CANCELED))
        );
        assert!(f.reads.is_empty());

        // A revoked job stops at its next check and keeps running status (expired).
        let (clock, _) = super::tests::clock();
        let job: SearchJob<usize> =
            Job::search(3, "valor", false, Filters::default(), SEARCH_LIMITS, clock).unwrap();
        job.revoke();
        let mut f = project();
        let chain = f.chain(ROOT);
        run(&mut f, &job, Some((ROOT, &chain)));
        assert!(!job.current());
        assert!(f.reads.is_empty());
        assert_eq!(job.page(0).found, 0);
    }

    #[test]
    fn a_root_that_fails_validation_fails_the_scan() {
        let mut f = project();
        let job = Job::search(
            1,
            "valor",
            false,
            Filters::default(),
            SEARCH_LIMITS,
            clock().0,
        )
        .unwrap();
        run(&mut f, &job, None);
        assert_eq!(job.progress().status, Status::Failed);
        assert_eq!(job.progress().reason, Some(reason::ROOT));
        // A root whose chain changed fails too.
        let job: SearchJob<usize> = Job::search(
            2,
            "valor",
            false,
            Filters::default(),
            SEARCH_LIMITS,
            clock().0,
        )
        .unwrap();
        run(&mut f, &job, Some((ROOT, "0")));
        assert_eq!(job.progress().status, Status::Failed);
        // A subfolder that fails is skipped.
        let mut f = project();
        f.broken.push(r"C:\p\src".into());
        let job = search(&mut f, "valor", false, SEARCH_LIMITS);
        let page = job.page(0);
        assert_eq!(
            (page.found, page.skipped, page.status),
            (5, 1, Status::Partial)
        );
    }

    #[test]
    fn a_file_replaced_during_its_read_is_skipped() {
        let mut f = project();
        f.replaced_after_read = Some(r"C:\p\notas.txt".into());
        let job = search(&mut f, "valor", false, SEARCH_LIMITS);
        let page = job.page(0);
        assert_eq!((page.found, page.skipped), (9, 1));
        assert!(where_(&job).iter().all(|w| !w.starts_with("notas.txt")));
        // The witness of a kept match names its file.
        let first = job.page(0).items[0].clone();
        let (found, target) = job.target(first.id).unwrap();
        assert_eq!(found, first);
        assert_eq!(target.0, r"C:\p\docs\guia.md");
        assert!(job.target(9999).is_none());
    }

    #[test]
    fn one_scanner_per_slot_and_revocation_when_it_goes() {
        let mut slot: Slot<SearchData<usize>> = Slot::default();
        let first = Arc::new(
            Job::search(
                1,
                "valor",
                false,
                Filters::default(),
                SEARCH_LIMITS,
                clock().0,
            )
            .unwrap(),
        );
        assert!(slot.begin(first.clone()));
        assert!(slot.scanning());
        // A second scan waits for the first task to return, even once the first is revoked.
        let second = Arc::new(
            Job::search(
                2,
                "valor",
                false,
                Filters::default(),
                SEARCH_LIMITS,
                clock().0,
            )
            .unwrap(),
        );
        slot.revoke();
        assert!(!first.current());
        assert!(slot.current().is_none());
        assert!(!slot.begin(second.clone()));
        assert!(slot.current().is_none());
        slot.finished();
        assert!(slot.begin(second.clone()));
        assert_eq!(slot.current().map(|j| j.id), Some(2));
        // A revoked search lets go of its matches; the window closing revokes the job.
        let mut fake = project();
        let chain = fake.chain(ROOT);
        run(&mut fake, &second, Some((ROOT, &chain)));
        assert_eq!(second.page(0).found, 12);
        drop(slot);
        assert!(!second.current());
        assert_eq!(second.page(0).found, 0);
        // The same for an inventory.
        let mut slot: Slot<QuickData> = Slot::default();
        let inventory = Arc::new(Job::quick(3, SEARCH_LIMITS, 1024 * 1024, clock().0));
        assert!(slot.begin(inventory.clone()));
        let mut fake = project();
        run(&mut fake, &inventory, Some((ROOT, &chain)));
        assert_eq!(inventory.quick_page("ma").total, 8);
        drop(slot);
        assert!(!inventory.current());
        assert_eq!(inventory.quick_page("ma").total, 0);
    }

    #[test]
    fn the_inventory_never_reads_and_charges_its_witnesses() {
        let mut f = project();
        let job = Job::quick(1, SEARCH_LIMITS, 1024 * 1024, clock().0);
        let chain = f.chain(ROOT);
        run(&mut f, &job, Some((ROOT, &chain)));
        assert!(f.reads.is_empty());
        let page = job.quick_page("ma");
        assert_eq!(page.status, Status::Complete);
        assert_eq!(page.total, 8);
        let names: Vec<&str> = page.items.iter().map(|(_, f)| f.as_str()).collect();
        assert_eq!(
            names,
            ["src/main.ts", "src/util/manual.txt", "src/util/formatar.ts"]
        );
        let id = page.items[0].0;
        assert_eq!(job.quick_target(id).unwrap().file, "src/main.ts");
        // The metadata budget stops the inventory.
        let mut f = project();
        let small = 2 + target_bytes("docs/guia.md", &f.chain(r"C:\p\docs\guia.md")) + 1;
        let job = Job::quick(2, SEARCH_LIMITS, small, clock().0);
        let chain = f.chain(ROOT);
        run(&mut f, &job, Some((ROOT, &chain)));
        let page = job.quick_page("a");
        assert_eq!((page.status, page.total), (Status::Partial, 1));
        assert_eq!(job.progress().reason, Some(reason::METADATA));
        job.revoke_inventory();
        assert_eq!(job.quick_page("a").total, 0);
    }
}
