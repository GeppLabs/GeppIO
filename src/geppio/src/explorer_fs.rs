//! The Explorer's operating-system side: the [`ExplorerBridge`] that serves an
//! [`ExplorerSession`] from the [`DirectoryStore`] grant, the three writes ([`write`]), the
//! remembered-project flows (open, close, configure, forget, restore and the window close)
//! and the one operation the host runs off the UI thread at a time ([`run`]).
//!
//! Reading: `lstat` is one open of the object as itself with no access right, whose kind,
//! links and identity come from that handle (`crate::host_fs`), `realpath` is `canonicalize`,
//! and listing is `read_dir`.
//! Writing: an empty file by exclusive creation
//! (`create_new`), a folder by non-recursive `create_dir`, and a file rename by
//! [`geppio_platform::rename_no_replace`]; each one inside the selected folder, after the
//! grant revalidated the folder's (and the renamed file's) identity chain, and verified
//! afterwards. Nothing is deleted, and an unverified outcome is reported, never rolled back.
//! Paths stay in the store; the session and the UI only see names and ids.
//!
//! Every host call receives the verbatim spelling of the drive path the core validated
//! ([`crate::host_fs`]).
use std::path::PathBuf;
use std::sync::Arc;

use geppio_core::document::DocumentError;
use geppio_core::document::groups::TabArrangement;
use geppio_core::explorer::store;
use geppio_core::explorer::write;
use geppio_core::explorer::{
    DirectoryStore, ExplorerBridge, ExplorerError, ExplorerNode, ExplorerSession, Listed, Mutation,
    NodeId, NodeKind, Receipt, WriteRefusal,
};
use geppio_core::host::Expect;
use geppio_core::workspace::{
    self, Missing, OpenTabs, Project, WorkspaceRecord, WorkspaceStatus, restored_layout,
};
use geppio_fs::name as names;
use geppio_fs::path::native as paths;
use geppio_platform::RenameOutcome;

use crate::document_fs::Opened;
use crate::explorer_listing::Listing;
use crate::host_fs::{
    HostFs, frozen_identity, identity_text, overlaps_protected, protected_spellings, verbatim,
};
use crate::i18n::Msg;
use crate::workspace_fs::Memory;

/// The remembered project, shared by the Explorer's operations and the coalesced remember
/// (`WorkspaceRecovery`'s queue): whoever holds the lock writes; the UI thread never takes it.
pub type SharedMemory = std::sync::Arc<std::sync::Mutex<Memory>>;

/// Locks the memory (a panic in an earlier holder leaves the state as it was).
pub(crate) fn lock(memory: &SharedMemory) -> std::sync::MutexGuard<'_, Memory> {
    memory
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The [`ExplorerBridge`] over the grant. `select` takes the path the picker
/// returned, so the session's own select flow (error reset, root, first listing) runs here.
/// Listings go in the operation's pages and obey its stop ([`Listing`]).
struct HostBridge<'a> {
    store: &'a mut DirectoryStore,
    fs: HostFs,
    listing: &'a Listing,
    pick: Option<Result<String, ExplorerError>>,
    protected: &'a [String],
    /// The open documents' paths, lowercased (`workspace.hasFileBinding`).
    bound: &'a [String],
    /// The remembered project files that no document holds, lowercased (the rest of
    /// `hasFileBinding`): no write may touch them.
    remembered: &'a [String],
    /// A confirmed rename of a bound file: its old and new drive paths.
    moved: Option<(String, String)>,
}

impl ExplorerBridge for HostBridge<'_> {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        let Some(pick) = self.pick.take() else {
            return Ok(None);
        };
        let path = pick?;
        // `WorkspaceOwner.validateSeparateStorage`: a plain error, which the Explorer shows
        // as its generic "could not read" message. Without any known profile folder the
        // check cannot hold, so every project is refused (fail closed).
        if self.protected.is_empty() || overlaps_protected(&path, self.protected) {
            return Err(ExplorerError::Unavailable);
        }
        self.store.select(&path, &mut self.fs).map(Some)
    }
    fn list(&mut self, root: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        self.listing.list(self.store, root, id)
    }
    fn release(&mut self, root: NodeId) -> Result<(), ExplorerError> {
        self.store.release(root)
    }
    fn mutate(&mut self, operation: Mutation, root: NodeId, node: NodeId, name: &str) -> Receipt {
        write(
            self.store,
            operation,
            root,
            node,
            name,
            (self.bound, self.remembered, self.listing),
            &mut self.moved,
        )
    }
}

/// An [`ExplorerBridge`] for the operations that need no disk access (collapsing, expanding a folder
/// that is already listed, releasing the grant): listing and picking are refused as busy
/// and never happen.
pub struct MemoryBridge<'a>(pub &'a mut DirectoryStore);

impl ExplorerBridge for MemoryBridge<'_> {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        Ok(None)
    }
    fn list(&mut self, _: NodeId, _: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        Err(ExplorerError::Busy)
    }
    fn release(&mut self, root: NodeId) -> Result<(), ExplorerError> {
        self.0.release(root)
    }
}

/// What travels with an operation: the navigation grant and the remembered project. Exactly
/// one operation holds them at a time (a coalesced remember only locks the memory).
pub struct Held {
    pub store: DirectoryStore,
    pub memory: SharedMemory,
}

/// One Explorer or project operation that may touch the disk.
#[derive(Clone, Debug)]
pub enum Op {
    /// Read the remembered project once (startup): status only, nothing opens.
    Load,
    /// Open the folder the picker returned (or the refusal of its path), then remember it.
    Select(Result<String, ExplorerError>),
    /// Expand a folder that still needs its listing.
    Toggle(NodeId, NodeKind),
    /// List the root and the expanded folders again.
    Refresh,
    /// "Fechar pasta" / "Fechar projeto": remember the project, then drop the grant.
    Release,
    /// One write from the name form.
    Mutate {
        operation: Mutation,
        node: NodeId,
        parent: Option<NodeId>,
        name: String,
        /// The open documents' paths, lowercased: a bound destination or parent refuses; a
        /// bound source is renamed and the document follows it (the rename binding).
        bound: Vec<String>,
    },
    /// "Lembrar projeto e abas salvas".
    Configure(bool),
    /// "Esquecer recuperação local".
    Forget,
    /// "Restaurar projeto anterior", before the consent: the remembered root must be the
    /// same folder and no document may be open.
    RestoreCheck,
    /// After the consent: the root is checked again and selected, and every remembered file
    /// is resolved under it and read through the grant.
    RestoreCommit(Project),
    /// After the changed files' decisions: the kept files are checked once more and the
    /// restoration is committed.
    RestoreFinish(Box<Restoring>),
    /// The window is closing with a project open: remember it with the drafts resolved.
    Persist,
    /// Open a listed file in the editor through the grant (`explorer:open`): its path is
    /// revalidated, the file is read as a document and the grant is checked once more.
    OpenFile(NodeId),
}

/// A file the Explorer read for the editor: the document and its names below the root, or
/// the refusal (a document error, or the Explorer's own message).
pub type FileOpen = Result<(Opened, Vec<String>), (Option<DocumentError>, Msg)>;

/// The consent the restore asks for: the folder's name and exact path, the remembered
/// drafts, and the project witness the commit checks again.
#[derive(Clone, Debug)]
pub struct Offer {
    pub name: String,
    pub path: String,
    pub unsaved: usize,
    pub project: Project,
}

/// One remembered file a restoration opened through the grant: its index in the record, the
/// document read, its names below the root and whether its bytes differ from the remembered
/// fingerprint (the user decides).
#[derive(Clone, Debug)]
pub struct Reopened {
    pub index: usize,
    pub opened: crate::document_fs::Opened,
    pub names: Vec<String>,
    pub changed: bool,
}

/// A restoration between its reads and its decisions: the record it restores, the files it
/// opened (in remembered order) and the indices it could not open.
#[derive(Clone, Debug)]
pub struct Restoring {
    pub record: WorkspaceRecord,
    pub files: Vec<Reopened>,
    pub missing: std::collections::BTreeSet<usize>,
}

/// A committed restoration: the files that open (in remembered order, with whether their
/// remembered view applies: unchanged and clean), the arrangement over their indices and the
/// file to activate.
#[derive(Clone, Debug)]
pub struct Restored {
    pub record: WorkspaceRecord,
    pub files: Vec<(Reopened, bool)>,
    pub arrangement: Option<TabArrangement<usize>>,
    pub active: Option<usize>,
}

/// What a finished operation hands back to the UI thread: the session as the operation
/// left it, the grant and the memory, whether the open root holds a `.git` entry (`None`
/// when the operation did not look), and a restore's consent request.
pub struct Outcome {
    pub session: ExplorerSession,
    pub held: Held,
    /// The remembered project as the operation left it (read under the lock).
    pub status: WorkspaceStatus,
    /// The window close's save: whether the project was remembered.
    pub persisted: Option<bool>,
    /// A restoration's reads (before the decisions).
    pub restoring: Option<Restoring>,
    /// A committed restoration.
    pub restored: Option<Restored>,
    pub git: Option<bool>,
    pub offer: Option<Offer>,
    /// An [`Op::OpenFile`]'s node and result.
    pub opened: Option<(NodeId, FileOpen)>,
    /// A confirmed rename of an open document's file: its old drive path and the file read
    /// again at the new name.
    pub renamed: Option<(
        String,
        Result<crate::document_fs::Evidence, geppio_core::document::DocumentError>,
    )>,
    /// A write that was not refused, confirmed or not: the files it changed
    /// ([`crate::git_queue::written_names`]).
    pub written: Option<Vec<String>>,
}

/// Whether the selected root holds a `.git` entry (file, folder or link), looked up
/// through the revalidated root path; the listing itself never inspects `.git`.
fn root_has_git(store: &DirectoryStore, root: NodeId) -> Option<bool> {
    let folder = store.folder(root, &mut HostFs).ok()?;
    let git = paths::join(&folder, ".git");
    Some(std::fs::symlink_metadata(verbatim(&git).ok()?).is_ok())
}

/// `WorkspaceOwner.restore` up to the consent: nothing remembered, a damaged file, an open
/// project, a folder that is no longer a plain directory chain, a protected folder or a
/// different identity chain refuses (the popover shows the generic refusal; the record is
/// kept).
fn restore_check(
    session: &ExplorerSession,
    store: &DirectoryStore,
    memory: &mut Memory,
    protected: &[String],
    open: &OpenTabs,
) -> Option<Offer> {
    memory.load();
    // "Já há trabalho aberto…": an open project or any open document refuses.
    if memory.state.error
        || session.root().is_some()
        || store.snapshot().is_some()
        || !open.tabs.is_empty()
    {
        return None;
    }
    let record = &memory.state.record;
    let project = record.project.clone()?;
    let evidence = store::inspect(&project.path, Expect::Directory, &mut HostFs).ok()?;
    if protected.is_empty() || overlaps_protected(&project.path, protected) {
        return None;
    }
    (evidence.chain == project.chain).then(|| Offer {
        name: paths::basename(&project.path).to_owned(),
        path: project.path.clone(),
        unsaved: record.unsaved(),
        project,
    })
}

/// `WorkspaceOwner.restore` after the consent: the dialog never makes an old authority
/// valid again, so the chain is compared once more, the folder is selected like an open,
/// and the selected root must carry the remembered chain; otherwise the grant is revoked.
/// Then every remembered file is resolved under the fresh root with the Explorer's checks
/// ([`DirectoryStore::resolve_file`]) and read through the grant like an Explorer open (the
/// handle must be the listed object before a byte is read); a file that cannot be found or
/// read is missing. The lookups obey the operation's stop: a stopped restoration is refused
/// and its grant revoked. Nothing is remembered or written here.
fn restore_commit(
    session: &mut ExplorerSession,
    store: &mut DirectoryStore,
    memory: &mut Memory,
    project: &Project,
    protected: &[String],
    listing: &Listing,
) -> Option<Restoring> {
    memory.load();
    let record = memory.state.record.clone();
    if memory.state.error || record.project.as_ref() != Some(project) || session.root().is_some() {
        return None;
    }
    let same = store::inspect(&project.path, Expect::Directory, &mut HostFs)
        .is_ok_and(|evidence| evidence.chain == project.chain);
    if !same {
        return None;
    }
    let mut bridge = HostBridge {
        store,
        fs: HostFs,
        listing,
        pick: Some(Ok(project.path.clone())),
        protected,
        bound: &[],
        remembered: &[],
        moved: None,
    };
    session.select(&mut bridge);
    let committed = session.root().is_some()
        && store
            .descriptor()
            .is_some_and(|(path, chain)| path == project.path && chain == project.chain);
    let root = session.root().map(|root| root.id).filter(|_| committed);
    let mut files = Vec::new();
    let mut missing = std::collections::BTreeSet::new();
    for (index, file) in record.files.iter().enumerate() {
        // A stopped operation (the window's close) looks up no more files.
        let Some(root) = root.filter(|_| !listing.is_stopping()) else {
            break;
        };
        let opened = store
            .resolve_file(root, &file.names, &mut listing.fs(None))
            .ok()
            .and_then(|node| open_file(session, store, node).ok());
        match opened {
            Some((opened, names)) => {
                let changed = opened.evidence.fingerprint.as_deref() != Some(file.hash.as_str());
                files.push(Reopened {
                    index,
                    opened,
                    names,
                    changed,
                });
            }
            None => {
                missing.insert(index);
            }
        }
    }
    // Not committed, or stopped: nothing opens and the new grant goes.
    if root.is_none() || listing.is_stopping() {
        store.revoke();
        session.replace_with(ExplorerSession::new());
        return None;
    }
    Some(Restoring {
        record,
        files,
        missing,
    })
}

