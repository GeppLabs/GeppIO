//! `DirectoryStore`: the per-window, memory-only navigation grant.
//!
//! Native paths and identity chains stay here; callers only see [`ExplorerNode`] metadata.
//! Every operating-system call goes through [`ExplorerFs`] in a fixed order, so the
//! host implements four calls and nothing else; two more have defaults:
//! [`ExplorerFs::lstat_entry`] tells a listed entry that is gone from one that fails, and
//! [`ExplorerFs::page`] hears a listing's progress after each page of entries and may stop
//! it. Each operation runs to
//! completion with exclusive access (`&mut self`), so the current-grant and same-object
//! guards across asynchronous waits always hold here; the identity-chain comparisons remain.
//!
//! Held nodes are indexed by the folder that listed them, so a listing, a write's checks and
//! a created file's registration touch their folder and what they replace, never every held
//! node.

use std::collections::{BTreeMap, HashMap, HashSet};

use geppio_fs::name::{self as names, ListedName};
use geppio_fs::path::{MAX_UNITS as PATH, native as paths};

use super::grant::RootGrant;
use super::limits::{DEPTH, ExplorerError, HELD_BYTES, PAGE, TOTAL};
use super::listing::{Admit, Stat, StatKind, admit, classify};
use super::write::Mutation;
use super::{ExplorerNode, NodeId, NodeKind, sort};
use crate::host::Expect;

/// The operating-system calls (`lstat` with big integers, `realpath`,
/// `opendir`). Any failure the host cannot classify is [`ExplorerError::Unavailable`].
pub trait ExplorerFs {
    /// An open directory enumeration; dropping it closes the directory.
    type Dir;
    /// `lstat`: never follows a link.
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError>;
    /// `lstat` of an entry its folder's enumeration just named: `Ok(None)` when nothing is at
    /// the path any more (the entry went between the enumeration and its inspection), which
    /// the listing skips; any other failure as [`Self::lstat`]'s, a stop
    /// ([`ExplorerError::Canceled`]) included. By default, [`Self::lstat`]'s answer.
    fn lstat_entry(&mut self, path: &str) -> Result<Option<Stat>, ExplorerError> {
        self.lstat(path).map(Some)
    }
    /// `realpath`: the canonical spelling of an existing path. A canonical path the host
    /// cannot express as `str` should be refused with [`ExplorerError::Unsupported`].
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError>;
    /// `opendir`.
    fn open_dir(&mut self, path: &str) -> Result<Self::Dir, ExplorerError>;
    /// The most bytes an identity this host writes ([`Stat::identity`]) can take. A creation
    /// counts the identity it has not witnessed yet at this length against the byte budget
    /// ([`HELD_BYTES`]), so one that passes the check is never refused once written. By
    /// default 0: the folder's own identity's length is counted instead.
    fn identity_bytes(&self) -> usize {
        0
    }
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
        chain: chain.join("/"),
    })
}

/// One retained node: its native path, frozen identity chain, depth below the root and the
/// folder that listed it.
#[derive(Clone, Debug)]
struct Node {
    path: String,
    chain: String,
    kind: NodeKind,
    display: ExplorerNode,
    depth: usize,
    /// The held folder that listed it; none for the root.
    parent: Option<NodeId>,
}

impl Node {
    /// The bytes it holds of path, name and identity chain (what [`HELD_BYTES`] counts).
    fn bytes(&self) -> usize {
        self.path.len() + self.display.name.len() + self.chain.len()
    }
}

/// What a held folder holds below it, at every depth: its nodes and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Holds {
    nodes: usize,
    bytes: usize,
}

/// An entry admitted while its folder lists: its name, identity and kind alone. Its path and
/// identity chain are built when the listing is committed, so a large folder holds little
/// while it lists, and nothing once it is stopped or refused.
struct Candidate {
    name: String,
    identity: String,
    kind: NodeKind,
}

