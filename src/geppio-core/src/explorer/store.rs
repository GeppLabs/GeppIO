//! `DirectoryStore`: the per-window, memory-only navigation grant.
//!
//! Native paths and identity chains stay here; callers only see [`ExplorerNode`] metadata.
//! Every operating-system call goes through [`ExplorerFs`] in a fixed order, so the
//! host implements four calls and nothing else; three more have defaults:
//! [`ExplorerFs::lstat_entry`] tells a listed entry that is gone from one that fails,
//! [`ExplorerFs::page`] hears a listing's progress after each page of entries and may stop
//! it, and [`ExplorerFs::changed`] tells when a folder last changed. Each operation runs to
//! completion with exclusive access (`&mut self`), so the current-grant and same-object
//! guards across asynchronous waits always hold here; the identity-chain comparisons remain.
//!
//! Held nodes are kept by the folder that listed them, so a listing, a write's checks and
//! the registration of what a write made touch their folder and what they replace, never every
//! held node.
//!
//! A listing is kept with the change time its folder had before the first entry was read, when
//! that time was already settled. Before a write, the folder is listed again unless it still has
//! that time ([`DirectoryStore::current`]).
//!
//! Parts: the host's calls and the inspection of a path (`inspect`), what the grant holds and
//! the paths and chains built from it (`held`), the writes (`mutation`), and a file the
//! application replaced (`replaced`).

mod held;
mod inspect;
mod mutation;
mod replaced;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use geppio_fs::name as names;
use geppio_fs::path::native as paths;

use super::grant::RootGrant;
use super::identity::FileId;
use super::limits::{DEPTH, ExplorerError, HELD_BYTES, PAGE, TOTAL};
use super::listed::Listed;
use super::listing::{Admit, admit, classify};
use super::name::EntryName;
use super::{ExplorerNode, NodeId, NodeKind};
use crate::host::Expect;

use held::{HeldNode, HeldNodes, Holds};
use inspect::changed;

pub use inspect::{Changed, Evidence, ExplorerFs, Flow, inspect};
pub use mutation::{Authorized, MutationTarget, Registered, WriteRefusal, Written};

/// An entry admitted while its folder lists. Nothing of it joins the grant before the listing
/// is committed, so a stopped or refused one leaves nothing behind.
struct Candidate {
    name: EntryName,
    identity: FileId,
    kind: NodeKind,
}

/// The navigation grant: at most one selected root and the nodes listed below it.
#[derive(Clone, Debug, Default)]
pub struct DirectoryStore {
    held: HeldNodes,
    generation: u64,
    issued: u64,
    /// The ceiling a test set ([`Self::with_ceiling`]); [`TOTAL`] otherwise.
    ceiling: Option<usize>,
    /// The byte budget a test set ([`Self::with_byte_budget`]); [`HELD_BYTES`] otherwise.
    budget: Option<usize>,
    /// The held nodes the listings' commits and the registrations looked at, for the counted
    /// tests.
    #[cfg(feature = "test-support")]
    visited: usize,
}

/// The nodes a revocation released ([`DirectoryStore::revoke_releasing`]): dropping them frees
/// their memory, which the caller may do where it costs nothing visible.
#[derive(Debug, Default)]
pub struct Released {
    _held: HeldNodes,
}

impl DirectoryStore {
    /// An empty grant.
    pub fn new() -> Self {
        Self::default()
    }

    /// The selected root's metadata (`snapshot`).
    pub fn snapshot(&self) -> Option<&ExplorerNode> {
        self.held.root().map(|root| &root.node)
    }

    /// The selected root's path and identity chain (`descriptor`): a restoration witness,
    /// never an authorization by itself.
    pub fn descriptor(&self) -> Option<(&str, &str)> {
        self.held
            .root()
            .map(|root| (root.at.path.as_str(), root.at.chain.as_str()))
    }

    /// Advances on every revocation (`guard()`): work started under an older generation is
    /// stale.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Retained metadata nodes, root and blocked entries included (the [`TOTAL`] ceiling).
    pub fn retained(&self) -> usize {
        self.held.total().nodes
    }

    /// The ceiling of held nodes: [`TOTAL`], or the one a test set.
    fn ceiling(&self) -> usize {
        self.ceiling.unwrap_or(TOTAL)
    }