/// The restoration's commit after the decisions (`kept`: the files to open, changed ones
/// included when the user chose the current version): each one is read again through the
/// grant and must be exactly what the first read saw (`documents.validate`), else it is
/// missing. The missing files stay remembered for a later restoration, the arrangement is
/// mapped to the files that open, and the notice reports the counts.
fn restore_finish(
    session: &ExplorerSession,
    store: &DirectoryStore,
    memory: &mut Memory,
    restoring: Restoring,
) -> Option<Restored> {
    let Restoring {
        record,
        files,
        mut missing,
    } = restoring;
    let root = session.root().map(|root| root.id)?;
    let folder = store.folder(root, &mut HostFs).ok()?;
    // The plan came back through the UI thread: it must still be this memory's record and
    // name files below this root, each one once.
    if memory.state.record != record {
        return None;
    }
    // The record's names match case-insensitively, as `resolve_file` found them (a file
    // renamed only in case is the same remembered file).
    let mut seen = std::collections::BTreeSet::new();
    for file in &files {
        let names = crate::document_fs::names_below(&folder, &file.opened.evidence.path);
        let remembered = record.files.get(file.index).map(|f| &f.names);
        let same = match (remembered, names.as_ref()) {
            (Some(a), Some(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|(x, y)| x.to_lowercase() == y.to_lowercase())
            }
            _ => false,
        };
        if !same || names.as_ref() != Some(&file.names) || !seen.insert(file.index) {
            return None;
        }
    }
    let mut kept = Vec::new();
    let mut changed = 0;
    // The window's registry is empty during a restoration: its limits (eight documents,
    // 8 MiB of confirmed bytes) are applied here, so a file that would not fit counts as
    // missing and stays remembered.
    let mut held_bytes = 0usize;
    for file in files {
        let evidence = &file.opened.evidence;
        let same = crate::document_fs::read_granted(&evidence.path, &evidence.chain)
            .is_ok_and(|(disk, _)| disk == *evidence);
        let fits = geppio_core::document::session::admits_document(
            kept.len(),
            held_bytes,
            evidence.bytes.len(),
        )
        .is_ok();
        if !same || !fits {
            missing.insert(file.index);
            continue;
        }
        held_bytes += evidence.bytes.len();
        if file.changed {
            changed += 1;
        }
        let view = !file.changed && !record.files[file.index].dirty;
        kept.push((file, view));
    }
    let restored: Vec<usize> = kept.iter().map(|(file, _)| file.index).collect();
    let (arrangement, active) = restored_layout(&record, &restored);
    memory.missing = (!missing.is_empty()).then(|| Missing {
        source: record.clone(),
        indices: missing.clone(),
    });
    memory.state.message = Some(workspace::restored_message(
        missing.len(),
        changed,
        record.unsaved() > 0,
    ));
    Some(Restored {
        record,
        files: kept,
        arrangement,
        active,
    })
}

/// Runs `op` to completion; called on a background thread with the session copy, the grant
/// and the memory the UI handed over, the window's documents as they were when it started
/// (`open`, for what the project remembers) and the operation's listing control (its stop
/// and its progress). The memory stays locked throughout.
pub fn run(
    op: Op,
    mut session: ExplorerSession,
    held: Held,
    protected: &[PathBuf],
    open: &OpenTabs,
    listing: &Listing,
) -> Outcome {
    let Held {
        mut store,
        memory: shared,
    } = held;
    let mut guard = lock(&shared);
    let memory: &mut Memory = &mut guard;
    let spellings = match op {
        Op::Select(_) | Op::RestoreCheck | Op::RestoreCommit(_) => protected_spellings(protected),
        _ => Vec::new(),
    };
    let looks = matches!(op, Op::Select(_) | Op::Refresh | Op::RestoreFinish(_));
    let mut offer = None;
    let mut opened = None;
    let (mut renamed, mut written) = (None, None);
    let mut persisted = None;
    let mut restoring = None;
    let mut restored = None;
    match op {
        Op::Load => memory.load(),
        Op::Select(pick) => {
            let before = session.root().map(|root| root.id);
            let mut bridge = HostBridge {
                store: &mut store,
                fs: HostFs,
                listing,
                pick: Some(pick),
                protected: &spellings,
                bound: &[],
                remembered: &[],
                moved: None,
            };
            session.select(&mut bridge);
            let after = session.root().map(|root| root.id);
            // `WorkspaceOwner.opened`: a new root clears the notice and is remembered.
            if after.is_some() && after != before {
                memory.load();
                memory.state.message = None;
                memory.persist(store.descriptor(), open, false);
            }
        }
        Op::Toggle(id, kind) => session.toggle(
            id,
            kind,
            &mut HostBridge {
                store: &mut store,
                fs: HostFs,
                listing,
                pick: None,
                protected: &spellings,
                bound: &[],
                remembered: &[],
                moved: None,
            },
        ),
        Op::Refresh => session.refresh(&mut HostBridge {
            store: &mut store,
            fs: HostFs,
            listing,
            pick: None,
            protected: &spellings,
            bound: &[],
            remembered: &[],
            moved: None,
        }),
        Op::Release => {
            // `WorkspaceOwner.close`: the project is remembered first (a failure reports
            // itself through the metadata error), then the grant drops.
            memory.persist(store.descriptor(), open, false);
            session.release(&mut MemoryBridge(&mut store));
            if session.root().is_none() {
                memory.state.message = Some(workspace::PROJECT_CLOSED.into());
            }
        }
        Op::Mutate {
            operation,
            node,
            parent,
            name,
            bound,
        } => {
            // `hasFileBinding`: the remembered files of this project (and the ones a
            // restoration could not open) are bound too, unless a document holds them.
            let remembered = remembered_paths(&store, memory, &bound);
            let mut bridge = HostBridge {
                store: &mut store,
                fs: HostFs,
                listing,
                pick: None,
                protected: &spellings,
                bound: &bound,
                remembered: &remembered,
                moved: None,
            };
            let names = crate::git_queue::written_names(&session, operation, node, parent, &name);
            let version = session.disk_version();
            let created = session.mutate(operation, node, parent, &name, &mut bridge);
            written = (session.disk_version() != version).then_some(names);
            // The rename binding: the open document follows its file, reread at the new name.
            if let Some((from, to)) = bridge.moved.take() {
                renamed = Some((
                    from,
                    crate::document_fs::read(&to).map(|(evidence, _)| evidence),
                ));
            }
            // A created file opens in the editor next (`mutate` → `bridge.open`), read through
            // the grant like an Explorer open.
            if let Some(created) = created {
                opened = Some((created, open_file(&session, &store, created)));
            }
        }
        Op::Configure(remember) => {
            session.set_error(None);
            if !memory.configure(remember, store.descriptor(), open) {
                session.set_error(Some(workspace::REFUSED.into()));
            }
        }
        Op::Forget => {
            session.set_error(None);
            if !memory.forget() {
                session.set_error(Some(workspace::REFUSED.into()));
            }
        }
        Op::RestoreCheck => {
            session.set_error(None);
            offer = restore_check(&session, &store, memory, &spellings, open);
            if offer.is_none() {
                session.set_error(Some(workspace::REFUSED.into()));
            }
        }
        Op::RestoreCommit(project) => {
            restoring = restore_commit(
                &mut session,
                &mut store,
                memory,
                &project,
                &spellings,
                listing,
            );
            if restoring.is_none() {
                session.set_error(Some(workspace::REFUSED.into()));
            }
        }
        Op::RestoreFinish(reads) => {
            restored = restore_finish(&session, &store, memory, *reads);
            if restored.is_none() {
                // "Restauração expirada": the new grant goes and the record stays.
                store.revoke();
                session.replace_with(ExplorerSession::new());
                session.set_error(Some(workspace::REFUSED.into()));
            }
        }
        Op::Persist => {
            // `persist(current, true)`: the drafts were resolved for the close.
            persisted = Some(memory.persist(store.descriptor(), open, true));
        }
        Op::OpenFile(node) => opened = Some((node, open_file(&session, &store, node))),
    }
    let git = session
        .root()
        .map(|root| root.id)
        .filter(|_| looks)
        .and_then(|root| root_has_git(&store, root));
    memory.generation = store.generation();
    let status = memory.state.status();
    drop(guard);
    Outcome {
        session,
        held: Held {
            store,
            memory: shared,
        },
        status,
        persisted,
        restoring,
        restored,
        git,
        offer,
        opened,
        renamed,
        written,
    }
}

/// "Cancelar restauração" (or an expired restoration): the grant the reads created is
/// revoked, so none of its node ids opens anything again; the record is untouched.
pub fn restore_canceled(held: &mut Held) -> (ExplorerSession, store::Released) {
    let released = held.store.revoke_releasing();
    (ExplorerSession::new(), released)
}

/// [`restore_canceled`], its new session in the place of the one shown
/// ([`ExplorerSession::replace_with`]); what the grant held, to be freed off the interface's
/// thread.
pub fn cancel_restoration(held: &mut Held, shown: &mut ExplorerSession) -> store::Released {
    let (session, released) = restore_canceled(held);
    shown.replace_with(session);
    released
}