/// The navigation grant: at most one selected root and the nodes listed below it.
#[derive(Clone, Debug, Default)]
pub struct DirectoryStore {
    root: Option<NodeId>,
    nodes: BTreeMap<NodeId, Node>,
    /// Each listed folder's held children (each child's [`Node::parent`]).
    children: HashMap<NodeId, Vec<NodeId>>,
    /// What each held folder holds below it, at every depth (nothing when absent).
    under: HashMap<NodeId, Holds>,
    /// The bytes every held node holds ([`Node::bytes`]).
    bytes: usize,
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
    _nodes: BTreeMap<NodeId, Node>,
    _children: HashMap<NodeId, Vec<NodeId>>,
    _under: HashMap<NodeId, Holds>,
}

impl DirectoryStore {
    /// An empty grant.
    pub fn new() -> Self {
        Self::default()
    }

    /// The selected root's metadata (`snapshot`).
    pub fn snapshot(&self) -> Option<&ExplorerNode> {
        self.root
            .and_then(|root| self.nodes.get(&root))
            .map(|node| &node.display)
    }

    /// The selected root's path and identity chain (`descriptor`): a restoration witness,
    /// never an authorization by itself.
    pub fn descriptor(&self) -> Option<(&str, &str)> {
        self.root
            .and_then(|root| self.nodes.get(&root))
            .map(|node| (node.path.as_str(), node.chain.as_str()))
    }

    /// Advances on every revocation (`guard()`): work started under an older generation is
    /// stale.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Retained metadata nodes, root and blocked entries included (the [`TOTAL`] ceiling).
    pub fn retained(&self) -> usize {
        self.nodes.len()
    }

    /// The ceiling of held nodes: [`TOTAL`], or the one a test set.
    fn ceiling(&self) -> usize {
        self.ceiling.unwrap_or(TOTAL)
    }

    /// The budget of held bytes: [`HELD_BYTES`], or the one a test set.
    fn budget(&self) -> usize {
        self.budget.unwrap_or(HELD_BYTES)
    }