    /// The budget of held bytes: [`HELD_BYTES`], or the one a test set.
    fn budget(&self) -> usize {
        self.budget.unwrap_or(HELD_BYTES)
    }

    /// The refusal of a grant that would hold `held` in all: past the ceiling
    /// ([`ExplorerError::Limit`]) or past the byte budget ([`ExplorerError::Size`]).
    fn past(&self, held: Holds) -> Option<ExplorerError> {
        if held.nodes > self.ceiling() {
            Some(ExplorerError::Limit)
        } else if held.bytes > self.budget() {
            Some(ExplorerError::Size)
        } else {
            None
        }
    }

    /// Drops the grant and every node (`revoke`).
    pub fn revoke(&mut self) {
        drop(self.revoke_releasing());
    }

    /// [`Self::revoke`], handing the released nodes to the caller, who drops them where it
    /// costs nothing visible (off the interface's thread). The grant is revoked at once.
    pub fn revoke_releasing(&mut self) -> Released {
        self.generation += 1;
        Released {
            _held: self.held.release(),
        }
    }

    /// One fresh id, in order of creation.
    fn issue(&mut self) -> NodeId {
        self.issued += 1;
        NodeId(self.issued)
    }

    /// Selects `path` as the root (`select`), replacing the previous grant only once the new
    /// one is inspected. The root is named after its last component; a volume has none and
    /// shows [`ExplorerNode::label`].
    pub fn select(
        &mut self,
        path: &str,
        fs: &mut impl ExplorerFs,
    ) -> Result<ExplorerNode, ExplorerError> {
        let evidence = inspect(path, Expect::Directory, fs)?;
        self.revoke();
        let node = ExplorerNode {
            id: self.issue(),
            name: paths::basename(path).into(),
            kind: NodeKind::Directory,
        };
        self.held = HeldNodes::of(node.clone(), evidence);
        Ok(node)
    }

