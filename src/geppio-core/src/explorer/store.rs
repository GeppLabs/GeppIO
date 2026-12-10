//! `DirectoryStore`: the per-window, memory-only navigation grant.
//!
//! Native paths and identity chains stay here; callers only see [`ExplorerNode`] metadata.
//! Every operating-system call goes through [`ExplorerFs`] in a fixed order, so the
//! host implements four calls and nothing else; a fifth, [`ExplorerFs::page`], hears a
//! listing's progress after each page of entries and may stop it. Each operation runs to
//! completion with exclusive access (`&mut self`), so the current-grant and same-object
//! guards across asynchronous waits always hold here; the identity-chain comparisons remain.

use std::collections::{BTreeMap, HashMap};

use geppio_fs::name::{self as names, ListedName};
use geppio_fs::path::{MAX_UNITS as PATH, native as paths};

use super::grant::RootGrant;
use super::limits::{self, DEPTH, ENTRIES, ExplorerError, NODES, PAGE};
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
    /// `realpath`: the canonical spelling of an existing path. A canonical path the host
    /// cannot express as `str` should be refused with [`ExplorerError::Unsupported`].
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError>;
    /// `opendir`.
    fn open_dir(&mut self, path: &str) -> Result<Self::Dir, ExplorerError>;
    /// The next enumerated name (without `.` and `..`), `None` at the end.
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>>;
    /// Told during a listing after each page of admitted entries, the last page possibly
    /// shorter, with the number admitted so far (`listed`), before the folder is checked
    /// again and before anything is committed: a listing of `n` entries in pages of `p`
    /// tells it `ceil(n / p)` times. [`Flow::Stop`] ends the listing as
    /// [`ExplorerError::Canceled`], which changes no held node or id (the counter of ids
    /// still advances, as when a listing is refused partway). By default the listing goes on.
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

/// One retained node: its native path, frozen identity chain and depth below the root.
#[derive(Clone, Debug)]
struct Node {
    path: String,
    chain: String,
    kind: NodeKind,
    display: ExplorerNode,
    depth: usize,
}

/// The navigation grant: at most one selected root and the nodes listed below it.
#[derive(Clone, Debug, Default)]
pub struct DirectoryStore {
    root: Option<NodeId>,
    nodes: BTreeMap<NodeId, Node>,
    generation: u64,
    issued: u64,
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

    /// Retained metadata nodes, root and blocked entries included (the [`NODES`] budget).
    pub fn retained(&self) -> usize {
        self.nodes.len()
    }