    /// The refusal of a grant that would hold `nodes` nodes of `bytes` bytes: past the ceiling
    /// ([`ExplorerError::Limit`]) or past the byte budget ([`ExplorerError::Size`]).
    fn past(&self, nodes: usize, bytes: usize) -> Option<ExplorerError> {
        if nodes > self.ceiling() {
            Some(ExplorerError::Limit)
        } else if bytes > self.budget() {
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
        self.root = None;
        self.bytes = 0;
        Released {
            _nodes: std::mem::take(&mut self.nodes),
            _children: std::mem::take(&mut self.children),
            _under: std::mem::take(&mut self.under),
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
        let id = self.issue();
        let display = ExplorerNode {
            id,
            name: paths::basename(path).to_owned(),
            kind: NodeKind::Directory,
        };
        let root = Node {
            path: evidence.path,
            chain: evidence.chain,
            kind: NodeKind::Directory,
            display: display.clone(),
            depth: 0,
            parent: None,
        };
        self.bytes = root.bytes();
        self.nodes.insert(id, root);
        self.root = Some(id);
        Ok(display)
    }

    /// `target`: a held node of the current root, not blocked, inside the root, whose
    /// native identity chain is unchanged.
    fn target(
        &self,
        root: NodeId,
        id: NodeId,
        fs: &mut impl ExplorerFs,
    ) -> Result<&Node, ExplorerError> {
        let selected = self
            .root
            .filter(|&held| held == root)
            .and_then(|held| self.nodes.get(&held));
        let (Some(selected), Some(node)) = (selected, self.nodes.get(&id)) else {
            return Err(ExplorerError::Stale);
        };
        if node.kind == NodeKind::Blocked {
            return Err(ExplorerError::Unsupported);
        }
        if !paths::inside(&selected.path, &node.path) {
            return Err(ExplorerError::Unsupported);
        }
        let expect = if node.kind == NodeKind::File {
            Expect::File
        } else {
            Expect::Directory
        };
        let actual = inspect(&node.path, expect, fs)?;
        if actual.chain != node.chain {
            return Err(ExplorerError::Stale);
        }
        Ok(node)
    }

    /// The native path of a held, revalidated file node (`file`), for the document owner.
    pub fn file(
        &self,
        root: NodeId,
        id: NodeId,
        fs: &mut impl ExplorerFs,
    ) -> Result<String, ExplorerError> {
        let node = self.target(root, id, fs)?;
        if node.kind != NodeKind::File {
            return Err(ExplorerError::Unsupported);
        }
        Ok(node.path.clone())
    }

    /// The native path and frozen identity chain of a held, revalidated file node: a read
    /// through the grant checks its handle against the chain's leaf.
    pub fn file_evidence(
        &self,
        root: NodeId,
        id: NodeId,
        fs: &mut impl ExplorerFs,
    ) -> Result<(String, String), ExplorerError> {
        let node = self.target(root, id, fs)?;
        if node.kind != NodeKind::File {
            return Err(ExplorerError::Unsupported);
        }
        Ok((node.path.clone(), node.chain.clone()))
    }

    /// The revalidated native path of the selected root (`folder`), for host-side owners.
    pub fn folder(&self, root: NodeId, fs: &mut impl ExplorerFs) -> Result<String, ExplorerError> {
        Ok(self.target(root, root, fs)?.path.clone())
    }

    /// A copy of the grant that carries the selected root's node only, with this grant's
    /// generation ([`RootGrant`]). Its cost does not grow with the listed nodes.
    pub fn root_grant(&self) -> RootGrant {
        let nodes = self
            .root
            .and_then(|root| self.nodes.get_key_value(&root))
            .map(|(&id, node)| (id, node.clone()))
            .into_iter()
            .collect();
        RootGrant::new(DirectoryStore {
            root: self.root,
            nodes,
            generation: self.generation,
            issued: self.issued,
            ..DirectoryStore::default()
        })
    }

    /// Releases the current root (`release`); any other id is stale.
    pub fn release(&mut self, root: NodeId) -> Result<(), ExplorerError> {
        if self.root != Some(root) {
            return Err(ExplorerError::Stale);
        }
        self.revoke();
        Ok(())
    }

    /// Lists the immediate children of a held folder (`list`).
    ///
    /// The folder must be inside the root and unchanged, and above [`DEPTH`]
    /// ([`ExplorerError::Depth`]). Entries are admitted with [`admit`] before their `lstat`,
    /// so `.git` is never inspected, the first refused name refuses everything, and
    /// enumeration stops there; an entry gone before its `lstat` is skipped
    /// ([`ExplorerFs::lstat_entry`]). A folder may hold any number of entries. After every
    /// [`PAGE`] admitted entries, and after the last shorter page, the listing is refused
    /// ([`ExplorerError::Limit`]) when the nodes held outside the folder's subtree plus the
    /// entries admitted so far pass the ceiling ([`TOTAL`]); otherwise the host hears how many
    /// were admitted ([`ExplorerFs::page`]) and may stop the listing. After a final
    /// revalidation of the folder, a listing that names an entry twice is refused
    /// ([`ExplorerError::Unsupported`]). Unchanged identities (same name, chain and kind)
    /// keep their ids; the previous children that are not listed again with their ids are
    /// dropped with everything held below them, and the listing is refused when what stays
    /// below the children it keeps would take the grant past the ceiling. The listing is
    /// committed whole and sorted at its end; a refused or stopped listing changes no held
    /// node or id (the counter of ids still advances for the entries it inspected).
    pub fn list(
        &mut self,
        root: NodeId,
        id: NodeId,
        fs: &mut impl ExplorerFs,
    ) -> Result<Vec<ExplorerNode>, ExplorerError> {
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
    ) -> Result<Vec<ExplorerNode>, ExplorerError> {
        let page = page.max(1);
        let parent = self.target(root, id, fs)?;
        if parent.kind != NodeKind::Directory {
            return Err(ExplorerError::Unsupported);
        }
        if parent.depth >= DEPTH {
            return Err(ExplorerError::Depth);
        }
        let (path, chain) = (parent.path.clone(), parent.chain.len());
        // The listing replaces the folder's subtree: what is held outside it stays, and each
        // admitted entry is one node of known bytes (its path, name and chain: the folder's
        // path and chain with the entry's name and identity); the commit adds what stays below
        // the children it keeps.
        let under = self.under(id);
        let outside = self
            .nodes
            .len()
            .checked_sub(under.nodes)
            .zip(self.bytes.checked_sub(under.bytes))
            .ok_or(ExplorerError::Unsupported)?;
        let mut bytes = outside.1;
        // The fresh id of the n-th admitted entry (from 0) is `first + n + 1`.
        let first = self.issued;
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut child = paths::descendant_prefix(&path);
        let base = child.len();
        let mut dir = fs.open_dir(&path)?;
        while let Some(entry) = fs.next_entry(&mut dir) {
            let raw = entry?;
            let Admit::Inspect(name) = admit(&raw)? else {
                continue;
            };
            child.truncate(base);
            child.push_str(name);
            // An entry gone since its folder named it is skipped; a stop is never swallowed.
            let Some(stat) = fs.lstat_entry(&child)? else {
                continue;
            };
            self.issued += 1;
            bytes =
                bytes.saturating_add(child.len() + name.len() + stat.identity.len() + 1 + chain);
            candidates.push(Candidate {
                name: name.to_owned(),
                kind: classify(stat.kind, stat.links),
                identity: stat.identity,
            });
            if candidates.len().is_multiple_of(page) {
                let past = self.past(outside.0 + candidates.len(), bytes);
                at_page(past, candidates.len(), fs)?;
            }
        }
        if !candidates.len().is_multiple_of(page) {
            let past = self.past(outside.0 + candidates.len(), bytes);
            at_page(past, candidates.len(), fs)?;
        }
        drop(dir);
        self.target(root, id, fs)?;
        self.commit(id, first, candidates)
    }

    /// What is held below folder `id`, at every depth.
    fn under(&self, id: NodeId) -> Holds {
        self.under.get(&id).copied().unwrap_or_default()
    }

    /// Commits a finished listing of folder `id`: each candidate keeps the id of the child
    /// held with its name, chain and kind, or takes its fresh id (`first + n + 1`); the other
    /// children are dropped with everything held below them. Refused, changing nothing, when
    /// it names an entry twice or the grant would then pass the ceiling or the byte budget.
    fn commit(
        &mut self,
        id: NodeId,
        first: u64,
        candidates: Vec<Candidate>,
    ) -> Result<Vec<ExplorerNode>, ExplorerError> {
        let Some(parent) = self.nodes.get(&id) else {
            return Err(ExplorerError::Stale);
        };
        let (path, chain, depth) = (parent.path.clone(), parent.chain.clone(), parent.depth);
        // A folder names each entry once; a file system that names one twice (a share, a file
        // system of another program) is not trusted with the folder.
        let mut names: HashSet<&str> = HashSet::with_capacity(candidates.len());
        if !candidates.iter().all(|c| names.insert(c.name.as_str())) {
            return Err(ExplorerError::Unsupported);
        }
        drop(names);
        let mut visited = 0;
        let old = self.children.get(&id).cloned().unwrap_or_default();
        let mut held: HashMap<&str, &Node> = HashMap::with_capacity(old.len());
        for node in old.iter().filter_map(|child| self.nodes.get(child)) {
            visited += 1;
            held.insert(node.display.name.as_str(), node);
        }
        let mut listed: Vec<(NodeId, Option<Node>)> = Vec::with_capacity(candidates.len());
        for (n, candidate) in (0_u64..).zip(candidates) {
            visited += 1;
            let Candidate {
                name,
                identity,
                kind,
            } = candidate;
            // A child is inspected only on access; its identity and parent chain freeze now.
            let mut child_chain = identity;
            child_chain.push('/');
            child_chain.push_str(&chain);
            let kept = held
                .get(name.as_str())
                .filter(|node| node.chain == child_chain && node.kind == kind);
            match kept {
                Some(node) => listed.push((node.display.id, None)),
                None => {
                    let fresh = NodeId(first + n + 1);
                    let node = Node {
                        path: paths::join(&path, &name),
                        chain: child_chain,
                        kind,
                        display: ExplorerNode {
                            id: fresh,
                            name,
                            kind,
                        },
                        depth: depth + 1,
                        parent: Some(id),
                    };
                    listed.push((fresh, Some(node)));
                }
            }
        }
        drop(held);
        let kept: HashSet<NodeId> = listed
            .iter()
            .filter(|(_, node)| node.is_none())
            .map(|(child, _)| *child)
            .collect();
        let mut dropped = Vec::new();
        for child in old.iter().filter(|child| !kept.contains(child)) {
            self.below(*child, &mut dropped);
        }
        visited += dropped.len();
        #[cfg(feature = "test-support")]
        {
            self.visited += visited;
        }
        #[cfg(not(feature = "test-support"))]
        let _ = visited;
        // What the folder holds below it after the commit: its children, and below the ones
        // it keeps what they hold.
        let mut now = Holds {
            nodes: listed.len(),
            bytes: 0,
        };
        for (child, node) in &listed {
            let below = self.under(*child);
            let own = node
                .as_ref()
                .or_else(|| self.nodes.get(child))
                .map_or(0, Node::bytes);
            now.nodes += below.nodes;
            now.bytes += own + below.bytes;
        }
        let before = self.under(id);
        let nodes = (self.nodes.len().checked_sub(before.nodes))
            .and_then(|outside| outside.checked_add(now.nodes));
        let bytes = (self.bytes.checked_sub(before.bytes))
            .and_then(|outside| outside.checked_add(now.bytes));
        let (Some(nodes), Some(bytes)) = (nodes, bytes) else {
            return Err(ExplorerError::Unsupported);
        };
        if let Some(refusal) = self.past(nodes, bytes) {
            return Err(refusal);
        }
        self.bytes = bytes;
        for gone in &dropped {
            self.nodes.remove(gone);
            self.children.remove(gone);
            self.under.remove(gone);
        }
        let mut ids = Vec::with_capacity(listed.len());
        for (child, node) in listed {
            ids.push(child);
            if let Some(node) = node {
                self.nodes.insert(child, node);
            }
        }
        self.recount(id, now);
        let mut shown: Vec<ExplorerNode> = ids
            .iter()
            .filter_map(|child| self.nodes.get(child).map(|node| node.display.clone()))
            .collect();
        sort::sort_nodes(&mut shown);
        self.children
            .insert(id, shown.iter().map(|node| node.id).collect());
        Ok(shown)
    }

    /// Folder `id` now holds `now` below it: its count and its ancestors' follow, one step
    /// per level.
    fn recount(&mut self, id: NodeId, now: Holds) {
        let before = self.under(id);
        self.under.insert(id, now);
        let mut at = self.nodes.get(&id).and_then(|node| node.parent);
        while let Some(ancestor) = at {
            let holds = self.under.entry(ancestor).or_default();
            holds.nodes = (holds.nodes + now.nodes).saturating_sub(before.nodes);
            holds.bytes = (holds.bytes + now.bytes).saturating_sub(before.bytes);
            at = self.nodes.get(&ancestor).and_then(|node| node.parent);
        }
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
        self.bytes
    }

    /// Whether the counts the grant keeps agree with its nodes, recomputed from the nodes
    /// themselves (the `test-support` feature): the bytes of every node add up to the total,
    /// and each node's count and bytes of what is held below it, at every depth, are the ones
    /// kept for it; no count or listing is kept for a node the grant does not hold. The first
    /// disagreement, or `Ok`.
    #[cfg(feature = "test-support")]
    pub fn counts_agree(&self) -> Result<(), String> {
        let bytes: usize = self.nodes.values().map(Node::bytes).sum();
        if bytes != self.bytes {
            return Err(format!(
                "the nodes hold {bytes} bytes, the grant counts {}",
                self.bytes
            ));
        }
        for &id in self.nodes.keys() {
            let mut below = Vec::new();
            self.below(id, &mut below);
            let mut found = Holds::default();
            for node in below.iter().skip(1) {
                let Some(node) = self.nodes.get(node) else {
                    return Err(format!(
                        "{id:?} lists {node:?}, which the grant does not hold"
                    ));
                };
                found.nodes += 1;
                found.bytes += node.bytes();
            }
            if found != self.under(id) {
                let kept = self.under(id);
                return Err(format!("below {id:?}: held {found:?}, counted {kept:?}"));
            }
        }
        let stray = self.under.keys().chain(self.children.keys());
        match stray.into_iter().find(|id| !self.nodes.contains_key(id)) {
            Some(id) => Err(format!("{id:?} is counted or listed, but not held")),
            None => Ok(()),
        }
    }

    /// Node `id` and every node held below it, in `out`.
    fn below(&self, id: NodeId, out: &mut Vec<NodeId>) {
        let mut pending = vec![id];
        while let Some(next) = pending.pop() {
            out.push(next);
            if let Some(children) = self.children.get(&next) {
                pending.extend(children.iter().copied());
            }
        }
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

/// Why a write intent was refused before any write: an Explorer refusal, or a listed entry
/// that already has the name in any case (`ExplorerDestinationExists`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteRefusal {
    Explorer(ExplorerError),
    Exists,
}

impl From<ExplorerError> for WriteRefusal {
    fn from(error: ExplorerError) -> Self {
        WriteRefusal::Explorer(error)
    }
}

/// One bounded write intent resolved from held nodes: the folder that
/// receives the new name, the destination path and, for a rename, the file's evidence. The
/// host calls [`DirectoryStore::authorize`] before and right before the write and
/// [`DirectoryStore::verify_parent`] after it; the identities recorded here are compared
/// each time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MutationTarget {
    pub operation: Mutation,
    pub root: NodeId,
    /// The node the request named: the folder for creation, the file for a rename.
    pub node: NodeId,
    pub name: String,
    /// The folder that receives the name.
    pub parent_id: NodeId,
    pub parent: String,
    pub parent_chain: String,
    parent_depth: usize,
    /// `join(parent, name)`.
    pub destination: String,
    /// The renamed file's path and frozen identity chain.
    pub source: Option<Evidence>,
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

    /// Resolves a write intent: the node must be held by the current root; `name` must be a
    /// name the Explorer may create (`geppio_fs::name::created`) and every component of the
    /// node's path, which exists, a shown name (`geppio_fs::name::shown`) other than `.git`;
    /// creation starts from a folder, a rename from a file whose parent folder (the held
    /// folder that listed it) has the chain the file extends; that folder must be above
    /// [`DEPTH`] ([`ExplorerError::Depth`]); the destination stays a direct child of it.
    pub fn mutation_target(
        &self,
        root: NodeId,
        id: NodeId,
        operation: Mutation,
        name: &str,
    ) -> Result<MutationTarget, ExplorerError> {
        let held = self.nodes.get(&id);
        let (Some(held), true) = (held, self.root == Some(root)) else {
            return Err(ExplorerError::Stale);
        };
        let components = held.path[paths::volume(&held.path).len()..]
            .split(paths::SEPARATOR)
            .filter(|part| !part.is_empty());
        // The new name follows the creation rule; the folders on the way exist already and
        // follow the shown rule, and none of them is `.git`.
        if names::created(name).is_err()
            || !components
                .into_iter()
                .all(|component| names::shown(component).is_ok() && !names::is_git(component))
        {
            return Err(ExplorerError::Unsupported);
        }
        if held.kind != operation.source_kind() {
            return Err(ExplorerError::Unsupported);
        }
        let parent = if operation.renames() {
            let folder = paths::parent(&held.path);
            held.parent
                .and_then(|parent| self.nodes.get(&parent))
                .filter(|node| {
                    Some(node.path.as_str()) == folder
                        && node.kind == NodeKind::Directory
                        && held.chain.ends_with(&format!("/{}", node.chain))
                })
        } else {
            Some(held)
        };
        let parent = parent.ok_or(ExplorerError::Stale)?;
        if parent.depth >= DEPTH {
            return Err(ExplorerError::Depth);
        }
        let destination = paths::join(&parent.path, name);
        if names::units(&destination) > PATH || paths::parent(&destination) != Some(&parent.path) {
            return Err(ExplorerError::Unsupported);
        }
        Ok(MutationTarget {
            operation,
            root,
            node: id,
            name: name.to_owned(),
            parent_id: parent.display.id,
            parent: parent.path.clone(),
            parent_chain: parent.chain.clone(),
            parent_depth: parent.depth,
            destination,
            source: operation.renames().then(|| Evidence {
                path: held.path.clone(),
                chain: held.chain.clone(),
            }),
        })
    }

    /// Whether `id` is still held as the node recorded in `target` (same path, chain and
    /// kind).
    fn holds(&self, id: NodeId, path: &str, chain: &str, kind: NodeKind) -> bool {
        self.nodes
            .get(&id)
            .is_some_and(|node| node.path == path && node.chain == chain && node.kind == kind)
    }

    /// The receiving folder is still the held, revalidated node.
    pub fn verify_parent(
        &self,
        target: &MutationTarget,
        fs: &mut impl ExplorerFs,
    ) -> Result<(), ExplorerError> {
        self.target(target.root, target.parent_id, fs)?;
        if self.holds(
            target.parent_id,
            &target.parent,
            &target.parent_chain,
            NodeKind::Directory,
        ) {
            Ok(())
        } else {
            Err(ExplorerError::Stale)
        }
    }

    /// `authorize`: the folder is verified and listed again; no listed entry may already
    /// have the name in any case; a creation must leave room for one more node under
    /// [`TOTAL`] ([`ExplorerError::Limit`], before anything is written); a renamed file must
    /// still be the held one; then the folder is verified again.
    pub fn authorize(
        &mut self,
        target: &MutationTarget,
        fs: &mut impl ExplorerFs,
    ) -> Result<(), WriteRefusal> {
        self.verify_parent(target, fs)?;
        let children = self.list(target.root, target.parent_id, fs)?;
        let folded = target.name.to_lowercase();
        if children
            .iter()
            .any(|entry| entry.name.to_lowercase() == folded)
        {
            return Err(WriteRefusal::Exists);
        }
        // The created node's identity is not witnessed yet: it is counted at the longest the
        // host writes, and never shorter than the folder's own.
        let own = target.parent_chain.split('/').next().map_or(0, str::len);
        let identity = own.max(fs.identity_bytes());
        let bytes = target.destination.len() + target.name.len() + identity + 1;
        let bytes = self.bytes + bytes + target.parent_chain.len();
        if let Some(refusal) = self.past(self.nodes.len() + 1, bytes)
            && !target.operation.renames()
        {
            return Err(refusal.into());
        }
        if let Some(source) = &target.source {
            self.target(target.root, target.node, fs)?;
            if !self.holds(target.node, &source.path, &source.chain, NodeKind::File) {
                return Err(ExplorerError::Stale.into());
            }
        }
        self.verify_parent(target, fs)?;
        Ok(())
    }

    /// After a confirmed creation, the new file joins the grant with the
    /// chain witnessed at creation, unless the folder changed, the chain does not extend the
    /// folder's, or the grant would pass its ceiling ([`TOTAL`]) or its byte budget
    /// ([`HELD_BYTES`]). A node already held at the
    /// destination is reused only when it is that same file. Only the folder's own children
    /// are looked at.
    pub fn register_file(&mut self, target: &MutationTarget, chain: &str) -> Option<NodeId> {
        if target.operation != Mutation::CreateFile
            || !self.holds(
                target.parent_id,
                &target.parent,
                &target.parent_chain,
                NodeKind::Directory,
            )
            || !chain.ends_with(&format!("/{}", target.parent_chain))
        {
            return None;
        }
        let mut visited = 0;
        let siblings = self.children.get(&target.parent_id);
        let known = siblings
            .into_iter()
            .flatten()
            .filter_map(|child| self.nodes.get(child))
            .find(|node| {
                visited += 1;
                node.path == target.destination
            })
            .map(|known| {
                (
                    known.chain == chain && known.kind == NodeKind::File,
                    known.display.id,
                )
            });
        #[cfg(feature = "test-support")]
        {
            self.visited += visited;
        }
        #[cfg(not(feature = "test-support"))]
        let _ = visited;
        if let Some((same, known)) = known {
            return same.then_some(known);
        }
        let id = NodeId(self.issued + 1);
        let display = ExplorerNode {
            id,
            name: target.name.clone(),
            kind: NodeKind::File,
        };
        let node = Node {
            path: target.destination.clone(),
            chain: chain.to_owned(),
            kind: NodeKind::File,
            display,
            depth: target.parent_depth + 1,
            parent: Some(target.parent_id),
        };
        let bytes = node.bytes();
        if self
            .past(self.nodes.len() + 1, self.bytes + bytes)
            .is_some()
        {
            return None;
        }
        self.issue();
        self.nodes.insert(id, node);
        self.bytes += bytes;
        self.children.entry(target.parent_id).or_default().push(id);
        let mut holds = self.under(target.parent_id);
        holds.nodes += 1;
        holds.bytes += bytes;
        self.recount(target.parent_id, holds);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A node held as the store holds a listed one.
    fn node(id: u64, path: &str, chain: &str, kind: NodeKind, parent: Option<u64>) -> Node {
        Node {
            path: path.to_owned(),
            chain: chain.to_owned(),
            kind,
            display: ExplorerNode {
                id: NodeId(id),
                name: paths::basename(path).to_owned(),
                kind,
            },
            depth: usize::from(parent.is_some()),
            parent: parent.map(NodeId),
        }
    }

    /// A rename needs the file's folder held as its parent, with the chain the file extends:
    /// a parent the grant does not hold, or one that is not the file's folder, is stale.
    #[test]
    fn a_rename_whose_folder_is_not_its_held_parent_is_stale() {
        let mut store = DirectoryStore::new();
        let (root, file) = (NodeId(1), NodeId(2));
        store.root = Some(root);
        let folder = node(1, r"C:\p", "7:2:2000/7:1:1000", NodeKind::Directory, None);
        store.nodes.insert(root, folder);
        let rename = |store: &DirectoryStore| {
            store
                .mutation_target(root, file, Mutation::RenameFile, "b.txt")
                .map(|target| target.parent_id)
        };
        // Held below the root, with the root's chain: the root is its folder.
        let a = node(
            2,
            r"C:\p\a.txt",
            "7:3:3000/7:2:2000/7:1:1000",
            NodeKind::File,
            Some(1),
        );
        store.nodes.insert(file, a.clone());
        assert_eq!(rename(&store), Ok(root));
        // Its parent link names a node the grant does not hold.
        store.nodes.insert(
            file,
            Node {
                parent: Some(NodeId(9)),
                ..a.clone()
            },
        );
        assert_eq!(rename(&store), Err(ExplorerError::Stale));
        // Its chain does not extend its parent's.
        store.nodes.insert(
            file,
            Node {
                chain: "7:3:3000/7:8:8000/7:1:1000".to_owned(),
                ..a
            },
        );
        assert_eq!(rename(&store), Err(ExplorerError::Stale));
    }
}