/// The remembered files of the selected project that no open document holds (`bound`), as
/// lowercased drive paths: the record's files and the missing ones a restoration kept.
fn remembered_paths(store: &DirectoryStore, memory: &Memory, bound: &[String]) -> Vec<String> {
    let Some((root, chain)) = store.descriptor() else {
        return Vec::new();
    };
    let same = |project: &Option<Project>| {
        project
            .as_ref()
            .is_some_and(|p| p.path == root && p.chain == chain)
    };
    let mut files: Vec<&workspace::RememberedFile> = Vec::new();
    if same(&memory.state.record.project) {
        files.extend(memory.state.record.files.iter());
    }
    if let Some(missing) = memory.missing.as_ref().filter(|m| same(&m.source.project)) {
        files.extend(
            missing
                .source
                .files
                .iter()
                .enumerate()
                .filter(|(index, _)| missing.indices.contains(index))
                .map(|(_, file)| file),
        );
    }
    let mut out = Vec::new();
    for file in files {
        let mut path = root.to_owned();
        for name in &file.names {
            path = paths::join(&path, name);
        }
        let path = path.to_lowercase();
        if !bound.contains(&path) && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// `WorkspaceOwner.remember` (the coalesced update while documents change): the open
/// documents `open` of the project `descriptor` are remembered when no Explorer operation
/// changed the grant since they were captured (`generation`); otherwise nothing is written
/// (`WorkspaceRecoveryCanceled`). Whether it was written and the status, or `None` when
/// stale. Runs on a background thread; waits for an operation holding the memory.
pub fn remember(
    memory: &SharedMemory,
    (generation, epoch, started): (u64, &std::sync::atomic::AtomicU64, u64),
    descriptor: &(String, String),
    open: &OpenTabs,
) -> Option<(bool, WorkspaceStatus)> {
    let mut memory = lock(memory);
    // An Explorer operation started since the documents were captured (the window close's
    // save among them) writes its own, newer record: this one is dropped.
    if memory.generation != generation || epoch.load(std::sync::atomic::Ordering::SeqCst) != started
    {
        return None;
    }
    let ok = memory.persist(Some((&descriptor.0, &descriptor.1)), open, false);
    Some((ok, memory.state.status()))
}

/// `explorer:open`: the grant's revalidated path and frozen chain, the document read bound
/// to that chain (its handle is the node's object before a byte is read), the grant checked
/// again (`authorize`), and the names below the revalidated root.
fn open_file(session: &ExplorerSession, store: &DirectoryStore, node: NodeId) -> FileOpen {
    let refused = |error: ExplorerError| (None, error.message());
    let root = session
        .root()
        .map(|root| root.id)
        .ok_or_else(|| refused(ExplorerError::Stale))?;
    let (path, chain) = store
        .file_evidence(root, node, &mut HostFs)
        .map_err(refused)?;
    let opened = crate::document_fs::open_granted(&path, &chain)
        .map_err(|code| (Some(code), code.message()))?;
    if store.file(root, node, &mut HostFs).map_err(refused)? != path {
        return Err(refused(ExplorerError::Stale));
    }
    let folder = store.folder(root, &mut HostFs).map_err(refused)?;
    let names = crate::document_fs::names_below(&folder, &path)
        .ok_or_else(|| refused(ExplorerError::Stale))?;
    Ok((opened, names))
}

/// Why a write attempt stopped.
enum Fail {
    Explorer(ExplorerError),
    Exists,
    Io(std::io::Error),
}

impl From<ExplorerError> for Fail {
    fn from(error: ExplorerError) -> Self {
        Fail::Explorer(error)
    }
}

impl From<WriteRefusal> for Fail {
    fn from(refusal: WriteRefusal) -> Self {
        match refusal {
            WriteRefusal::Explorer(error) => Fail::Explorer(error),
            WriteRefusal::Exists => Fail::Exists,
        }
    }
}

/// The operating-system refusals that prove nothing was written (`knownRefusal`).
fn known_refusal(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(
        error.kind(),
        AlreadyExists
            | PermissionDenied
            | NotFound
            | NotADirectory
            | IsADirectory
            | ReadOnlyFilesystem
            | InvalidFilename
            | InvalidInput
    )
}

/// One create-file,
/// create-directory or rename-file through the grant, with its checks and
/// receipts. A destination or parent that an open document is bound to (`bound`, lowercased
/// paths) refuses with the `unavailable()` message. A bound rename source is allowed:
/// the rename goes ahead and `moved` receives the old and new
/// paths once it is confirmed, so the document follows. The rename is the platform's
/// non-replacing handle rename. The checks list the receiving folder through the operation's
/// `listing`, so Stop and the window's close end them, before anything is written.
pub fn write(
    store: &mut DirectoryStore,
    operation: Mutation,
    root: NodeId,
    node: NodeId,
    name: &str,
    (bound, remembered, listing): (&[String], &[String], &Listing),
    moved: &mut Option<(String, String)>,
) -> Receipt {
    if names::created(name).is_err() {
        return Receipt::refused(write::INVALID);
    }
    // Set once a write may have happened: every later failure is unconfirmed, never
    // rolled back.
    let mut possible = false;
    match attempt(
        store,
        operation,
        root,
        node,
        name,
        (bound, remembered, moved, listing),
        &mut possible,
    ) {
        Ok(receipt) => receipt,
        Err(_) if possible => Receipt::unconfirmed(),
        Err(Fail::Exists) => Receipt::collision(),
        Err(Fail::Io(e)) if e.kind() == std::io::ErrorKind::AlreadyExists => Receipt::collision(),
        Err(Fail::Explorer(error)) => Receipt::refused(error.text()),
        Err(Fail::Io(_)) => Receipt::refused(write::REFUSED),
    }
}

/// A write's context: the bound and the remembered paths, where a confirmed rename of a bound
/// file goes, and the operation's listings.
type Context<'a> = (
    &'a [String],
    &'a [String],
    &'a mut Option<(String, String)>,
    &'a Listing,
);

fn attempt(
    store: &mut DirectoryStore,
    operation: Mutation,
    root: NodeId,
    node: NodeId,
    name: &str,
    (bound, remembered, moved, listing): Context<'_>,
    possible: &mut bool,
) -> Result<Receipt, Fail> {
    let fs = &mut HostFs;
    // The checks list the receiving folder: in the operation's pages, which a stop ends.
    let paged = || listing.fs(None);
    let target = store.mutation_target(root, node, operation, name)?;
    let is_bound = |path: &str| {
        let path = path.to_lowercase();
        bound.contains(&path)
    };
    let is_remembered = |path: &str| remembered.contains(&path.to_lowercase());
    let binding = target.source.as_ref().is_some_and(|s| is_bound(&s.path));
    if is_bound(&target.parent)
        || is_bound(&target.destination)
        || is_remembered(&target.parent)
        || is_remembered(&target.destination)
        || target
            .source
            .as_ref()
            .is_some_and(|s| is_remembered(&s.path))
        || (binding && operation != Mutation::RenameFile)
    {
        return Ok(Receipt::refused(write::BOUND));
    }
    store.authorize(&target, &mut paged())?;
    let destination = verbatim(&target.destination)?;
    // The receiving folder is held open, as the identity the grant froze for it, through
    // the write: it cannot be renamed, moved or replaced meanwhile. Creation still names
    // the destination by path (Win32 has no handle-relative create without the native API).
    let parent_identity =
        frozen_identity(&target.parent_chain).ok_or(Fail::Explorer(ExplorerError::Stale))?;
    let pin = geppio_platform::pin_folder(&verbatim(&target.parent)?, parent_identity);
    if pin.is_none() && operation != Mutation::RenameFile {
        return Err(Fail::Explorer(ExplorerError::Stale));
    }
    let chain = match operation {
        Mutation::RenameFile => {
            let source = target
                .source
                .clone()
                .ok_or(Fail::Explorer(ExplorerError::Invalid))?;
            let expected =
                frozen_identity(&source.chain).ok_or(Fail::Explorer(ExplorerError::Stale))?;
            let from = verbatim(&source.path)?;
            // Authorize once more right before the rename is submitted.
            match store.authorize(&target, &mut paged()) {
                Ok(()) => {}
                Err(WriteRefusal::Exists) => return Ok(Receipt::collision()),
                Err(WriteRefusal::Explorer(ExplorerError::Canceled)) => {
                    return Ok(Receipt::refused(ExplorerError::Canceled.text()));
                }
                Err(WriteRefusal::Explorer(_)) => {
                    return Ok(Receipt::refused(write::RENAME_DENIED));
                }
            }
            // The folder the grant authorized, held as itself; the new name resolves
            // against it.
            let Some(pin) = pin else {
                return Ok(Receipt::refused(write::RENAME_DENIED));
            };
            *possible = true;
            match geppio_platform::rename_no_replace(&pin, &from, &target.name, expected) {
                RenameOutcome::Moved => crate::document_fs::after_rename(&target.destination),
                RenameOutcome::Exists => return Ok(Receipt::collision()),
                RenameOutcome::Denied => return Ok(Receipt::refused(write::RENAME_DENIED)),
                RenameOutcome::Unknown => return Ok(Receipt::unconfirmed()),
            }
            source.chain
        }
        Mutation::CreateFile => {
            // Exclusive creation is the collision guarantee.
            let file = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&destination)
            {
                Ok(file) => file,
                Err(e) if known_refusal(&e) => return Err(Fail::Io(e)),
                Err(_) => return Ok(Receipt::unconfirmed()),
            };
            *possible = true;
            let id = geppio_platform::handle_identity(&file);
            let meta = file.metadata().ok();
            drop(file);
            match (id, meta) {
                (Some(id), Some(meta)) if meta.is_file() && id.links == 1 && meta.len() == 0 => {
                    format!("{}/{}", identity_text(id), target.parent_chain)
                }
                _ => return Ok(Receipt::unconfirmed()),
            }
        }
        Mutation::CreateDirectory => {
            // Non-recursive: a missing parent is a refusal, never created.
            match std::fs::create_dir(&destination) {
                Ok(()) => {}
                Err(e) if known_refusal(&e) => return Err(Fail::Io(e)),
                Err(_) => return Ok(Receipt::unconfirmed()),
            }
            *possible = true;
            store::inspect(&target.destination, Expect::Directory, fs)?.chain
        }
    };
    store.verify_parent(&target, fs)?;
    let expect = if operation == Mutation::CreateDirectory {
        Expect::Directory
    } else {
        Expect::File
    };
    let last = store::inspect(&target.destination, expect, fs)?;
    let confirmed = match operation {
        // The new name may give the file another creation time: `chain` is what it was before.
        Mutation::RenameFile => target.renamed_to(&last.chain),
        _ => chain == last.chain && chain.ends_with(&format!("/{}", target.parent_chain)),
    };
    if !confirmed {
        return Ok(Receipt::unconfirmed());
    }
    if let Some(source) = &target.source {
        match std::fs::symlink_metadata(verbatim(&source.path)?) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Ok(Receipt::unconfirmed()),
        }
    }
    if operation == Mutation::CreateFile {
        let meta = std::fs::symlink_metadata(&destination).ok();
        let id = geppio_platform::file_identity(&destination);
        let same = match (meta, id) {
            (Some(meta), Some(id)) => {
                meta.is_file()
                    && !meta.file_type().is_symlink()
                    && id.links == 1
                    && meta.len() == 0
                    && last.chain == format!("{}/{}", identity_text(id), target.parent_chain)
            }
            _ => false,
        };
        if !same {
            return Ok(Receipt::unconfirmed());
        }
        let created = store.register_file(&target, &last.chain);
        return Ok(Receipt::confirmed(operation, created));
    }
    if binding && let Some(source) = &target.source {
        *moved = Some((source.path.clone(), target.destination.clone()));
    }
    Ok(Receipt::confirmed(operation, None))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use geppio_core::explorer::ExplorerFs;
    use geppio_core::explorer::listing::{Stat, StatKind};

    use super::*;

    use crate::host_fs::plain_path;
    use crate::i18n::Text;

    /// A message as the pt-BR interface shows it.
    #[cfg(windows)]
    fn pt(text: Option<&Text>) -> Option<String> {
        text.map(|text| text.render(crate::i18n::Locale::PtBr))
    }

    /// A fresh grant with a memory that has no profile: nothing is ever written there.
    fn held() -> Held {
        Held {
            store: DirectoryStore::new(),
            memory: std::sync::Arc::new(std::sync::Mutex::new(Memory::new(None, None))),
        }
    }

    /// [`super::run`] with listings that nothing stops, the grant's counts checked after it.
    fn run(
        op: Op,
        session: ExplorerSession,
        held: Held,
        protected: &[PathBuf],
        open: &OpenTabs,
    ) -> Outcome {
        agreeing(super::run(op, session, held, protected, open, &listing(1)))
    }

    /// `outcome`, once the counts its grant keeps agree with its nodes (recomputed from them).
    #[track_caller]
    fn agreeing(outcome: Outcome) -> Outcome {
        if let Err(why) = outcome.held.store.counts_agree() {
            panic!("the grant's counts: {why}");
        }
        outcome
    }

    /// The listings of an operation `ticket`, reporting to a slot of their own.
    fn listing(ticket: u64) -> Listing {
        Listing::new(ticket, std::sync::Arc::default())
    }

    #[test]
    fn a_project_may_not_be_contain_or_lie_inside_a_profile() {
        let protected = [
            r"C:\Users\Dev\AppData\Roaming\geppio-native".to_owned(),
            r"C:\Users\Dev\AppData\Roaming\geppio".to_owned(),
        ];
        for project in [
            r"C:\",
            r"C:\Users",
            r"c:\users\dev",
            r"C:\Users\Dev\AppData\Roaming\GEPPIO-NATIVE",
            r"C:\Users\Dev\AppData\Roaming\geppio-native\",
            // Inside a protected folder.
            r"C:\Users\Dev\AppData\Roaming\geppio-native\plugins",
            r"c:\users\dev\appdata\roaming\GEPPIO\Partitions\x",
        ] {
            assert!(overlaps_protected(project, &protected), "{project}");
        }
        for project in [
            r"C:\Users\Dev\AppData\Roaming\geppio-nativeX",
            r"C:\Users\Dev\AppData\Roaming\geppio2\x",
            r"C:\Users\Dev\Projects",
            r"D:\",
        ] {
            assert!(!overlaps_protected(project, &protected), "{project}");
        }
    }

    #[test]
    fn host_paths_are_verbatim_drive_paths() {
        assert_eq!(verbatim(r"C:\a\b.").as_deref(), Ok(r"\\?\C:\a\b."));
        assert_eq!(verbatim(r"C:\").as_deref(), Ok(r"\\?\C:\"));
        for refused in [r"\\?\C:\a", r"\\server\share", r"C:a", "", "C:\\a\0b"] {
            assert_eq!(
                verbatim(refused),
                Err(ExplorerError::Unsupported),
                "{refused}"
            );
        }
    }

    #[test]
    fn canonical_paths_drop_only_the_verbatim_drive_prefix() {
        assert_eq!(
            plain_path(Path::new(r"\\?\C:\Projetos\a")).as_deref(),
            Some(r"C:\Projetos\a")
        );
        assert_eq!(plain_path(Path::new(r"\\?\UNC\server\share")), None);
        assert_eq!(plain_path(Path::new(r"\\.\pipe\x")), None);
        assert_eq!(plain_path(Path::new(r"D:\x")).as_deref(), Some(r"D:\x"));
    }

    #[test]
    fn memory_operations_never_list() {
        let mut store = DirectoryStore::new();
        let mut bridge = MemoryBridge(&mut store);
        assert_eq!(bridge.select(), Ok(None));
        assert_eq!(bridge.list(NodeId(1), NodeId(1)), Err(ExplorerError::Busy));
        assert_eq!(bridge.release(NodeId(1)), Err(ExplorerError::Stale));
    }

    #[test]
    fn without_a_known_profile_every_project_is_refused() {
        let refused = run(
            Op::Select(Ok(r"C:\Projetos".to_owned())),
            ExplorerSession::new(),
            held(),
            &[],
            &OpenTabs::default(),
        );
        assert!(refused.session.root().is_none());
        assert_eq!(
            refused.session.error().map(Text::msg),
            Some(ExplorerError::Unavailable.message())
        );
    }

    /// Disposable folders for the host tests, under the canonical temp folder. A junction
    /// made inside is unlinked with `rmdir` (never a recursive delete through it) before the
    /// folder itself is removed.
    #[cfg(windows)]
    struct Scratch {
        root: PathBuf,
        junctions: Vec<PathBuf>,
    }

    #[cfg(windows)]
    impl Scratch {
        fn new(tag: &str) -> Option<Self> {
            let temp = std::fs::canonicalize(std::env::temp_dir()).ok()?;
            let unique = format!(
                "geppio-test-explorer-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()?
                    .as_nanos()
            );
            let root = PathBuf::from(plain_path(&temp)?).join(unique);
            std::fs::create_dir(&root).ok()?;
            Some(Self {
                root,
                junctions: Vec::new(),
            })
        }
        fn text(&self, relative: &str) -> String {
            let path = if relative.is_empty() {
                self.root.clone()
            } else {
                self.root.join(relative)
            };
            path.to_str().expect("unicode temp path").to_owned()
        }
        fn dir(&self, relative: &str) {
            std::fs::create_dir_all(self.root.join(relative)).expect("scratch folder");
        }
        fn file(&self, relative: &str) {
            std::fs::write(self.root.join(relative), b"x").expect("scratch file");
        }
        /// `mklink /J link target`, both relative to the scratch folder.
        fn junction(&mut self, link: &str, target: &str) -> bool {
            let (link, target) = (self.root.join(link), self.root.join(target));
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&link)
                .arg(&target)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if made {
                self.junctions.push(link);
            }
            made
        }
    }

    #[cfg(windows)]
    impl Drop for Scratch {
        fn drop(&mut self) {
            for link in self.junctions.drain(..) {
                let _ = std::process::Command::new("cmd")
                    .args(["/c", "rmdir"])
                    .arg(&link)
                    .status();
                if std::fs::symlink_metadata(&link).is_ok() {
                    // The junction is still there: leave everything rather than recurse.
                    return;
                }
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// Selects `path` with nothing protected but a sibling of the scratch folder.
    #[cfg(windows)]
    fn select(scratch: &Scratch, path: String) -> Outcome {
        run(
            Op::Select(Ok(path)),
            ExplorerSession::new(),
            held(),
            &[scratch.root.with_extension("profile")],
            &OpenTabs::default(),
        )
    }

    /// The visible children of the root as `(name, kind)`.
    #[cfg(windows)]
    fn children(outcome: &Outcome) -> Vec<(String, NodeKind)> {
        let root = outcome.session.root().expect("root").id;
        outcome
            .session
            .children(root)
            .unwrap_or_default()
            .iter()
            .map(|node| (node.name.to_string(), node.kind))
            .collect()
    }

    /// A read-only walk of the temp folder through the real host calls: the grant inspects
    /// the chain to the volume and lists without writing anything.
    #[cfg(windows)]
    #[test]
    fn the_host_lists_a_real_folder() {
        let temp = std::env::temp_dir();
        let temp = plain_path(&std::fs::canonicalize(&temp).unwrap()).unwrap();
        let drive = temp[..3].to_owned();
        let outcome = run(
            Op::Select(Ok(temp)),
            ExplorerSession::new(),
            held(),
            &[PathBuf::from(r"Z:\geppio-explorer-test-profile")],
            &OpenTabs::default(),
        );
        // The temp folder may sit under a link on some machines; either way the result is a
        // root or a typed message, never a panic or a write.
        if let Some(root) = outcome.session.root() {
            assert!(outcome.session.is_expanded(root.id));
            assert!(outcome.held.store.snapshot().is_some());
            assert!(outcome.git.is_some());
        } else {
            assert!(outcome.session.error().is_some());
        }
        // The protected check runs before any inspection.
        let refused = run(
            Op::Select(Ok(drive)),
            ExplorerSession::new(),
            held(),
            &[std::env::temp_dir()],
            &OpenTabs::default(),
        );
        assert!(refused.session.root().is_none());
        assert_eq!(
            refused.session.error().map(Text::msg),
            Some(ExplorerError::Unavailable.message())
        );
    }

    /// `dir.` is a different name from `dir` for the verbatim calls, so a trailing-dot
    /// component never reaches `dir`, and the core refuses the name itself.
    #[cfg(windows)]
    #[test]
    fn a_trailing_dot_component_never_reaches_the_plain_folder() {
        let Some(scratch) = Scratch::new("dot") else {
            return;
        };
        scratch.dir(r"dir\sub");
        let outcome = select(&scratch, scratch.text(r"dir.\sub"));
        assert!(outcome.session.root().is_none());
        let error = outcome.session.error().expect("refused").msg();
        assert!(
            error == ExplorerError::Unavailable.message()
                || error == ExplorerError::Unsupported.message()
        );
        // The host calls themselves do not fold `dir.` into `dir`.
        assert!(HostFs.lstat(&scratch.text(r"dir.\sub")).is_err());
        assert!(HostFs.lstat(&scratch.text(r"dir\sub")).is_ok());
    }

    /// A folder whose path passes `MAX_PATH` is inspected and listed like any other.
    #[cfg(windows)]
    #[test]
    fn a_long_path_lists() {
        let Some(scratch) = Scratch::new("long") else {
            return;
        };
        let segment = "a".repeat(60);
        let nested = [segment.as_str(); 4].join("\\");
        scratch.dir(&nested);
        scratch.file(&format!(r"{nested}\leia.txt"));
        let path = scratch.text(&nested);
        assert!(path.encode_utf16().count() >= 260);
        let outcome = select(&scratch, path);
        if outcome.session.root().is_none() {
            // The temp folder itself is not selectable here (under a link): nothing to list.
            return;
        }
        assert_eq!(
            children(&outcome),
            [("leia.txt".to_owned(), NodeKind::File)]
        );
    }

    /// A listed file opens through its node's frozen chain: once its folder is swapped for a
    /// junction to another folder holding the same name, the open is refused and the other
    /// file's bytes never reach a document.
    #[cfg(windows)]
    #[test]
    fn a_listed_file_never_opens_through_a_swapped_ancestor() {
        let mut scratch = Scratch::new("open-swap").expect("scratch folder");
        scratch.dir("sub");
        std::fs::write(scratch.root.join(r"sub\a.txt"), b"valor").unwrap();
        scratch.dir("out");
        std::fs::write(scratch.root.join(r"out\a.txt"), b"SEGREDO").unwrap();
        let outcome = select(&scratch, scratch.text(""));
        assert!(
            outcome.session.root().is_some(),
            "the temp folder is grantable"
        );
        let sub = child(&outcome, "sub");
        let listed = run(
            Op::Toggle(sub, NodeKind::Directory),
            outcome.session,
            outcome.held,
            &[scratch.root.with_extension("profile")],
            &OpenTabs::default(),
        );
        let file = listed
            .session
            .children(sub)
            .and_then(|nodes| nodes.iter().find(|n| n.name == "a.txt"))
            .map(|n| n.id)
            .expect("a.txt is listed");
        let profile = [scratch.root.with_extension("profile")];
        let open = |o: Outcome| {
            run(
                Op::OpenFile(file),
                o.session,
                o.held,
                &profile,
                &OpenTabs::default(),
            )
        };
        let first = open(listed);
        match &first.opened {
            Some((_, Ok((opened, _)))) => assert_eq!(opened.decoded.text, "valor"),
            _ => panic!("the listed file opens"),
        }
        std::fs::rename(scratch.root.join("sub"), scratch.root.join("sub-old")).unwrap();
        assert!(scratch.junction("sub", "out"), "mklink /J must succeed");
        let swapped = open(first);
        match &swapped.opened {
            Some((_, Err(_))) => {}
            Some((_, Ok((opened, _)))) => panic!("opened {:?}", opened.decoded.text),
            None => panic!("no open outcome"),
        }
    }

    /// A junction is listed as a blocked entry and refused as an ancestor of a selection.
    #[cfg(windows)]
    #[test]
    fn junctions_are_blocked_and_never_traversed() {
        let Some(mut scratch) = Scratch::new("junction") else {
            return;
        };
        scratch.dir(r"real\inner");
        if !scratch.junction("link", "real") {
            return;
        }
        let outcome = select(&scratch, scratch.text(""));
        if outcome.session.root().is_none() {
            return;
        }
        let mut listed = children(&outcome);
        listed.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            listed,
            [
                ("link".to_owned(), NodeKind::Blocked),
                ("real".to_owned(), NodeKind::Directory),
            ]
        );
        let through = select(&scratch, scratch.text(r"link\inner"));
        assert!(through.session.root().is_none());
        assert_eq!(
            through.session.error().map(Text::msg),
            Some(ExplorerError::Unsupported.message())
        );
    }

    /// A profile that does not exist yet behind a junction still protects the real folder
    /// it would land in.
    #[cfg(windows)]
    #[test]
    fn a_missing_profile_behind_a_junction_is_protected() {
        let Some(mut scratch) = Scratch::new("profile") else {
            return;
        };
        scratch.dir("data");
        if !scratch.junction("alias", "data") {
            return;
        }
        let profile = scratch.root.join(r"alias\geppio-native");
        let canonical = crate::host_fs::canonical_with_tail(&profile).expect("canonical tail");
        assert!(canonical.to_lowercase().ends_with(r"\data\geppio-native"));
        let refused = run(
            Op::Select(Ok(scratch.text("data"))),
            ExplorerSession::new(),
            held(),
            &[profile],
            &OpenTabs::default(),
        );
        assert!(refused.session.root().is_none());
        assert_eq!(
            refused.session.error().map(Text::msg),
            Some(ExplorerError::Unavailable.message())
        );
    }
    /// The id of the root's child `name`.
    #[cfg(windows)]
    fn child(outcome: &Outcome, name: &str) -> NodeId {
        let root = outcome.session.root().expect("root").id;
        outcome
            .session
            .children(root)
            .and_then(|nodes| nodes.iter().find(|node| node.name == name))
            .map(|node| node.id)
            .unwrap_or_else(|| panic!("{name} is listed"))
    }

    /// One write through the session, as the name form submits it.
    #[cfg(windows)]
    fn mutate(
        scratch: &Scratch,
        outcome: Outcome,
        operation: Mutation,
        node: NodeId,
        parent: Option<NodeId>,
        name: &str,
    ) -> Outcome {
        run(
            Op::Mutate {
                operation,
                node,
                parent,
                name: name.to_owned(),
                bound: Vec::new(),
            },
            outcome.session,
            outcome.held,
            &[scratch.root.with_extension("profile")],
            &OpenTabs::default(),
        )
    }

    /// What a write says it changed, for Git: a new file by its name from the project's
    /// folder, both names of a renamed one, no file for a new folder, and nothing at all when
    /// it was refused.
    #[cfg(windows)]
    #[test]
    fn a_write_names_the_files_it_changed() {
        let scratch = Scratch::new("write-names").expect("scratch folder");
        scratch.dir("docs");
        scratch.file("a.txt");
        let o = select(&scratch, scratch.text(""));
        assert_eq!(o.written, None, "no write");
        let Some(root) = o.session.root().map(|root| root.id) else {
            // The temp folder sits under a link on this machine: nothing to write.
            return;
        };
        let names = |names: &[&str]| Some(names.iter().map(|n| (*n).to_owned()).collect());
        let docs = child(&o, "docs");
        let o = mutate(&scratch, o, Mutation::CreateFile, root, None, "a.txt");
        assert_eq!(o.written, None, "refused");
        let o = mutate(&scratch, o, Mutation::CreateFile, root, None, "b.txt");
        assert_eq!(o.written, names(&["b.txt"]));
        let o = mutate(&scratch, o, Mutation::CreateFile, docs, Some(root), "c.txt");
        assert_eq!(o.written, names(&["docs/c.txt"]));
        let made = o.session.children(docs).unwrap()[0].id;
        let o = mutate(&scratch, o, Mutation::RenameFile, made, Some(docs), "d.txt");
        assert_eq!(o.written, names(&["docs/d.txt", "docs/c.txt"]));
        let o = mutate(&scratch, o, Mutation::CreateDirectory, root, None, "nova");
        assert_eq!(o.written, names(&[]));
    }

    /// The three writes on a real folder: exclusive creation, non-recursive folder
    /// creation and the non-replacing rename, with their receipts, the refreshed listing and
    /// the focus; collisions and case-only or invalid names change nothing.
    #[cfg(windows)]
    #[test]
    fn writes_create_and_rename_inside_the_selected_folder() {
        let Some(scratch) = Scratch::new("write") else {
            return;
        };
        scratch.dir("src");
        scratch.file("LEIA-ME.md");
        let outcome = select(&scratch, scratch.text(""));
        let Some(root) = outcome.session.root().map(|root| root.id) else {
            // The temp folder sits under a link on this machine: nothing to write.
            return;
        };
        let o = mutate(
            &scratch,
            outcome,
            Mutation::CreateFile,
            root,
            None,
            "novo.txt",
        );
        assert_eq!(
            pt(o.session.mutation_notice()).as_deref(),
            Some("Arquivo criado.")
        );
        let created = scratch.root.join("novo.txt");
        assert_eq!(std::fs::metadata(&created).map(|m| m.len()).ok(), Some(0));
        assert_eq!(o.session.focus(), Some(child(&o, "novo.txt")));
        assert!(o.session.is_expanded(root));

        let o = mutate(&scratch, o, Mutation::CreateFile, root, None, "NOVO.TXT");
        assert_eq!(
            o.session.mutation_notice().map(Text::msg),
            Some(write::COLLISION)
        );
        let o = mutate(&scratch, o, Mutation::CreateDirectory, root, None, "Src");
        assert_eq!(
            o.session.mutation_notice().map(Text::msg),
            Some(write::COLLISION)
        );

        let o = mutate(&scratch, o, Mutation::CreateDirectory, root, None, "docs");
        assert_eq!(
            pt(o.session.mutation_notice()).as_deref(),
            Some("Pasta criada.")
        );
        assert!(scratch.root.join("docs").is_dir());
        assert_eq!(o.session.focus(), Some(child(&o, "docs")));

        let leia = child(&o, "LEIA-ME.md");
        let o = mutate(
            &scratch,
            o,
            Mutation::RenameFile,
            leia,
            Some(root),
            "README.md",
        );
        assert_eq!(
            pt(o.session.mutation_notice()).as_deref(),
            Some("Arquivo renomeado.")
        );
        assert!(!scratch.root.join("LEIA-ME.md").exists());
        assert_eq!(
            std::fs::read(scratch.root.join("README.md")).ok(),
            Some(b"x".to_vec())
        );
        let readme = child(&o, "README.md");
        assert_eq!(o.session.focus(), Some(readme));

        // Onto an existing name, only in case, or with a refused name: nothing changes.
        let o = mutate(
            &scratch,
            o,
            Mutation::RenameFile,
            readme,
            Some(root),
            "novo.txt",
        );
        assert_eq!(
            o.session.mutation_notice().map(Text::msg),
            Some(write::COLLISION)
        );
        let o = mutate(
            &scratch,
            o,
            Mutation::RenameFile,
            readme,
            Some(root),
            "readme.MD",
        );
        assert_eq!(
            o.session.mutation_notice().map(Text::msg),
            Some(write::CHECK_NAME)
        );
        let o = mutate(&scratch, o, Mutation::CreateFile, root, None, "con .txt");
        assert_eq!(
            o.session.mutation_notice().map(Text::msg),
            Some(write::CHECK_NAME)
        );
        assert!(scratch.root.join("README.md").exists());
        assert!(!scratch.root.join("con .txt").exists());

        // A file is never a creation target, a folder never renamed.
        let src = child(&o, "src");
        let o = mutate(&scratch, o, Mutation::RenameFile, src, Some(root), "lib");
        assert_eq!(
            o.session.mutation_notice().map(Text::msg),
            Some(write::CHECK_NAME)
        );
        let o = mutate(&scratch, o, Mutation::CreateFile, readme, Some(root), "x");
        assert_eq!(
            o.session.mutation_notice().map(Text::msg),
            Some(write::CHECK_NAME)
        );
        assert!(scratch.root.join("src").is_dir());

        // A file replaced behind the grant's back is refused before any rename.
        std::fs::remove_file(scratch.root.join("README.md")).unwrap();
        std::fs::write(scratch.root.join("README.md"), b"y").unwrap();
        let o = mutate(
            &scratch,
            o,
            Mutation::RenameFile,
            readme,
            Some(root),
            "outro.md",
        );
        assert_eq!(
            o.session.mutation_notice().map(Text::msg),
            Some(ExplorerError::Stale.message())
        );
        assert!(!scratch.root.join("outro.md").exists());
        assert_eq!(
            std::fs::read(scratch.root.join("README.md")).ok(),
            Some(b"y".to_vec())
        );
    }

    /// A rename to a name that another file left moments before: the system gives the renamed
    /// file the other's creation time, and the rename is confirmed all the same.
    #[cfg(windows)]
    #[test]
    fn a_rename_to_a_name_just_freed_is_confirmed() {
        let Some(scratch) = Scratch::new("freed") else {
            return;
        };
        std::fs::write(scratch.root.join("a.txt"), b"a").expect("scratch file");
        std::fs::write(scratch.root.join("b.txt"), b"b").expect("scratch file");
        crate::testkit::set_created(&scratch.root.join("b.txt"));
        let created = |name: &str| {
            let file = std::fs::metadata(scratch.root.join(name));
            file.and_then(|file| file.created()).expect("a time")
        };
        let (own, other) = (created("a.txt"), created("b.txt"));
        assert_ne!(own, other);
        let o = select(&scratch, scratch.text(""));
        let Some(root) = o.session.root().map(|root| root.id) else {
            // The temp folder sits under a link on this machine: nothing to write.
            return;
        };
        let b = child(&o, "b.txt");
        let o = mutate(&scratch, o, Mutation::RenameFile, b, Some(root), "c.txt");
        let a = child(&o, "a.txt");
        let o = mutate(&scratch, o, Mutation::RenameFile, a, Some(root), "b.txt");
        assert_eq!(
            pt(o.session.mutation_notice()).as_deref(),
            Some("Arquivo renomeado.")
        );
        assert_eq!(
            created("b.txt"),
            other,
            "this volume gives no freed name's creation time, so nothing is proven"
        );
        assert_eq!(
            std::fs::read(scratch.root.join("b.txt")).ok(),
            Some(b"a".to_vec())
        );
        assert_eq!(
            std::fs::read(scratch.root.join("c.txt")).ok(),
            Some(b"b".to_vec())
        );
        assert!(!scratch.root.join("a.txt").exists());
        // The new name is the focused node, and it opens.
        let renamed = child(&o, "b.txt");
        assert_eq!(o.session.focus(), Some(renamed));
        let o = run(
            Op::OpenFile(renamed),
            o.session,
            o.held,
            &[scratch.root.with_extension("profile")],
            &OpenTabs::default(),
        );
        assert!(matches!(o.opened, Some((id, Ok(_))) if id == renamed));
    }

    /// Another file put at the new name before the check is not the one renamed, although it
    /// has the same bytes and the same creation time.
    #[cfg(windows)]
    #[test]
    fn a_file_put_in_the_place_of_the_renamed_one_is_not_confirmed() {
        let Some(scratch) = Scratch::new("swapped") else {
            return;
        };
        std::fs::write(scratch.root.join("a.txt"), b"a").expect("scratch file");
        let o = select(&scratch, scratch.text(""));
        let Some(root) = o.session.root().map(|root| root.id) else {
            // The temp folder sits under a link on this machine: nothing to write.
            return;
        };
        let a = child(&o, "a.txt");
        crate::document_fs::swap_after_rename();
        let o = mutate(&scratch, o, Mutation::RenameFile, a, Some(root), "b.txt");
        let unconfirmed = Text::new(write::UNCONFIRMED);
        assert_eq!(o.session.mutation_notice(), Some(&unconfirmed));
    }

    /// Folders that exist on the way to a write follow the shown rule: inside a folder named
    /// `com0` a file is created as anywhere else, while `com0` as the new name is refused.
    #[cfg(windows)]
    #[test]
    fn existing_folders_on_the_way_follow_the_shown_rule() {
        let Some(scratch) = Scratch::new("shown") else {
            return;
        };
        scratch.dir("com0");
        scratch.dir(r"com0\proj");
        let outcome = select(&scratch, scratch.text(r"com0\proj"));
        let Some(root) = outcome.session.root().map(|root| root.id) else {
            // The temp folder sits under a link on this machine: nothing to write.
            return;
        };
        let o = mutate(
            &scratch,
            outcome,
            Mutation::CreateFile,
            root,
            None,
            "notes.txt",
        );
        assert_eq!(
            pt(o.session.mutation_notice()).as_deref(),
            Some("Arquivo criado.")
        );
        assert!(scratch.root.join(r"com0\proj\notes.txt").is_file());
        let o = mutate(&scratch, o, Mutation::CreateDirectory, root, None, "com0");
        assert_eq!(
            o.session.mutation_notice().map(Text::msg),
            Some(write::CHECK_NAME)
        );
        assert!(!scratch.root.join(r"com0\proj\com0").exists());
    }

    /// The remembered documents (D2c part B): a project with four files and an untitled
    /// document is remembered with its arrangement; the next launch restores it with one file
    /// changed (each of the three answers), one missing and one that had a draft.
    #[cfg(windows)]
    #[test]
    fn remembered_documents_restore_with_their_decisions() {
        use geppio_core::document::groups::Side;
        use geppio_core::workspace::{OpenTab, Selection};
        use std::sync::{Arc, Mutex};
        let (Some(project), Some(profile)) = (
            Scratch::new("restore-project"),
            Scratch::new("restore-profile"),
        ) else {
            return;
        };
        project.dir("src");
        std::fs::write(project.root.join("a.txt"), b"alpha\nbeta").unwrap();
        std::fs::write(project.root.join("src").join("b.md"), b"# b").unwrap();
        std::fs::write(project.root.join("c.css"), b"c{}").unwrap();
        std::fs::write(project.root.join("d.json"), b"{}").unwrap();
        let protected = [profile.root.clone()];
        let shared = |memory: &SharedMemory| Held {
            store: DirectoryStore::new(),
            memory: memory.clone(),
        };
        let tab = |relative: &str, dirty: bool, language: Option<&str>| {
            let path = project.text(relative);
            let (evidence, _) = crate::document_fs::read(&path).expect("readable");
            Some(OpenTab {
                path,
                hash: evidence.fingerprint,
                dirty,
                language: language.map(str::to_owned),
                selection: Selection {
                    start: 1,
                    end: 3,
                    top: 40,
                    left: 0,
                },
            })
        };
        let open = OpenTabs {
            tabs: vec![
                tab("a.txt", false, Some("Markdown")),
                None,
                tab(r"src\b.md", true, None),
                tab("c.css", false, None),
                tab("d.json", false, None),
            ],
            active: Some(2),
            arrangement: Some(TabArrangement {
                split: true,
                active: Side::Right,
                sides: [vec![0, 1, 3], vec![2, 4]],
                selected: [Some(0), Some(2)],
                pinned: vec![4],
            }),
        };
        let memory: SharedMemory = Arc::new(Mutex::new(Memory::new(
            Some(crate::testkit::real_profile(&profile.root)),
            None,
        )));
        let opened = run(
            Op::Select(Ok(project.text(""))),
            ExplorerSession::new(),
            shared(&memory),
            &protected,
            &open,
        );
        assert!(opened.session.root().is_some());
        let record = lock(&memory).state.record.clone();
        let names: Vec<String> = record.files.iter().map(|f| f.names.join("/")).collect();
        assert_eq!(names, ["a.txt", "src/b.md", "c.css", "d.json"]);
        assert_eq!((record.active, record.unsaved()), (1, 1));
        assert_eq!(
            record
                .arrangement
                .as_ref()
                .map(|a| (a.sides.clone(), a.selected, a.pinned.clone())),
            Some(([vec![0, 2], vec![1, 3]], [Some(0), Some(1)], vec![3]))
        );
        // A remembered file no document holds is bound for Explorer writes too
        // (`hasFileBinding`): renaming it is refused and nothing moves.
        let root_id = opened.session.root().map(|r| r.id).expect("root");
        let a_txt = opened
            .session
            .children(root_id)
            .and_then(|c| c.iter().find(|n| n.name == "a.txt"))
            .map(|n| n.id)
            .expect("a.txt listed");
        let opened = run(
            Op::Mutate {
                operation: Mutation::RenameFile,
                node: a_txt,
                parent: Some(root_id),
                name: "z.txt".to_owned(),
                bound: Vec::new(),
            },
            opened.session,
            opened.held,
            &protected,
            &open,
        );
        assert_eq!(
            opened.session.mutation_notice().map(Text::msg),
            Some(geppio_core::explorer::write::BOUND)
        );
        assert!(project.root.join("a.txt").exists());
        // Nothing is ever written into the project.
        let mut listed: Vec<String> = std::fs::read_dir(&project.root)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        listed.sort();
        assert_eq!(listed, ["a.txt", "c.css", "d.json", "src"]);

        // The next launch: c.css changed, d.json is gone.
        std::fs::write(project.root.join("c.css"), b"c{color:red}").unwrap();
        std::fs::remove_file(project.root.join("d.json")).unwrap();
        let reads = |memory: &SharedMemory, unsaved: usize| {
            let busy = run(
                Op::RestoreCheck,
                ExplorerSession::new(),
                shared(memory),
                &protected,
                &open,
            );
            // Open documents refuse the restoration ("Já há trabalho aberto…").
            assert!(busy.offer.is_none());
            let check = run(
                Op::RestoreCheck,
                busy.session,
                busy.held,
                &protected,
                &OpenTabs::default(),
            );
            let offer = check.offer.expect("the consent");
            assert_eq!(offer.unsaved, unsaved);
            let commit = run(
                Op::RestoreCommit(offer.project),
                check.session,
                check.held,
                &protected,
                &OpenTabs::default(),
            );
            assert!(commit.session.root().is_some());
            commit
        };
        let fresh = || -> SharedMemory {
            Arc::new(Mutex::new(Memory::new(
                Some(crate::testkit::real_profile(&profile.root)),
                None,
            )))
        };
        // "Cancelar restauração": nothing was remembered or written by the reads.
        let canceled = fresh();
        let commit = reads(&canceled, 1);
        let restoring = commit.restoring.clone().expect("the reads");
        let seen: Vec<(usize, bool)> = restoring
            .files
            .iter()
            .map(|f| (f.index, f.changed))
            .collect();
        assert_eq!(seen, [(0, false), (1, false), (2, true)]);
        assert_eq!(restoring.missing.iter().copied().collect::<Vec<_>>(), [3]);
        assert_eq!(lock(&canceled).state.record, record);
        assert_eq!(lock(&canceled).state.message, None);
        assert!(lock(&canceled).missing.is_none());

        // "Abrir versão atual": the changed file opens without its view.
        let current = fresh();
        let commit = reads(&current, 1);
        let restoring = commit.restoring.clone().expect("the reads");
        let done = run(
            Op::RestoreFinish(Box::new(restoring)),
            commit.session,
            commit.held,
            &protected,
            &OpenTabs::default(),
        );
        let restored = done.restored.expect("committed");
        let views: Vec<(usize, bool)> = restored.files.iter().map(|(f, v)| (f.index, *v)).collect();
        assert_eq!(views, [(0, true), (1, false), (2, false)]);
        let layout = restored.arrangement.expect("arrangement");
        assert_eq!(layout.sides, [vec![0, 2], vec![1]]);
        assert_eq!(
            (layout.active, layout.selected),
            (Side::Right, [Some(0), Some(1)])
        );
        assert_eq!(restored.active, Some(1));
        assert_eq!(
            pt(done.status.notice.as_ref()).as_deref(),
            Some(
                "1 aba indisponível não foi aberta. 1 arquivo alterado foi aberto pela decisão explícita. Rascunhos não salvos não foram recuperados; apenas o conteúdo atual do disco foi aberto."
            )
        );
        // The missing file stays remembered (and pinned) while the others are open again.
        let reopened = OpenTabs {
            tabs: vec![
                tab("a.txt", false, None),
                tab(r"src\b.md", false, None),
                tab("c.css", false, None),
            ],
            active: Some(0),
            arrangement: Some(TabArrangement {
                split: true,
                active: Side::Left,
                sides: [vec![0, 2], vec![1]],
                selected: [Some(0), Some(1)],
                pinned: vec![],
            }),
        };
        let generation = done.held.store.generation();
        let descriptor = done
            .held
            .store
            .descriptor()
            .map(|(p, c)| (p.to_owned(), c.to_owned()))
            .expect("root");
        let epoch = std::sync::atomic::AtomicU64::new(3);
        let (ok, status) =
            remember(&current, (generation, &epoch, 3), &descriptor, &reopened).expect("current");
        assert!(ok);
        assert_eq!(status.recovery.map(|r| r.tabs), Some(4));
        let kept = lock(&current).state.record.clone();
        assert_eq!(kept.files[3].names, ["d.json"]);
        assert_eq!(
            kept.arrangement.map(|a| (a.sides, a.pinned)),
            Some(([vec![0, 2], vec![1, 3]], vec![3]))
        );
        // A remember built for another grant is stale and writes nothing.
        assert!(
            remember(
                &current,
                (generation + 1, &epoch, 3),
                &descriptor,
                &reopened
            )
            .is_none()
        );
        // An Explorer operation started after the capture (the close's save): dropped too.
        epoch.store(4, std::sync::atomic::Ordering::SeqCst);
        assert!(remember(&current, (generation, &epoch, 3), &descriptor, &reopened).is_none());
        // The window close remembers with the drafts resolved.
        let closed = run(Op::Persist, done.session, done.held, &protected, &open);
        assert_eq!(closed.persisted, Some(true));
        assert_eq!(lock(&current).state.record.unsaved(), 0);

        // "Ignorar arquivo": the changed file stays closed and is not counted as missing.
        let skipped = fresh();
        // The close above resolved the drafts: none is remembered now.
        let commit = reads(&skipped, 0);
        let mut restoring = commit.restoring.clone().expect("the reads");
        restoring.files.retain(|f| f.index != 2);
        let done = run(
            Op::RestoreFinish(Box::new(restoring)),
            commit.session,
            commit.held,
            &protected,
            &OpenTabs::default(),
        );
        let restored = done.restored.expect("committed");
        assert_eq!(restored.files.len(), 2);
        assert_eq!(
            pt(done.status.notice.as_ref()).as_deref(),
            Some(
                "1 aba indisponível não foi aberta. Projeto e arquivos salvos restaurados. Desfazer e processos não são restaurados."
            )
        );
    }

    /// A remembered file renamed only in case is the same file; a folder swapped for a
    /// junction is not followed; a file that changes between the reads and the commit is
    /// missing; only the still-missing files stay bound; Cancel revokes the new grant.
    #[cfg(windows)]
    #[test]
    fn restorations_follow_the_explorer_checks() {
        use geppio_core::workspace::{OpenTab, Selection};
        use std::sync::{Arc, Mutex};
        let (Some(mut project), Some(profile)) = (
            Scratch::new("restore-edges"),
            Scratch::new("restore-edges-profile"),
        ) else {
            return;
        };
        project.dir("src");
        project.dir("other");
        std::fs::write(project.root.join("a.txt"), b"alpha").unwrap();
        std::fs::write(project.root.join("src").join("b.md"), b"# b").unwrap();
        std::fs::write(project.root.join("other").join("b.md"), b"# b").unwrap();
        std::fs::write(project.root.join("c.css"), b"c{}").unwrap();
        let protected = [profile.root.clone()];
        let shared = |memory: &SharedMemory| Held {
            store: DirectoryStore::new(),
            memory: memory.clone(),
        };
        let tab = |relative: &str| {
            let path = project.text(relative);
            let (evidence, _) = crate::document_fs::read(&path).expect("readable");
            Some(OpenTab {
                path,
                hash: evidence.fingerprint,
                dirty: false,
                language: None,
                selection: Selection::default(),
            })
        };
        let open = OpenTabs {
            tabs: vec![tab("a.txt"), tab(r"src\b.md"), tab("c.css")],
            active: Some(0),
            arrangement: None,
        };
        let memory: SharedMemory = Arc::new(Mutex::new(Memory::new(
            Some(crate::testkit::real_profile(&profile.root)),
            None,
        )));
        let opened = run(
            Op::Select(Ok(project.text(""))),
            ExplorerSession::new(),
            shared(&memory),
            &protected,
            &open,
        );
        assert_eq!(lock(&memory).state.record.files.len(), 3);
        drop(opened);
        std::fs::rename(project.root.join("a.txt"), project.root.join("A.TXT")).unwrap();
        std::fs::remove_dir_all(project.root.join("src")).unwrap();
        if !project.junction("src", "other") {
            return;
        }
        let reads = |memory: &SharedMemory| {
            let check = run(
                Op::RestoreCheck,
                ExplorerSession::new(),
                shared(memory),
                &protected,
                &OpenTabs::default(),
            );
            let offer = check.offer.expect("the consent");
            run(
                Op::RestoreCommit(offer.project),
                check.session,
                check.held,
                &protected,
                &OpenTabs::default(),
            )
        };
        let fresh: SharedMemory = Arc::new(Mutex::new(Memory::new(
            Some(crate::testkit::real_profile(&profile.root)),
            None,
        )));
        let commit = reads(&fresh);
        let restoring = commit.restoring.clone().expect("the reads");
        let seen: Vec<(usize, Vec<String>)> = restoring
            .files
            .iter()
            .map(|f| (f.index, f.names.clone()))
            .collect();
        assert_eq!(
            seen,
            [(0, vec!["A.TXT".to_owned()]), (2, vec!["c.css".to_owned()])]
        );
        assert_eq!(restoring.missing.iter().copied().collect::<Vec<_>>(), [1]);
        std::fs::write(project.root.join("c.css"), b"c{color:blue}").unwrap();
        let done = run(
            Op::RestoreFinish(Box::new(restoring)),
            commit.session,
            commit.held,
            &protected,
            &OpenTabs::default(),
        );
        let restored = done.restored.as_ref().expect("committed");
        let kept: Vec<usize> = restored.files.iter().map(|(f, _)| f.index).collect();
        assert_eq!(kept, [0]);
        assert_eq!(
            pt(done.status.notice.as_ref()).as_deref(),
            Some(
                "2 abas indisponíveis não foram abertas. Projeto e arquivos salvos restaurados. Desfazer e processos não são restaurados."
            )
        );
        {
            let mut memory = lock(&fresh);
            assert_eq!(
                memory
                    .missing
                    .as_ref()
                    .map(|m| m.indices.iter().copied().collect::<Vec<_>>()),
                Some(vec![1, 2])
            );
            // Only the files still missing are bound by the missing record.
            memory.state.record.files.clear();
            let bound = remembered_paths(&done.held.store, &memory, &[]);
            assert_eq!(bound.len(), 2);
            assert!(
                bound
                    .iter()
                    .all(|p| p.ends_with(r"src\b.md") || p.ends_with("c.css"))
            );
        }
        // "Cancelar restauração": the grant the reads created opens nothing again.
        let again: SharedMemory = Arc::new(Mutex::new(Memory::new(
            Some(crate::testkit::real_profile(&profile.root)),
            None,
        )));
        let commit = reads(&again);
        let root = commit.session.root().map(|r| r.id).expect("root");
        let mut held = commit.held;
        assert!(held.store.folder(root, &mut HostFs).is_ok());
        let (session, _) = restore_canceled(&mut held);
        assert!(session.root().is_none() && held.store.descriptor().is_none());
        assert_eq!(
            held.store.folder(root, &mut HostFs),
            Err(ExplorerError::Stale)
        );
    }

    /// `op` on the outcome `from`, with the operation's listings `listing`.
    #[cfg(windows)]
    fn listed_by(scratch: &Scratch, from: Outcome, op: Op, listing: &Listing) -> Outcome {
        agreeing(super::run(
            op,
            from.session,
            from.held,
            &[scratch.root.with_extension("profile")],
            &OpenTabs::default(),
            listing,
        ))
    }

    /// The names of folder `id`'s cached listing, with their ids.
    #[cfg(windows)]
    fn listing_of(outcome: &Outcome, id: NodeId) -> Option<Vec<(String, NodeId)>> {
        let nodes = outcome.session.children(id)?;
        Some(nodes.iter().map(|n| (n.name.to_string(), n.id)).collect())
    }

    /// Whether the panel says that a listing stopped.
    #[cfg(windows)]
    fn stopped_message(outcome: &Outcome) -> bool {
        outcome.session.error().map(Text::msg) == Some(ExplorerError::Canceled.message())
    }

    /// A folder of seven files listed in pages of two with a report every four entries: the
    /// hook reports at four; stopped at its sixth entry, at its last, shorter page, or at its
    /// only page in the application's sizes, the listing changes no held node or id (the
    /// folder stays collapsed, the grant holds what it held, no refusal shows under it), says
    /// so and reports its end after it reported; listed again, every entry is there, and a
    /// stopped listing of the open folder keeps its listing and its ids.
    #[cfg(windows)]
    #[test]
    fn a_listing_stopped_at_a_page_changes_nothing() {
        use crate::explorer_listing::{Progress, Report};
        let scratch = Scratch::new("pages").expect("scratch folder");
        scratch.dir("big");
        for i in 0..7 {
            scratch.file(&format!(r"big\f{i}.txt"));
        }
        let mut opened = select(&scratch, scratch.text(""));
        assert!(
            opened.session.root().is_some(),
            "the temp folder is grantable"
        );
        let big = child(&opened, "big");
        let held = opened.held.store.retained();
        let progress = std::sync::Arc::new(Progress::default());
        let toggle = Op::Toggle(big, NodeKind::Directory);
        let ended = |count| Report {
            ticket: 2,
            folder: big,
            count,
            ended: true,
        };
        let paged = || Listing::new(2, progress.clone()).sized(2, 4);
        for (stopping, last) in [
            // The third page (six entries), after the report at four.
            (paged().stopping_at(big, 6), Some(ended(4))),
            // The last, shorter page (seven entries).
            (paged().stopping_at(big, 7), Some(ended(4))),
            // The application's sizes: one page, no report.
            (Listing::new(2, progress.clone()).stopping_at(big, 7), None),
        ] {
            let stopped = listed_by(&scratch, opened, toggle.clone(), &stopping);
            assert!(stopping.ended_stopped());
            assert_eq!(progress.take(), last);
            assert!(!stopped.session.is_expanded(big));
            assert_eq!(listing_of(&stopped, big), None);
            assert_eq!(stopped.session.error_of(big), None);
            assert_eq!(stopped.held.store.retained(), held);
            assert!(stopped_message(&stopped));
            opened = stopped;
        }
        // A stopped operation lists nothing more.
        let stopping = Listing::new(2, progress.clone());
        stopping.stop();
        let after = listed_by(&scratch, opened, toggle.clone(), &stopping);
        assert_eq!(listing_of(&after, big), None);
        assert_eq!(progress.take(), None, "nothing was listed");
        // Listed in full: seven entries, a report at four, then its end.
        let full = Listing::new(3, progress.clone()).sized(2, 4);
        let listed = listed_by(&scratch, after, toggle, &full);
        assert!(!full.ended_stopped() && listed.session.is_expanded(big));
        assert_eq!(listed.session.error(), None);
        let before = listing_of(&listed, big).expect("listed");
        assert_eq!(before.len(), 7);
        let end = Report {
            ticket: 3,
            ..ended(7)
        };
        assert_eq!(progress.take(), Some(end));
        // Two more files; a refresh stopped in `big` keeps its listing and its ids.
        scratch.file(r"big\g0.txt");
        scratch.file(r"big\g1.txt");
        let refresh = Listing::new(4, progress.clone())
            .sized(2, 4)
            .stopping_at(big, 6);
        let kept = listed_by(&scratch, listed, Op::Refresh, &refresh);
        assert_eq!(listing_of(&kept, big), Some(before));
        assert!(kept.session.is_expanded(big));
        assert!(stopped_message(&kept));
    }

    /// Three open folders and one more file in each: a refresh stopped in the second keeps
    /// the new listings of the root and the first, and the previous ones of the others; every
    /// folder stays open and none shows a refusal.
    #[cfg(windows)]
    #[test]
    fn a_stopped_refresh_keeps_the_folders_it_finished() {
        let scratch = Scratch::new("refresh-stop").expect("scratch folder");
        for folder in ["a", "b", "c"] {
            scratch.dir(folder);
            for i in 0..3 {
                scratch.file(&format!(r"{folder}\f{i}.txt"));
            }
        }
        let mut outcome = select(&scratch, scratch.text(""));
        assert!(
            outcome.session.root().is_some(),
            "the temp folder is grantable"
        );
        let ids = ["a", "b", "c"].map(|name| child(&outcome, name));
        for id in ids {
            outcome = listed_by(
                &scratch,
                outcome,
                Op::Toggle(id, NodeKind::Directory),
                &listing(2),
            );
        }
        for name in ["new.txt", r"a\new.txt", r"b\new.txt", r"c\new.txt"] {
            scratch.file(name);
        }
        let refresh = listing(3).sized(2, 2).stopping_at(ids[1], 2);
        let refreshed = listed_by(&scratch, outcome, Op::Refresh, &refresh);
        let names = |id: NodeId| -> Vec<String> {
            let listed = listing_of(&refreshed, id).unwrap_or_default();
            listed.into_iter().map(|(name, _)| name).collect()
        };
        let root = refreshed.session.root().expect("root").id;
        assert!(names(root).contains(&"new.txt".to_owned()));
        assert!(
            names(ids[0]).contains(&"new.txt".to_owned()),
            "a was listed"
        );
        assert_eq!(
            names(ids[1]),
            ["f0.txt", "f1.txt", "f2.txt"],
            "b kept its listing"
        );
        assert_eq!(
            names(ids[2]),
            ["f0.txt", "f1.txt", "f2.txt"],
            "c was not reached"
        );
        assert!(ids.iter().all(|id| refreshed.session.is_expanded(*id)));
        assert!(refreshed.session.errors().next().is_none());
        assert!(refresh.ended_stopped() && stopped_message(&refreshed));
    }

    /// A restoration whose operation was stopped (the window's close) looks up no remembered
    /// file: it is refused, its new grant revoked, and nothing opens; the same restoration
    /// not stopped finds both files.
    #[cfg(windows)]
    #[test]
    fn a_stopped_restoration_opens_nothing() {
        use geppio_core::workspace::{OpenTab, Selection};
        use std::sync::{Arc, Mutex};
        let (Some(project), Some(profile)) = (
            Scratch::new("restore-stop"),
            Scratch::new("restore-stop-profile"),
        ) else {
            return;
        };
        project.dir("src");
        std::fs::write(project.root.join("a.txt"), b"alpha").unwrap();
        std::fs::write(project.root.join(r"src\b.md"), b"# b").unwrap();
        let protected = [profile.root.clone()];
        let tab = |relative: &str| {
            let path = project.text(relative);
            let (evidence, _) = crate::document_fs::read(&path).expect("readable");
            Some(OpenTab {
                path,
                hash: evidence.fingerprint,
                dirty: false,
                language: None,
                selection: Selection::default(),
            })
        };
        let open = OpenTabs {
            tabs: vec![tab("a.txt"), tab(r"src\b.md")],
            active: Some(0),
            arrangement: None,
        };
        let memory: SharedMemory = Arc::new(Mutex::new(Memory::new(
            Some(crate::testkit::real_profile(&profile.root)),
            None,
        )));
        let held = || Held {
            store: DirectoryStore::new(),
            memory: memory.clone(),
        };
        let select = Op::Select(Ok(project.text("")));
        drop(run(
            select,
            ExplorerSession::new(),
            held(),
            &protected,
            &open,
        ));
        assert_eq!(lock(&memory).state.record.files.len(), 2);
        let commit = |listing: &Listing| {
            let none = OpenTabs::default();
            let check = run(
                Op::RestoreCheck,
                ExplorerSession::new(),
                held(),
                &protected,
                &none,
            );
            let offer = check.offer.expect("the consent");
            let op = Op::RestoreCommit(offer.project);
            agreeing(super::run(
                op,
                check.session,
                check.held,
                &protected,
                &none,
                listing,
            ))
        };
        let stopped = listing(5);
        stopped.stop();
        let refused = commit(&stopped);
        assert!(refused.restoring.is_none());
        assert!(refused.held.store.descriptor().is_none(), "the grant went");
        assert!(refused.session.root().is_none());
        assert_eq!(
            refused.session.error().map(Text::msg),
            Some(workspace::REFUSED)
        );
        let reads = commit(&listing(6));
        let restoring = reads.restoring.expect("the reads");
        assert_eq!(restoring.files.len(), 2);
        assert!(restoring.missing.is_empty());
    }

    /// The host's `lstat` gives a folder's and a file's kind, their single link and the
    /// identity the identity query gives for the same object; nothing at the path is refused
    /// for an inspection and gone for a listed entry.
    #[cfg(windows)]
    #[test]
    fn the_host_gives_kind_links_and_the_identity_query_s_identity() {
        let scratch = Scratch::new("one-open").expect("scratch folder");
        scratch.dir("sub");
        scratch.file("a.txt");
        for (name, kind) in [("sub", StatKind::Directory), ("a.txt", StatKind::File)] {
            let path = scratch.text(name);
            let stat = HostFs.lstat(&path).expect("an object");
            let id = geppio_platform::file_identity(&verbatim(&path).unwrap()).unwrap();
            assert_eq!(stat.kind, kind, "{name}");
            assert_eq!(stat.links, 1, "{name}");
            assert_eq!(stat.identity, crate::host_fs::file_id(id), "{name}");
        }
        // Nothing at the path: refused for an inspection, gone for a listed entry.
        let missing = scratch.text("missing.txt");
        assert_eq!(HostFs.lstat(&missing), Err(ExplorerError::Unavailable));
        assert_eq!(HostFs.lstat_entry(&missing), Ok(None));
    }

    /// A junction and a symbolic link answer for themselves, as links that are never
    /// followed: their identity is their own, not their target's; the listing shows them
    /// blocked. The symbolic link needs the right to make one, so it is checked only where
    /// the system lets the test make it, and the test says when it could not.
    #[cfg(windows)]
    #[test]
    fn links_answer_for_themselves_and_are_never_followed() {
        let mut scratch = Scratch::new("one-open-links").expect("scratch folder");
        scratch.dir("target");
        scratch.file(r"target\a.txt");
        assert!(
            scratch.junction("junction", "target"),
            "mklink /J must succeed"
        );
        let link = std::os::windows::fs::symlink_file(
            scratch.root.join(r"target\a.txt"),
            scratch.root.join("symlink.txt"),
        )
        .is_ok();
        let target = HostFs.lstat(&scratch.text("target")).unwrap();
        let junction = HostFs.lstat(&scratch.text("junction")).unwrap();
        assert_eq!(junction.kind, StatKind::Link);
        assert_ne!(junction.identity, target.identity, "not followed");
        if !link {
            eprintln!(
                "links_answer_for_themselves_and_are_never_followed: the symbolic link was not \
                 checked (no right to make one here)"
            );
        }
        if link {
            let file = HostFs.lstat(&scratch.text(r"target\a.txt")).unwrap();
            let symlink = HostFs.lstat(&scratch.text("symlink.txt")).unwrap();
            assert_eq!(symlink.kind, StatKind::Link);
            assert_ne!(symlink.identity, file.identity, "not followed");
        }
        let listed = select(&scratch, scratch.text(""));
        let kinds = children(&listed);
        assert!(kinds.contains(&("junction".to_owned(), NodeKind::Blocked)));
        if link {
            assert!(kinds.contains(&("symlink.txt".to_owned(), NodeKind::Blocked)));
            let _ = std::fs::remove_file(scratch.root.join("symlink.txt"));
        }
    }

    /// A file with two links is listed blocked and never opened: its inspection demands one
    /// link.
    #[cfg(windows)]
    #[test]
    fn a_file_with_two_links_is_blocked() {
        let scratch = Scratch::new("one-open-hard").expect("scratch folder");
        scratch.file("a.txt");
        std::fs::hard_link(scratch.root.join("a.txt"), scratch.root.join("b.txt"))
            .expect("a second link");
        let stat = HostFs.lstat(&scratch.text("a.txt")).unwrap();
        assert_eq!((stat.kind, stat.links), (StatKind::File, 2));
        let listed = select(&scratch, scratch.text(""));
        assert_eq!(
            children(&listed),
            [
                ("a.txt".to_owned(), NodeKind::Blocked),
                ("b.txt".to_owned(), NodeKind::Blocked)
            ]
        );
        assert_eq!(
            store::inspect(&scratch.text("a.txt"), Expect::File, &mut HostFs).map(drop),
            Err(ExplorerError::Unsupported)
        );
    }

    /// The host calls, with an entry removed right after the enumeration named it, before
    /// the listing inspects it.
    #[cfg(windows)]
    struct Vanishing<'a> {
        folder: &'a Path,
        gone: &'static str,
    }

    #[cfg(windows)]
    impl ExplorerFs for Vanishing<'_> {
        type Dir = <HostFs as ExplorerFs>::Dir;
        fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
            HostFs.lstat(path)
        }
        fn lstat_entry(&mut self, path: &str) -> Result<Option<Stat>, ExplorerError> {
            HostFs.lstat_entry(path)
        }
        fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
            HostFs.realpath(path)
        }
        fn open_dir(&mut self, path: &str) -> Result<Self::Dir, ExplorerError> {
            HostFs.open_dir(path)
        }
        fn next_entry(
            &mut self,
            dir: &mut Self::Dir,
        ) -> Option<Result<geppio_fs::ListedName, ExplorerError>> {
            let entry = HostFs.next_entry(dir)?;
            if entry
                .as_ref()
                .is_ok_and(|name| name.as_str() == Some(self.gone))
            {
                std::fs::remove_file(self.folder.join(self.gone)).expect("the entry removed");
            }
            Some(entry)
        }
    }

    /// An entry gone between the enumeration and its inspection is skipped: the folder
    /// lists without it, and it takes no id. A stopped operation's host never takes a stop
    /// for an entry gone: the listing ends as stopped.
    #[cfg(windows)]
    #[test]
    fn an_entry_gone_before_its_inspection_is_skipped_and_a_stop_is_not() {
        let scratch = Scratch::new("vanishing").expect("scratch folder");
        for name in ["a.txt", "b.txt", "c.txt"] {
            scratch.file(name);
        }
        let mut store = DirectoryStore::new();
        let root = store.select(&scratch.text(""), &mut HostFs).unwrap().id;
        let mut fs = Vanishing {
            folder: &scratch.root,
            gone: "b.txt",
        };
        let listed = store.list(root, root, &mut fs).expect("listed without it");
        let names: Vec<&str> = listed.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, ["a.txt", "c.txt"]);
        assert_eq!(store.retained(), 3);
        assert_eq!(store.counts_agree(), Ok(()));
        // Stopped: an entry gone reads as stopped, never as gone.
        let stopped = listing(9);
        stopped.stop();
        let mut paged = stopped.fs(Some(root));
        assert_eq!(
            paged.lstat_entry(&scratch.text("b.txt")),
            Err(ExplorerError::Canceled)
        );
        assert_eq!(
            store.list_in_pages(root, root, 1, &mut paged),
            Err(ExplorerError::Canceled)
        );
        assert_eq!(store.retained(), 3, "a stop changes nothing");
        assert_eq!(store.counts_agree(), Ok(()));
    }

    /// The work of a refresh of the root and three open folders, each of which gained a file,
    /// with `held` more files held in a folder listed and then closed (not listed again): what
    /// the grant looked at, and what the session's index placed and copied. The refresh's
    /// session is a copy of the one shown, as the window hands it over.
    #[cfg(windows)]
    fn refresh_work(held: usize) -> (usize, geppio_core::explorer::session::SessionWork) {
        const OPEN: [&str; 3] = ["open1", "open2", "open3"];
        let scratch = Scratch::new("refresh-work").expect("scratch folder");
        for folder in OPEN {
            scratch.dir(folder);
            for i in 0..3 {
                scratch.file(&format!(r"{folder}\f{i}.txt"));
            }
        }
        scratch.dir("closed");
        for i in 0..held {
            scratch.file(&format!(r"closed\f{i:05}.txt"));
        }
        let profile = [scratch.root.with_extension("profile")];
        let step = |from: Outcome, op: Op| {
            run(op, from.session, from.held, &profile, &OpenTabs::default())
        };
        let mut outcome = select(&scratch, scratch.text(""));
        let closed = child(&outcome, "closed");
        let open: Vec<NodeId> = OPEN.iter().map(|name| child(&outcome, name)).collect();
        for folder in open.iter().copied().chain([closed]) {
            outcome = step(outcome, Op::Toggle(folder, NodeKind::Directory));
        }
        let mut shown = outcome.session.clone();
        shown.toggle(
            closed,
            NodeKind::Directory,
            &mut MemoryBridge(&mut DirectoryStore::new()),
        );
        assert!(!shown.is_expanded(closed) && shown.children(closed).is_some());
        // One more file in each open folder; the refresh lists the root and them alone.
        for folder in OPEN {
            scratch.file(&format!(r"{folder}\new.txt"));
        }
        let mut grant = outcome.held;
        grant.store.take_visited();
        shown.take_work();
        let mut refreshed = run(
            Op::Refresh,
            shown.clone(),
            grant,
            &profile,
            &OpenTabs::default(),
        );
        for folder in &open {
            assert_eq!(refreshed.session.children(*folder).map(<[_]>::len), Some(4));
        }
        assert_eq!(refreshed.held.store.retained(), 1 + 4 + 3 * 4 + held);
        drop(shown);
        (
            refreshed.held.store.take_visited(),
            refreshed.session.take_work(),
        )
    }

    /// A refresh of K open folders costs those folders, whatever the tree holds besides, at 10
    /// held files as at 3,000: the grant looks at the root's children (4 held, 4 listed) and at
    /// each open folder's (3 held, 4 listed); the session's index places the three new listings
    /// (4 nodes each) and is copied once for the whole refresh, not once per listing (the
    /// window's copy shares it until the first change).
    #[cfg(windows)]
    #[test]
    fn a_refresh_costs_its_folders_not_the_whole_tree() {
        let small = refresh_work(10);
        let large = refresh_work(3_000);
        assert_eq!(small, large, "the same work at 3,000 held files as at 10");
        let (visited, index) = small;
        assert_eq!(visited, (4 + 4) + 3 * (3 + 4));
        assert_eq!((index.indexed, index.copies), (3 * 4, 1));
    }

    /// A write's checks list its folder in the operation's pages: a stopped operation (the
    /// window's close) writes nothing, and its notice says that the listing stopped.
    #[cfg(windows)]
    #[test]
    fn a_stopped_operation_lists_no_folder_for_a_write_and_writes_nothing() {
        let scratch = Scratch::new("write-stopped").expect("scratch folder");
        scratch.file("a.txt");
        let selected = select(&scratch, scratch.text(""));
        let root = selected.session.root().expect("root").id;
        let stopped = listing(7);
        stopped.stop();
        let op = Op::Mutate {
            operation: Mutation::CreateFile,
            node: root,
            parent: None,
            name: "new.txt".to_owned(),
            bound: Vec::new(),
        };
        let profile = [scratch.root.with_extension("profile")];
        let outcome = agreeing(super::run(
            op,
            selected.session,
            selected.held,
            &profile,
            &OpenTabs::default(),
            &stopped,
        ));
        assert!(!scratch.root.join("new.txt").exists(), "nothing written");
        let notice = outcome.session.mutation_notice().map(Text::msg);
        assert_eq!(notice, Some(ExplorerError::Canceled.message()));
        assert!(stopped.ended_stopped());
    }

    /// The message of a write refused at the ceiling, and at the depth, by its id with the
    /// number the formatter writes, in both languages.
    #[cfg(windows)]
    #[track_caller]
    fn says(outcome: &Outcome, msg: Msg, number: usize) {
        let notice = outcome
            .session
            .mutation_notice()
            .expect("the write's notice");
        assert_eq!(notice.msg(), msg);
        for locale in [crate::i18n::Locale::PtBr, crate::i18n::Locale::En] {
            let n = geppio_i18n::number(locale, number as u64);
            assert_eq!(
                notice.render(locale),
                geppio_i18n::format(locale, msg, &[&n])
            );
        }
    }

    /// A creation that would pass the ceiling is refused before anything is written, and so
    /// is one in a folder at the depth; each says why, with its number.
    #[cfg(windows)]
    #[test]
    fn a_creation_at_the_ceiling_or_the_depth_says_why() {
        use geppio_core::explorer::limits::{DEPTH, TOTAL};
        let scratch = Scratch::new("write-limits").expect("scratch folder");
        scratch.file("a.txt");
        scratch.file("b.txt");
        let profile = [scratch.root.with_extension("profile")];
        // A grant that holds three nodes at most: the root and its two files fill it.
        let small = Held {
            store: DirectoryStore::new().with_ceiling(3),
            ..held()
        };
        let path = Ok(scratch.text(""));
        let none = OpenTabs::default();
        let full = run(
            Op::Select(path),
            ExplorerSession::new(),
            small,
            &profile,
            &none,
        );
        assert_eq!(full.held.store.retained(), 3);
        let root = full.session.root().expect("root").id;
        let refused = mutate(&scratch, full, Mutation::CreateFile, root, None, "c.txt");
        assert!(!scratch.root.join("c.txt").exists(), "nothing written");
        says(&refused, Msg::ExplorerErrorLimit, TOTAL);
        // A chain of folders down to the depth, each listed.
        let deep: Vec<String> = (0..DEPTH).map(|level| format!("d{level}")).collect();
        scratch.dir(&deep.join("\\"));
        let mut outcome = select(&scratch, scratch.text(""));
        let mut folder = outcome.session.root().expect("root").id;
        let mut parent = None;
        for name in &deep {
            let id = outcome
                .session
                .children(folder)
                .and_then(|nodes| nodes.iter().find(|node| node.name == *name))
                .map(|node| node.id)
                .expect("the next level is listed");
            outcome = run(
                Op::Toggle(id, NodeKind::Directory),
                outcome.session,
                outcome.held,
                &profile,
                &none,
            );
            (parent, folder) = (Some(folder), id);
        }
        let refused = mutate(
            &scratch,
            outcome,
            Mutation::CreateFile,
            folder,
            parent,
            "x.txt",
        );
        says(&refused, Msg::ExplorerErrorDepth, DEPTH - 1);
    }

    /// A folder whose listing would pass the byte budget is refused, and so is a creation
    /// that would pass it, before anything is written; both say why, in both languages.
    #[cfg(windows)]
    #[test]
    fn a_folder_or_a_creation_past_the_byte_budget_says_so() {
        let scratch = Scratch::new("write-bytes").expect("scratch folder");
        scratch.file("a.txt");
        scratch.file("b.txt");
        let profile = [scratch.root.with_extension("profile")];
        let none = OpenTabs::default();
        let whole = select(&scratch, scratch.text("")).held.store.held_bytes();
        let budget = |bytes: usize| Held {
            store: DirectoryStore::new().with_byte_budget(bytes),
            ..held()
        };
        let says_size = |text: Option<Text>| {
            let text = text.expect("a message");
            assert_eq!(text.msg(), Msg::ExplorerErrorSize);
            for locale in [crate::i18n::Locale::PtBr, crate::i18n::Locale::En] {
                assert_eq!(
                    text.render(locale),
                    geppio_i18n::text(locale, Msg::ExplorerErrorSize)
                );
            }
        };
        // One byte short: the root's listing is refused, shown under the root.
        let path = || Ok(scratch.text(""));
        let short = run(
            Op::Select(path()),
            ExplorerSession::new(),
            budget(whole - 1),
            &profile,
            &none,
        );
        let root = short.session.root().expect("root").id;
        assert_eq!(short.session.error_of(root), Some(ExplorerError::Size));
        says_size(short.session.error_of(root).map(ExplorerError::text));
        assert_eq!(short.held.store.retained(), 1);
        // Exactly enough: the folder lists, and a creation, which needs more, is refused.
        let full = run(
            Op::Select(path()),
            ExplorerSession::new(),
            budget(whole),
            &profile,
            &none,
        );
        let root = full.session.root().expect("root").id;
        assert_eq!(full.session.children(root).map(<[_]>::len), Some(2));
        let refused = mutate(&scratch, full, Mutation::CreateFile, root, None, "c.txt");
        assert!(!scratch.root.join("c.txt").exists(), "nothing written");
        says_size(refused.session.mutation_notice().cloned());
    }

    /// A creation counts exactly what the new file will hold: with one byte less it is refused
    /// before anything is written; with just enough it is written and joins the tree.
    #[cfg(windows)]
    #[test]
    fn a_creation_that_fits_to_the_byte_is_written_and_registered() {
        use geppio_core::explorer::limits::NODE_BYTES;
        let scratch = Scratch::new("write-exact").expect("scratch folder");
        scratch.file("a.txt");
        let profile = [scratch.root.with_extension("profile")];
        let whole = select(&scratch, scratch.text("")).held.store.held_bytes();
        let name = "c.txt";
        let enough = whole + name.len() + NODE_BYTES;
        let create_with = |budget: usize| {
            let tight = Held {
                store: DirectoryStore::new().with_byte_budget(budget),
                ..held()
            };
            let listed = run(
                Op::Select(Ok(scratch.text(""))),
                ExplorerSession::new(),
                tight,
                &profile,
                &OpenTabs::default(),
            );
            let root = listed.session.root().expect("root").id;
            assert_eq!(listed.session.children(root).map(<[_]>::len), Some(1));
            let outcome = mutate(&scratch, listed, Mutation::CreateFile, root, None, name);
            (outcome, root)
        };
        let (refused, _) = create_with(enough - 1);
        assert!(!scratch.root.join(name).exists(), "nothing written");
        let notice = refused.session.mutation_notice().map(Text::msg);
        assert_eq!(notice, Some(Msg::ExplorerErrorSize));
        let (made, root) = create_with(enough);
        assert!(scratch.root.join(name).is_file());
        assert_eq!(made.held.store.held_bytes(), enough);
        assert_eq!(made.session.children(root).map(<[_]>::len), Some(2));
        assert_eq!(made.held.store.counts_agree(), Ok(()));
    }
}