    /// Drops the grant and every node (`revoke`).
    pub fn revoke(&mut self) {
        self.generation += 1;
        self.root = None;
        self.nodes.clear();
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
        self.nodes.insert(
            id,
            Node {
                path: evidence.path,
                chain: evidence.chain,
                kind: NodeKind::Directory,
                display: display.clone(),
                depth: 0,
            },
        );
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
    /// The folder must be inside the root and unchanged, and above [`DEPTH`]. Entries are
    /// admitted with [`admit`] before their `lstat`, so `.git` is never inspected, the first
    /// excess or refused name refuses everything, and enumeration stops there. After every
    /// [`PAGE`] admitted entries, and after the last shorter page, the host hears how many
    /// were admitted ([`ExplorerFs::page`]) and may stop the listing. Unchanged identities
    /// (same path, chain and kind) keep their ids. After a final revalidation of the folder,
    /// the sorted children must fit the byte budget; then the previous descendants that are
    /// neither listed again nor below an unchanged listed folder are pruned, and the grant
    /// must stay within [`NODES`]. The listing is committed whole and sorted at its end; a
    /// refused or stopped listing changes no held node or id (the counter of ids still
    /// advances for the entries it inspected).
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
            return Err(ExplorerError::Limit);
        }
        let (path, chain, depth) = (parent.path.clone(), parent.chain.clone(), parent.depth);
        let prefix = paths::descendant_prefix(&path);
        // Every node is searched; only descendants can share a child's path.
        let mut held: HashMap<&str, Vec<&Node>> = HashMap::new();
        for node in self
            .nodes
            .values()
            .filter(|node| node.path.starts_with(&prefix))
        {
            held.entry(node.path.as_str()).or_default().push(node);
        }
        let mut candidates: Vec<Node> = Vec::new();
        let mut dir = fs.open_dir(&path)?;
        while let Some(entry) = fs.next_entry(&mut dir) {
            let raw = entry?;
            let Admit::Inspect(name) = admit(candidates.len(), &raw)? else {
                continue;
            };
            let child = paths::join(&path, name);
            let stat = fs.lstat(&child)?;
            let kind = classify(stat.kind, stat.links);
            self.issued += 1;
            let fresh = NodeId(self.issued);
            // A child is inspected only on access; its identity and parent chain freeze now.
            let child_chain = format!("{}/{chain}", stat.identity);
            let child_id = held
                .get(child.as_str())
                .and_then(|nodes| {
                    nodes
                        .iter()
                        .find(|node| node.chain == child_chain && node.kind == kind)
                })
                .map_or(fresh, |node| node.display.id);
            candidates.push(Node {
                path: child,
                chain: child_chain,
                kind,
                display: ExplorerNode {
                    id: child_id,
                    name: name.to_owned(),
                    kind,
                },
                depth: depth + 1,
            });
            if candidates.len().is_multiple_of(page) && fs.page(candidates.len()) == Flow::Stop {
                return Err(ExplorerError::Canceled);
            }
        }
        if !candidates.len().is_multiple_of(page) && fs.page(candidates.len()) == Flow::Stop {
            return Err(ExplorerError::Canceled);
        }
        drop(dir);
        self.target(root, id, fs)?;
        let mut children: Vec<ExplorerNode> =
            candidates.iter().map(|c| c.display.clone()).collect();
        sort::sort_nodes(&mut children);
        limits::within_bytes(children.iter().map(|c| (c.name.as_str(), c.kind)))?;
        let mut listed: HashMap<&str, Vec<&Node>> = HashMap::new();
        for candidate in &candidates {
            listed
                .entry(candidate.display.name.as_str())
                .or_default()
                .push(candidate);
        }
        let replaced: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|&(&key, node)| {
                key != id && node.path.starts_with(&prefix) && !kept(node, &prefix, &listed)
            })
            .map(|(&key, _)| key)
            .collect();
        let added = candidates
            .iter()
            .filter(|c| !self.nodes.contains_key(&c.display.id))
            .count();
        if self.nodes.len() - replaced.len() + added > NODES {
            return Err(ExplorerError::Limit);
        }
        for key in &replaced {
            self.nodes.remove(key);
        }
        for candidate in candidates {
            self.nodes.entry(candidate.display.id).or_insert(candidate);
        }
        Ok(children)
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
    /// creation
    /// starts from a folder, a rename from a file whose parent folder is held with the chain
    /// the file extends; that folder must be above [`DEPTH`] (a missing parent is reported as
    /// the limit); the destination stays a direct child of it.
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
            self.nodes.values().find(|node| {
                Some(node.path.as_str()) == folder
                    && node.kind == NodeKind::Directory
                    && held.chain.ends_with(&format!("/{}", node.chain))
            })
        } else {
            Some(held)
        };
        let parent = parent
            .filter(|parent| parent.depth < DEPTH)
            .ok_or(ExplorerError::Limit)?;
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
    /// have the name in any case; a creation must leave room for one more entry and node;
    /// the proposed listing (without the renamed file, with the new name) must fit the byte
    /// budget; a renamed file must still be the held one; then the folder is verified again.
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
        let rename = target.operation.renames();
        if !rename && (children.len() >= ENTRIES || self.nodes.len() >= NODES) {
            return Err(ExplorerError::Limit.into());
        }
        let kind = if target.operation == Mutation::CreateDirectory {
            NodeKind::Directory
        } else {
            NodeKind::File
        };
        let proposed = children
            .iter()
            .filter(|child| !rename || child.id != target.node)
            .map(|child| (child.name.as_str(), child.kind))
            .chain([(target.name.as_str(), kind)]);
        limits::within_bytes(proposed)?;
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
    /// folder's, or the node budget is full. A node already held at the destination is
    /// reused only when it is that same file.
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
        if let Some(known) = self
            .nodes
            .values()
            .find(|node| node.path == target.destination)
        {
            return (known.chain == chain && known.kind == NodeKind::File)
                .then_some(known.display.id);
        }
        if self.nodes.len() >= NODES {
            return None;
        }
        let id = self.issue();
        let display = ExplorerNode {
            id,
            name: target.name.clone(),
            kind: NodeKind::File,
        };
        self.nodes.insert(
            id,
            Node {
                path: target.destination.clone(),
                chain: chain.to_owned(),
                kind: NodeKind::File,
                display,
                depth: target.parent_depth + 1,
            },
        );
        Some(id)
    }
}

/// Whether a previous descendant survives a new listing of its folder: it was listed again
/// with the same path and chain, or it lies below a listed folder whose chain it extends.
fn kept(node: &Node, prefix: &str, listed: &HashMap<&str, Vec<&Node>>) -> bool {
    let rest = &node.path[prefix.len()..];
    let (first, deeper) = match rest.find(paths::SEPARATOR) {
        Some(at) => (&rest[..at], true),
        None => (rest, false),
    };
    listed.get(first).is_some_and(|candidates| {
        candidates.iter().any(|candidate| {
            if deeper {
                candidate.kind == NodeKind::Directory
                    && node.chain.ends_with(&format!("/{}", candidate.chain))
            } else {
                node.chain == candidate.chain
            }
        })
    })
}