    /// `target`: a held node of the current root, not blocked, inside the root, whose
    /// native identity chain is unchanged. Its path is inspected whole at each call: nothing
    /// is taken from an earlier one.
    fn target(
        &self,
        root: NodeId,
        id: NodeId,
        fs: &mut impl ExplorerFs,
    ) -> Result<HeldNode<'_>, ExplorerError> {
        let selected = self.held.root_named(root).ok_or(ExplorerError::Stale)?;
        let held = self.held.node(id).ok_or(ExplorerError::Stale)?;
        let expect = match held.kind() {
            NodeKind::Blocked => return Err(ExplorerError::Unsupported),
            NodeKind::Unavailable => return Err(ExplorerError::Unavailable),
            NodeKind::File => Expect::File,
            NodeKind::Directory => Expect::Directory,
        };
        if !paths::inside(&selected.at.path, held.path()) {
            return Err(ExplorerError::Unsupported);
        }
        let actual = inspect(held.path(), expect, fs)?;
        if held.chain() != actual.chain {
            return Err(ExplorerError::Stale);
        }
        Ok(held)
    }

    /// The native path of a held, revalidated file node (`file`), for the document owner.
    pub fn file(
        &self,
        root: NodeId,
        id: NodeId,
        fs: &mut impl ExplorerFs,
    ) -> Result<String, ExplorerError> {
        self.file_evidence(root, id, fs).map(|(path, _)| path)
    }

    /// The native path and frozen identity chain of a held, revalidated file node: a read
    /// through the grant checks its handle against the chain's leaf.
    pub fn file_evidence(
        &self,
        root: NodeId,
        id: NodeId,
        fs: &mut impl ExplorerFs,
    ) -> Result<(String, String), ExplorerError> {
        let held = self.target(root, id, fs)?;
        if held.kind() != NodeKind::File {
            return Err(ExplorerError::Unsupported);
        }
        let Evidence { path, chain } = held.into_evidence();
        Ok((path, chain))
    }

    /// The revalidated native path of the selected root (`folder`), for host-side owners.
    pub fn folder(&self, root: NodeId, fs: &mut impl ExplorerFs) -> Result<String, ExplorerError> {
        Ok(self.target(root, root, fs)?.into_evidence().path)
    }

    /// A copy of the grant that carries the selected root's node only, with this grant's
    /// generation ([`RootGrant`]). Its cost does not grow with the listed nodes.
    pub fn root_grant(&self) -> RootGrant {
        RootGrant::new(DirectoryStore {
            held: self.held.root_only(),
            generation: self.generation,
            issued: self.issued,
            ..DirectoryStore::default()
        })
    }

    /// Releases the current root (`release`); any other id is stale.
    pub fn release(&mut self, root: NodeId) -> Result<(), ExplorerError> {
        if self.held.root_named(root).is_none() {
            return Err(ExplorerError::Stale);
        }
        self.revoke();
        Ok(())
    }

    /// Lists the immediate children of a held folder (`list`).
    ///
    /// The folder must be inside the root and unchanged, and above [`DEPTH`]
    /// ([`ExplorerError::Depth`]); the host is told its identity, and lists no other folder
    /// that took its path. Entries are admitted with [`admit`] before their `lstat`,
    /// so `.git` is never inspected, the first refused name refuses everything, and
    /// enumeration stops there; an entry gone before its `lstat` is skipped
    /// ([`ExplorerFs::lstat_entry`]), and one that the system gives no access to is listed by
    /// its name alone ([`NodeKind::Unavailable`]). A folder may hold any number of entries.
    /// After every [`PAGE`] admitted entries, and after the last shorter page, the listing is
    /// refused ([`ExplorerError::Limit`]) when the nodes held outside the folder's subtree plus
    /// the entries admitted so far pass the ceiling ([`TOTAL`]); otherwise the host hears how
    /// many were admitted ([`ExplorerFs::page`]) and may stop the listing. After a final
    /// revalidation of the folder, a listing that names an entry twice is refused
    /// ([`ExplorerError::Unsupported`]). Unchanged entries (same name, identity and kind)
    /// keep their ids; the previous children that are not listed again with their ids are
    /// dropped with everything held below them, and the listing is refused when what stays
    /// below the children it keeps would take the grant past the ceiling. The listing is
    /// committed whole and sorted at its end; a refused or stopped listing changes no held
    /// node or id (the counter of ids still advances for the entries it inspected). The answer
    /// is the grant's own listing, shared; when nothing changed, it is the one held before.
    /// The folder's change time is read before the first entry and kept with the listing when it
    /// was already settled ([`Changed::settled`]): while the folder still has that time, nothing
    /// changed there since, a change made while it listed included.
    pub fn list(
        &mut self,
        root: NodeId,
        id: NodeId,
        fs: &mut impl ExplorerFs,
    ) -> Result<Arc<Listed>, ExplorerError> {
        self.list_in_pages(root, id, PAGE, fs)
    }

    /// [`Self::list`] in pages of `page` admitted entries (at least one) instead of
    /// [`PAGE`]: tests list in smaller pages; the application lists in pages of [`PAGE`].
    pub fn list_in_pages(
        &mut self,
        root: NodeId,
        id: NodeId,
        page: usize,
        fs: &mut impl ExplorerFs,
    ) -> Result<Arc<Listed>, ExplorerError> {
        let page = page.max(1);
        let parent = self.target(root, id, fs)?;
        if parent.kind() != NodeKind::Directory {
            return Err(ExplorerError::Unsupported);
        }
        if parent.depth() >= DEPTH {
            return Err(ExplorerError::Depth);
        }
        let Evidence { path, chain } = parent.into_evidence();
        // The identity just checked: the folder opened to list is held to the same one.
        let expected = FileId::first_of(&chain).ok_or(ExplorerError::Stale)?;
        // The listing replaces the folder's subtree: what is held outside it stays, and each
        // admitted entry is one more node; the commit adds what stays below the children it
        // keeps.
        let mut held = self.outside(id)?;
        // The fresh id of the n-th admitted entry (from 0) is `first + n + 1`.
        let first = self.issued;
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut child = paths::descendant_prefix(&path);
        let base = child.len();
        let settled = changed(&path, &chain, fs).filter(|now| now.settled);
        let as_of = settled.map(|now| now.at);
        let mut dir = fs.open_dir(&path, expected)?;
        while let Some(entry) = fs.next_entry(&mut dir) {
            let raw = entry?;
            let Admit::Inspect(name) = admit(&raw)? else {
                continue;
            };
            child.truncate(base);
            child.push_str(name);
            // An entry gone since its folder named it is skipped; a stop is never swallowed.
            let Some(stat) = fs.lstat_entry(&mut dir, &child)? else {
                continue;
            };
            self.issued += 1;
            held = held.and(Holds::one(name));
            candidates.push(Candidate {
                name: name.into(),
                kind: classify(stat.kind, stat.links),
                identity: stat.identity,
            });
            if candidates.len().is_multiple_of(page) {
                at_page(self.past(held), candidates.len(), fs)?;
            }
        }
        if !candidates.len().is_multiple_of(page) {
            at_page(self.past(held), candidates.len(), fs)?;
        }
        drop(dir);
        self.target(root, id, fs)?;
        self.commit(id, first, candidates, as_of)
    }

    /// The listing held for a folder of the current root, as everybody shares it: what its last
    /// listing found, with what the application's own writes made since. Nothing is read.
    pub fn listing(&self, root: NodeId, id: NodeId) -> Option<Arc<Listed>> {
        self.held.root_named(root)?;
        self.held.listing(id).cloned()
    }

    /// What the grant holds outside folder `id`'s subtree, the folder itself included.
    fn outside(&self, id: NodeId) -> Result<Holds, ExplorerError> {
        let (total, under) = (self.held.total(), self.held.under(id));
        let nodes = total.nodes.checked_sub(under.nodes);
        let bytes = total.bytes.checked_sub(under.bytes);
        match (nodes, bytes) {
            (Some(nodes), Some(bytes)) => Ok(Holds { nodes, bytes }),
            _ => Err(ExplorerError::Unsupported),
        }
    }

    /// Commits a finished listing of folder `id`: each candidate keeps the id of the child
    /// held with its name, identity and kind (the folder's own chain, just checked again, is
    /// the same for all of them), or takes its fresh id (`first + n + 1`); the other
    /// children are dropped with everything held below them. The listing is known as of
    /// `as_of`. Refused, changing nothing, when it names an entry twice or the grant would then
    /// pass the ceiling or the byte budget: everything that can refuse comes before the first
    /// change.
    fn commit(
        &mut self,
        id: NodeId,
        first: u64,
        candidates: Vec<Candidate>,
        as_of: Option<u64>,
    ) -> Result<Arc<Listed>, ExplorerError> {
        // A folder names each entry once; a file system that names one twice (a share, a file
        // system of another program) is not trusted with the folder.
        let mut names: HashSet<&str> = HashSet::with_capacity(candidates.len());
        if !candidates.iter().all(|c| names.insert(c.name.as_str())) {
            return Err(ExplorerError::Unsupported);
        }
        drop(names);
        let before = self.held.listing(id).map_or(0, |listing| listing.len());
        let mut old: HashMap<&str, (&ExplorerNode, FileId)> = HashMap::with_capacity(before);
        let children = self.held.children(id);
        old.extend(children.map(|(node, frozen)| (node.name.as_str(), (node, frozen))));
        let visited = before + candidates.len();
        let mut kept = 0;
        let mut listed: Vec<(ExplorerNode, FileId)> = Vec::with_capacity(candidates.len());
        for (n, candidate) in (0_u64..).zip(candidates) {
            let Candidate {
                name,
                identity,
                kind,
            } = candidate;
            let same = old
                .get(name.as_str())
                .filter(|(node, frozen)| *frozen == identity && node.kind == kind);
            let node = match same {
                Some((node, _)) => {
                    kept += 1;
                    (*node).clone()
                }
                None => ExplorerNode {
                    id: NodeId(first + n + 1),
                    name,
                    kind,
                },
            };
            listed.push((node, identity));
        }
        drop(old);
        self.visit(visited);
        // Every entry is held as it was and no other child is: the listing held stays the one
        // everybody shares.
        if kept == before
            && kept == listed.len()
            && let Some(held) = self.held.unchanged(id, as_of)
        {
            return Ok(held);
        }
        // The children it keeps bring what is held below them.
        let folder = self.held.folder(listed, as_of);
        if let Some(refusal) = self.past(self.outside(id)?.and(folder.under())) {
            return Err(refusal);
        }
        let listing = folder.listing().clone();
        let released = self.held.replace(id, folder);
        self.visit(released);
        Ok(listing)
    }

    /// `nodes` more held nodes were looked at, for the counted tests.
    fn visit(&mut self, nodes: usize) {
        #[cfg(feature = "test-support")]
        {
            self.visited += nodes;
        }
        #[cfg(not(feature = "test-support"))]
        let _ = nodes;
    }

    /// The held nodes the listings' commits and the registrations looked at since the grant
    /// was made or this was last called (the `test-support` feature).
    #[cfg(feature = "test-support")]
    pub fn take_visited(&mut self) -> usize {
        std::mem::take(&mut self.visited)
    }

    /// A grant whose ceiling is `ceiling` instead of [`TOTAL`], so a test reaches it with
    /// small folders (the `test-support` feature); the application's grant holds [`TOTAL`].
    #[cfg(feature = "test-support")]
    pub fn with_ceiling(mut self, ceiling: usize) -> Self {
        self.ceiling = Some(ceiling);
        self
    }

    /// A grant whose byte budget is `budget` instead of [`HELD_BYTES`], so a test reaches it
    /// with small folders (the `test-support` feature).
    #[cfg(feature = "test-support")]
    pub fn with_byte_budget(mut self, budget: usize) -> Self {
        self.budget = Some(budget);
        self
    }

    /// The bytes every held node holds, as [`HELD_BYTES`] counts them (the `test-support`
    /// feature).
    #[cfg(feature = "test-support")]
    pub fn held_bytes(&self) -> usize {
        self.held.total().bytes
    }

    /// The paths built from held nodes since the root was selected or this was last called,
    /// each with its identity chain (the `test-support` feature); the root's are kept, not
    /// built.
    #[cfg(feature = "test-support")]
    pub fn take_built(&mut self) -> usize {
        self.held.take_built()
    }

    /// Whether what the grant keeps beside its listings agrees with them, recomputed from the
    /// listings themselves (the `test-support` feature): the identities, the places, the
    /// counts of what each folder holds and the ids issued. The first disagreement, or `Ok`.
    #[cfg(feature = "test-support")]
    pub fn counts_agree(&self) -> Result<(), String> {
        self.held.agree(self.issued)
    }
}

