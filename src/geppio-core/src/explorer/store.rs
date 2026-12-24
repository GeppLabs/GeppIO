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
//! Parts: the host's calls and the inspection of a path (`inspect`), the reading of a folder
//! (`reading`), what the grant holds and the paths and chains built from it (`held`), the writes
//! (`mutation`), a file the application replaced (`replaced`), the files a project remembers
//! (`remembered`) and the look at a folder that needs no grant ([`Look`]).

mod held;
mod inspect;
mod look;
mod mutation;
mod reading;
mod remembered;
mod replaced;

use std::sync::Arc;

use geppio_fs::path::native as paths;

use super::grant::RootGrant;
use super::limits::{DEPTH, ExplorerError, HELD_BYTES, PAGE, TOTAL};
use super::listed::Listed;
use super::{ExplorerNode, NodeId, NodeKind};
use crate::host::Expect;

use held::{Folder, HeldNode, HeldNodes, Holds};
use inspect::changed;
use reading::{Limits, Reading, read, verify};

pub use inspect::{Changed, Evidence, ExplorerFs, Flow, inspect};
pub use look::{Adopted, Found, Look, Refusal, Refused, Relisted, SameAs};
pub use mutation::{Authorized, MutationTarget, Registered, WriteRefusal, Written};
pub use remembered::Lists;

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
    /// The held nodes the listings' commits, the registrations and the replaced files looked at,
    /// for the counted tests.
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

    /// Retained metadata nodes (the [`TOTAL`] ceiling), the root and the entries that nothing can
    /// be done with included.
    pub fn retained(&self) -> usize {
        self.held.total().nodes
    }

    /// What the grant may hold: [`TOTAL`] nodes and [`HELD_BYTES`], or what a test set.
    fn limits(&self) -> Limits {
        Limits {
            nodes: self.ceiling.unwrap_or(TOTAL),
            bytes: self.budget.unwrap_or(HELD_BYTES),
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

    /// `target`: a held file or folder of the current root, inside the root, whose
    /// native identity chain is unchanged. Its path is inspected whole at each call: nothing
    /// is taken from an earlier one.
    fn target(
        &self,
        root: NodeId,
        id: NodeId,
        fs: &mut impl ExplorerFs,
    ) -> Result<HeldNode<'_>, ExplorerError> {
        let held = self.reach(root, id)?;
        let expect = match held.kind() {
            NodeKind::File => Expect::File,
            _ => Expect::Directory,
        };
        verify((held.path(), held.chain()), expect, fs)?;
        Ok(held)
    }

    /// The held node `id` of the current root, not blocked and inside the root. The disk is not
    /// asked.
    fn reach(&self, root: NodeId, id: NodeId) -> Result<HeldNode<'_>, ExplorerError> {
        let selected = self.held.root_named(root).ok_or(ExplorerError::Stale)?;
        let held = self.held.node(id).ok_or(ExplorerError::Stale)?;
        match held.kind() {
            NodeKind::Blocked => return Err(ExplorerError::Unsupported),
            NodeKind::Unavailable => return Err(ExplorerError::Unavailable),
            NodeKind::File | NodeKind::Directory => {}
        }
        if !paths::inside(&selected.at.path, held.path()) {
            return Err(ExplorerError::Unsupported);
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
    /// that took its path. Entries are admitted with [`admit`](super::listing::admit) before
    /// their `lstat`, so `.git` is never inspected, the first refused name refuses everything, and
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
        let at = parent.into_evidence();
        let room = (self.limits(), self.outside(id)?);
        // The fresh id of the n-th entry inspected (from 0) is `first + n + 1`.
        let first = self.issued;
        let settled = changed(&at.path, &at.chain, fs).filter(|now| now.settled);
        let as_of = settled.map(|now| now.at);
        let read = read(&at, room, page, &mut self.issued, fs)?;
        self.target(root, id, fs)?;
        self.commit(id, first, read, as_of)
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

    /// Commits a finished listing of folder `id`: what was `read` as its children
    /// ([`Reading::children`]), where a new one takes its fresh id (`first + n + 1`). The other
    /// children are dropped with everything held below them. The listing is known as of `as_of`.
    /// Refused, changing nothing, when it names an entry twice or the grant would then pass the
    /// ceiling or the byte budget: everything that can refuse comes before the first change.
    fn commit(
        &mut self,
        id: NodeId,
        first: u64,
        read: Reading,
        as_of: Option<u64>,
    ) -> Result<Arc<Listed>, ExplorerError> {
        let before = self.held.listing(id).map_or(0, |listing| listing.len());
        let visited = before + read.len();
        let fresh = |n| NodeId(first + n + 1);
        let children = read.children(self.held.listed(id), fresh)?;
        self.visit(visited);
        // Every entry is held as it was and no other child is: the listing held stays the one
        // everybody shares.
        if children.kept == before
            && children.kept == children.nodes.len()
            && let Some(held) = self.held.unchanged(id, as_of)
        {
            return Ok(held);
        }
        // The children it keeps bring what is held below them.
        let folder = self.held.folder(children.nodes, as_of);
        self.put(id, folder).map_err(|(refusal, _)| refusal)
    }

    /// Puts `folder` in the place of what is held for folder `id`; what it does not list any more
    /// goes with everything held below it. Refused, changing nothing, when the grant would then
    /// pass the ceiling or the byte budget: `folder` comes back with the reason.
    fn put(&mut self, id: NodeId, folder: Folder) -> Result<Arc<Listed>, (ExplorerError, Folder)> {
        let refusal = match self.outside(id) {
            Ok(outside) => self.limits().past(outside.and(folder.under())),
            Err(error) => Some(error),
        };
        if let Some(refusal) = refusal {
            return Err((refusal, folder));
        }
        let listing = folder.listing().clone();
        let visited = self.held.replace(id, folder);
        self.visit(visited);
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

    /// The held nodes the listings' commits, the registrations and the replaced files looked at
    /// since the grant was made or this was last called (the `test-support` feature).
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