/// The end of a page of a listing: refused when what it would hold is `past` a limit, else
/// the host hears the page and may stop the listing.
fn at_page(
    past: Option<ExplorerError>,
    admitted: usize,
    fs: &mut impl ExplorerFs,
) -> Result<(), ExplorerError> {
    if let Some(refusal) = past {
        return Err(refusal);
    }
    match fs.page(admitted) {
        Flow::Continue => Ok(()),
        Flow::Stop => Err(ExplorerError::Canceled),
    }
}

impl DirectoryStore {
    /// A remembered file found again under the current root by
    /// listing each folder through [`Self::list`] (so every listing check applies): 1 to
    /// [`DEPTH`] safe names, none of them `.git`; at each level the child with the exact
    /// name, else the only one whose case-folded name matches; every level but the last a
    /// folder and the last a file. The node's id; anything else is refused (`invalid`,
    /// `unavailable` for a listing that failed, `stale` for a name that no longer matches).
    pub fn resolve_file(
        &mut self,
        root: NodeId,
        names: &[String],
        fs: &mut impl ExplorerFs,
    ) -> Result<NodeId, ExplorerError> {
        if names.is_empty()
            || names.len() > DEPTH
            || !names
                .iter()
                .all(|name| names::shown(name).is_ok() && !names::is_git(name))
        {
            return Err(ExplorerError::Invalid);
        }
        let mut parent = root;
        for (level, name) in names.iter().enumerate() {
            let children = self
                .list(root, parent, fs)
                .map_err(|_| ExplorerError::Unavailable)?;
            let exact = children.iter().find(|node| node.name == *name);
            let folded: Vec<&ExplorerNode> = children
                .iter()
                .filter(|node| node.name.to_lowercase() == name.to_lowercase())
                .collect();
            let node = exact.or(if folded.len() == 1 {
                folded.first().copied()
            } else {
                None
            });
            let last = level + 1 == names.len();
            let expected = if last {
                NodeKind::File
            } else {
                NodeKind::Directory
            };
            let Some(node) = node.filter(|node| node.kind == expected) else {
                return Err(ExplorerError::Stale);
            };
            if last {
                return Ok(node.id);
            }
            parent = node.id;
        }
        Err(ExplorerError::Stale)
    }
}
