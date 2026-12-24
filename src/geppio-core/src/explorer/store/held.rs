//! What the navigation grant holds: the selected root and, for each folder it listed, the
//! shared listing with each child's own identity beside it. A node keeps neither its path nor
//! its ancestors' identities: both are built when an operation asks. Only this module builds a
//! held node's path and chain ([`HeldNode`]) and a listed folder ([`Folder`]).
//!
//! The rules every change keeps:
//!
//! 1. An id is issued once, in increasing order, and never used again; a revocation releases
//!    everything held ([`HeldNodes::release`]).
//! 2. While a node is held, its kind and the folder that lists it never change, and neither do a
//!    folder's name and identity. Only a file's entry changes, in two ways, each after a write
//!    of the application's own was confirmed:
//!    - its identity, when the write replaced exactly the file held ([`HeldNodes::identify`],
//!      called by `super::replaced` alone);
//!    - its name, when the write renamed it, with the identity found at the new name
//!      ([`HeldNodes::place`], called by `super::mutation` alone): the same volume and index,
//!      and the creation time, which the new name may have changed.
//!
//!    This stands in for storing a path and a chain with each node; those built now are the
//!    right ones because:
//!    - a chain holds identities and no names. The ones above a node are its folders', which
//!      never change, so that part is the chain frozen when the node was listed;
//!    - a node's own identity is the last one witnessed for it, by the listing of its folder or
//!      by the confirmed write;
//!    - a file holds nothing below it, so no other node's path or chain changes with its entry;
//!    - a write that kept a path and a chain from before such a change compares both, whole,
//!      with those built now ([`HeldNode::is`]), and is refused as stale.
//! 3. A listing keeps an id only for the same name, identity and kind in the same folder. An
//!    id that is not kept goes with everything held below it.
//! 4. A path and a chain are built only through folders held here, from the node up to the
//!    current root ([`HeldNodes::node`]). A way that breaks, or that is longer than [`DEPTH`],
//!    gives nothing, which every caller refuses as stale: never a shorter path.
//! 5. Identities, paths and chains stay in the grant: the listing that leaves it carries ids,
//!    names and kinds.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use geppio_fs::name::MAX_UNITS;
use geppio_fs::path::native::{self as paths, SEPARATOR};

use crate::explorer::identity::{self, FileId};
use crate::explorer::limits::{DEPTH, HELD_BYTES, NODE_BYTES, TOTAL};
use crate::explorer::listed::Listed;
use crate::explorer::places::Places;
use crate::explorer::store::inspect::Evidence;
use crate::explorer::{ExplorerNode, NodeId, NodeKind, sort};

// As many nodes as the ceiling allows, with the longest names of one-byte characters, fit in
// the byte budget, and the path and chain of the deepest root in what is left: only names of
// longer characters (a name's unit takes three bytes of UTF-8 at most) meet it before the ceiling.
const _: () = assert!(TOTAL * (MAX_UNITS + NODE_BYTES) < HELD_BYTES);

/// The bytes a node named `name` holds, as [`HELD_BYTES`] counts them.
fn node_bytes(name: &str) -> usize {
    name.len() + NODE_BYTES
}

/// The selected root: the only node whose path and identity chain are kept.
#[derive(Clone, Debug)]
pub(super) struct Root {
    pub(super) node: ExplorerNode,
    pub(super) at: Evidence,
}

impl Root {
    fn bytes(&self) -> usize {
        node_bytes(&self.node.name) + self.at.path.len() + self.at.chain.len()
    }
}

/// What a held folder holds below it, at every depth: its nodes and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Holds {
    pub(super) nodes: usize,
    pub(super) bytes: usize,
}

impl Holds {
    /// These and `more`.
    pub(super) fn and(self, more: Holds) -> Holds {
        Holds {
            nodes: self.nodes + more.nodes,
            bytes: self.bytes + more.bytes,
        }
    }

    /// These without `less`, which they count.
    pub(super) fn without(self, less: Holds) -> Holds {
        Holds {
            nodes: self.nodes.saturating_sub(less.nodes),
            bytes: self.bytes.saturating_sub(less.bytes),
        }
    }

    /// One node named `name`.
    pub(super) fn one(name: &str) -> Holds {
        Holds {
            nodes: 1,
            bytes: node_bytes(name),
        }
    }
}

/// A listed folder. Its listing never changes: a folder listed again with a difference is
/// another one.
#[derive(Clone, Debug)]
pub(super) struct Folder {
    listing: Arc<Listed>,
    /// Each child's identity, frozen when it was listed, in the listing's order. A look shares
    /// both ([`super::Look`]), and while it does a change of either gives this folder another
    /// address for it ([`Folder::is`]).
    identities: Arc<[FileId]>,
    /// What it holds below it, at every depth.
    under: Holds,
    /// The folder's change time when the listing was taken as all that the folder held. While the
    /// folder still has it, the listing is used as it is, within the limits accepted in
    /// `docs/architecture/security.md` (File system). Nothing when that is not known.
    as_of: Option<u64>,
    /// How often the folder was listed again and held the same.
    again: u64,
}

impl Folder {
    /// The folder that lists `children`, in display order, each with its identity, holds
    /// `under` below it, and is known to list all that the folder held at `as_of`.
    fn of(children: Vec<(ExplorerNode, FileId)>, under: Holds, as_of: Option<u64>) -> Self {
        let (nodes, identities): (Vec<ExplorerNode>, Vec<FileId>) = children.into_iter().unzip();
        Self {
            listing: Listed::shared(nodes),
            identities: identities.into(),
            under,
            as_of,
            again: 0,
        }
    }

    /// Whether nothing of the folder itself changed here between the two, and it was not listed
    /// in between: the very same identities, found the same as often. Another listing comes with
    /// identities of its own. What the two hold below them may differ.
    pub(super) fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.identities, &other.identities) && self.again == other.again
    }

    /// Its children, each with its identity, in display order.
    pub(super) fn children(&self) -> impl Iterator<Item = (&ExplorerNode, FileId)> {
        self.listing.iter().zip(self.identities.iter().copied())
    }

    /// Its children that `other` does not list, each with its identity, by ascending id.
    pub(super) fn without(&self, other: &Listed) -> impl Iterator<Item = (&ExplorerNode, FileId)> {
        let gone = self.listing.without(other).into_iter();
        gone.filter_map(|id| {
            let at = self.listing.position(id)?;
            Some((self.listing.get(at)?, *self.identities.get(at)?))
        })
    }

    /// The change time it had when its listing was taken as all that it held.
    pub(super) fn as_of(&self) -> Option<u64> {
        self.as_of
    }

    /// Its children, as everybody shares them.
    pub(super) fn listing(&self) -> &Arc<Listed> {
        &self.listing
    }

    /// What it holds below it, at every depth.
    pub(super) fn under(&self) -> Holds {
        self.under
    }
}

/// A held node as one operation uses it, its path and chain built for that operation
/// ([`HeldNodes::node`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HeldNode<'a> {
    node: &'a ExplorerNode,
    path: Cow<'a, str>,
    chain: Cow<'a, str>,
    depth: usize,
    parent: Option<NodeId>,
}

impl HeldNode<'_> {
    pub(super) fn id(&self) -> NodeId {
        self.node.id
    }

    pub(super) fn kind(&self) -> NodeKind {
        self.node.kind
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }

    pub(super) fn chain(&self) -> &str {
        &self.chain
    }

    /// Its depth below the root, which is 0.
    pub(super) fn depth(&self) -> usize {
        self.depth
    }

    /// The held folder that lists it; none for the root.
    pub(super) fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    /// Its path and its chain, for a caller that keeps them.
    pub(super) fn into_evidence(self) -> Evidence {
        Evidence {
            path: self.path.into_owned(),
            chain: self.chain.into_owned(),
        }
    }

    /// Whether it is the node an operation recorded as `path`, `chain` and `kind`.
    pub(super) fn is(&self, path: &str, chain: &str, kind: NodeKind) -> bool {
        self.path == path && self.chain == chain && self.node.kind == kind
    }
}

/// One step of the way from a node up to the root: the node, its identity and the folder that
/// lists it.
struct Step<'a> {
    node: &'a ExplorerNode,
    identity: FileId,
    folder: NodeId,
}

/// The root and the listed folders of a grant.
#[derive(Clone, Debug, Default)]
pub(super) struct HeldNodes {
    root: Option<Root>,
    /// Every listed folder, all of them held.
    folders: HashMap<NodeId, Folder>,
    /// The folder of every node but the root.
    places: Places,
    /// The paths built, for the counted tests.
    #[cfg(feature = "test-support")]
    built: Built,
}

impl HeldNodes {
    /// Holds the root `node` alone, whose inspection found `at`.
    pub(super) fn of(node: ExplorerNode, mut at: Evidence) -> Self {
        at.chain.shrink_to_fit();
        Self {
            root: Some(Root { node, at }),
            ..Self::default()
        }
    }

    /// The root without anything listed below it.
    pub(super) fn root_only(&self) -> Self {
        Self {
            root: self.root.clone(),
            ..Self::default()
        }
    }

    /// Everything held, which nothing answers for any more.
    pub(super) fn release(&mut self) -> Self {
        std::mem::take(self)
    }

    /// The selected root.
    pub(super) fn root(&self) -> Option<&Root> {
        self.root.as_ref()
    }

    /// The selected root when its id is `id`.
    pub(super) fn root_named(&self, id: NodeId) -> Option<&Root> {
        self.root.as_ref().filter(|root| root.node.id == id)
    }

    /// Everything held: the root and what is below it.
    pub(super) fn total(&self) -> Holds {
        self.root.as_ref().map_or_else(Holds::default, |root| {
            let own = Holds {
                nodes: 1,
                bytes: root.bytes(),
            };
            own.and(self.under(root.node.id))
        })
    }

    /// What is held below node `id`, at every depth: nothing unless it is a listed folder.
    pub(super) fn under(&self, id: NodeId) -> Holds {
        self.folders
            .get(&id)
            .map_or_else(Holds::default, |folder| folder.under)
    }

    /// The listing held for folder `id`.
    pub(super) fn listing(&self, id: NodeId) -> Option<&Arc<Listed>> {
        self.folders.get(&id).map(|folder| &folder.listing)
    }

    /// What is held for folder `id`, when it was listed.
    pub(super) fn listed(&self, id: NodeId) -> Option<&Folder> {
        self.folders.get(&id)
    }

    /// Folder `id` was listed again and holds what the listing held for it says: that listing,
    /// which stays, now known as of `as_of`.
    pub(super) fn unchanged(&mut self, id: NodeId, as_of: Option<u64>) -> Option<Arc<Listed>> {
        let folder = self.folders.get_mut(&id)?;
        folder.as_of = as_of;
        folder.again += 1;
        Some(folder.listing.clone())
    }

    /// The children held for folder `id`, each with its identity, in display order.
    pub(super) fn children(&self, id: NodeId) -> impl Iterator<Item = (&ExplorerNode, FileId)> {
        self.folders.get(&id).into_iter().flat_map(Folder::children)
    }

    /// The file held at `path` (in any case) whose whole identity chain is `chain`. It goes down
    /// from the root, each step found in its folder by its identity and its name, so it looks at
    /// the folders on the way and at no other: `looked` counts the entries it read.
    pub(super) fn file(&self, path: &str, chain: &str, looked: &mut usize) -> Option<NodeId> {
        let root = self.root.as_ref()?;
        let below = chain.strip_suffix(root.at.chain.as_str())?;
        let own = below.strip_suffix('/')?.split('/').map(FileId::parse);
        let names = paths::ancestors(path).map(|(_, name)| name);
        let way: Vec<_> = own.zip(names).collect();
        let mut at = root.node.id;
        for (left, step) in way.iter().enumerate().rev() {
            let (Some(identity), Some(name)) = *step else {
                return None;
            };
            let kind = if left == 0 {
                NodeKind::File
            } else {
                NodeKind::Directory
            };
            let mut children = self.children(at).inspect(|_| *looked += 1);
            let found = children.find(|(node, own)| {
                *own == identity && node.kind == kind && paths::same_canonical(&node.name, name)
            });
            at = found?.0.id;
        }
        // The way was found by identities and names: only the root's own path is left to compare.
        paths::same_canonical(self.node(at)?.path(), path).then_some(at)
    }

    /// Puts `identity` in the place of node `id`'s own. Whether it is held (not the root).
    pub(super) fn identify(&mut self, id: NodeId, identity: FileId) -> bool {
        let listing_of = |folder| Some(&*self.folders.get(&folder)?.listing);
        let found = self.places.find(id, listing_of);
        let Some((folder, at)) = found.map(|(folder, _, at)| (folder, at)) else {
            return false;
        };
        let held = self.folders.get_mut(&folder);
        // A look that has them keeps the ones from before.
        let own = held.and_then(|held| Arc::make_mut(&mut held.identities).get_mut(at));
        let Some(own) = own else {
            return false;
        };
        *own = identity;
        true
    }

    /// The held node `id` with its path and its identity chain, or nothing when it is not
    /// held, which includes a node whose way up does not reach the current root.
    ///
    /// The chain is each identity as it was frozen when its folder listed it: it is compared
    /// with the one an inspection finds now, so an object replaced anywhere on the way is
    /// refused.
    pub(super) fn node(&self, id: NodeId) -> Option<HeldNode<'_>> {
        let root = self.root.as_ref()?;
        let way = self.way(id, root.node.id)?;
        let Some(first) = way.first() else {
            return Some(HeldNode {
                node: &root.node,
                path: Cow::Borrowed(&root.at.path),
                chain: Cow::Borrowed(&root.at.chain),
                depth: 0,
                parent: None,
            });
        };
        #[cfg(feature = "test-support")]
        self.built.count();
        let names: usize = way.iter().map(|step| step.node.name.len() + 1).sum();
        let mut path = String::with_capacity(root.at.path.len() + names);
        path.push_str(&root.at.path);
        for step in way.iter().rev() {
            // As `paths::join`: a volume's root already ends with the separator.
            if !path.ends_with(SEPARATOR) {
                path.push(SEPARATOR);
            }
            path.push_str(&step.node.name);
        }
        let identities = way.iter().map(|step| step.identity);
        Some(HeldNode {
            node: first.node,
            path: Cow::Owned(path),
            chain: Cow::Owned(identity::chain(identities, Some(&root.at.chain))),
            depth: way.len(),
            parent: Some(first.folder),
        })
    }

    /// The way from `id` up to `root`: the node first and the root's child last, empty for the
    /// root itself. Nothing when a step is missing or the root is not reached in [`DEPTH`]
    /// steps, the most a listed node is below it.
    fn way(&self, id: NodeId, root: NodeId) -> Option<Vec<Step<'_>>> {
        let mut way = Vec::new();
        let mut at = id;
        while at != root {
            if way.len() == DEPTH {
                return None;
            }
            let step = self.step(at)?;
            at = step.folder;
            way.push(step);
        }
        Some(way)
    }

    /// Node `id` as the folder that lists it holds it.
    fn step(&self, id: NodeId) -> Option<Step<'_>> {
        let listing_of = |folder| Some(&*self.folders.get(&folder)?.listing);
        let (folder, listing, at) = self.places.find(id, listing_of)?;
        Some(Step {
            node: listing.get(at)?,
            identity: *self.folders.get(&folder)?.identities.get(at)?,
            folder,
        })
    }

    /// The folder that lists `children`, each with its identity, in any order: sorted, counting
    /// below it what each child that is held already holds, and known as of `as_of`.
    pub(super) fn folder(
        &self,
        mut children: Vec<(ExplorerNode, FileId)>,
        as_of: Option<u64>,
    ) -> Folder {
        sort::sort_by_name(&mut children, |(node, _)| (node.name.as_str(), node.kind));
        let under = children.iter().fold(Holds::default(), |under, (node, _)| {
            under.and(Holds::one(&node.name)).and(self.under(node.id))
        });
        Folder::of(children, under, as_of)
    }

    /// Folder `id` with another `listing`, and the identities in its order, known as of `as_of`.
    /// The children that went were `went` themselves, and those that came are `came` and hold
    /// nothing. The others bring what is held below them, so it is told from what the folder held
    /// already, and only what went is looked at.
    pub(super) fn relisted(
        &self,
        id: NodeId,
        (listing, identities): (Listed, Arc<[FileId]>),
        (went, came): (Holds, Holds),
        as_of: Option<u64>,
    ) -> Folder {
        let gone = self.listing(id).map(|old| old.without(&listing));
        let below = gone.into_iter().flatten().map(|gone| self.under(gone));
        let left = below.fold(self.under(id).without(went), Holds::without);
        Folder {
            listing: Arc::new(listing),
            identities,
            under: left.and(came),
            as_of,
            again: 0,
        }
    }

    /// Puts `folder` in the place of what is held for folder `id`. The children it had and
    /// does not list any more go with everything held below them. Returns how many nodes it
    /// looked at for that.
    pub(super) fn replace(&mut self, id: NodeId, folder: Folder) -> usize {
        let (before, now) = (self.under(id), folder.under);
        let mut visited = 0;
        if let Some(old) = self.folders.remove(&id) {
            self.places.remove(id, &old.listing);
            visited = self.forget(old.listing.without(&folder.listing));
        }
        self.places.insert(id, &folder.listing);
        self.folders.insert(id, folder);
        self.recount_above(id, before, now);
        visited
    }

    /// Releases the nodes `gone`, which no folder lists any more, with everything held below
    /// them. A file goes with its folder's listing, so none below them is looked at. Returns how
    /// many nodes were.
    fn forget(&mut self, mut gone: Vec<NodeId>) -> usize {
        let mut visited = 0;
        while let Some(node) = gone.pop() {
            visited += 1;
            if let Some(folder) = self.folders.remove(&node) {
                self.places.remove(node, &folder.listing);
                gone.extend(folder.listing.folders());
            }
        }
        visited
    }

    /// Puts `node`, with its `identity`, at its place in folder `id`'s listing: a new entry, or
    /// one the folder lists already (its id), which leaves its old place. What is held below it
    /// stays. The folder's new listing, known as of `as_of`; nothing when the folder was never
    /// listed, since one entry is not what it holds.
    pub(super) fn place(
        &mut self,
        id: NodeId,
        node: ExplorerNode,
        identity: FileId,
        as_of: Option<u64>,
    ) -> Option<Arc<Listed>> {
        let listed = self.listing(id)?.len();
        let mut under = self.under(id).and(Holds::one(&node.name));
        let mut children = Vec::with_capacity(listed + 1);
        for (child, frozen) in self.children(id) {
            if child.id == node.id {
                under = under.without(Holds::one(&child.name));
            } else {
                children.push((child.clone(), frozen));
            }
        }
        let place = (node.name.as_str(), node.kind);
        let at = children.partition_point(|(child, _): &(ExplorerNode, FileId)| {
            sort::compare((&child.name, child.kind), place).is_lt()
        });
        children.insert(at, (node, identity));
        let folder = Folder::of(children, under, as_of);
        let listing = folder.listing.clone();
        self.replace(id, folder);
        Some(listing)
    }

    /// The counts of the folders above `id`, which held `before` below it and now holds `now`:
    /// one step per level.
    fn recount_above(&mut self, id: NodeId, before: Holds, now: Holds) {
        let mut at = id;
        for _ in 0..DEPTH {
            let Some(folder) = self.step(at).map(|step| step.folder) else {
                return;
            };
            if let Some(held) = self.folders.get_mut(&folder) {
                held.under = held.under.and(now).without(before);
            }
            at = folder;
        }
    }
}

/// How many paths and chains were built. They are built through a shared reference, and the
/// grant travels between threads, so the count is atomic.
#[cfg(feature = "test-support")]
#[derive(Debug, Default)]
struct Built(std::sync::atomic::AtomicUsize);

#[cfg(feature = "test-support")]
impl Built {
    fn count(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(feature = "test-support")]
impl Clone for Built {
    fn clone(&self) -> Self {
        Self(self.0.load(std::sync::atomic::Ordering::Relaxed).into())
    }
}

#[cfg(feature = "test-support")]
impl HeldNodes {
    /// The paths built since the root was selected or this was last called, each with its
    /// chain (the root's are kept, not built).
    pub(super) fn take_built(&mut self) -> usize {
        std::mem::take(self.built.0.get_mut())
    }

    /// Whether what is kept beside the listings agrees with them, recomputed from the listings
    /// themselves: every folder is held (the root, or a folder that a held one lists), lists
    /// its children in display order and has an identity for each; the places are the
    /// listings' runs; no id is past `issued`; and each folder's count and bytes of what is
    /// below it, at every depth, are the ones kept for it. The first disagreement, or `Ok`.
    pub(super) fn agree(&self, issued: u64) -> Result<(), String> {
        let Some(root) = &self.root else {
            let empty = self.folders.is_empty() && self.places == Places::default();
            return if empty {
                Ok(())
            } else {
                Err("without a root, nothing is held".to_owned())
            };
        };
        let mut places = Places::default();
        let mut last = root.node.id.0;
        for (&id, folder) in &self.folders {
            let kind = self.node(id).map(|held| held.node.kind);
            if kind != Some(NodeKind::Directory) {
                return Err(format!("{id:?} is listed, but held as {kind:?}"));
            }
            let (nodes, identities) = (folder.listing.len(), folder.identities.len());
            if nodes != identities {
                return Err(format!("{id:?}: {nodes} nodes, {identities} identities"));
            }
            let ordered = folder
                .listing
                .is_sorted_by(|a, b| sort::compare((&a.name, a.kind), (&b.name, b.kind)).is_lt());
            if !ordered {
                return Err(format!("{id:?} lists its children out of order"));
            }
            last = folder.listing.iter().map(|n| n.id.0).fold(last, u64::max);
            places.insert(id, &folder.listing);
            let found = self.recount(id);
            if found != folder.under {
                let kept = folder.under;
                return Err(format!("below {id:?}: held {found:?}, counted {kept:?}"));
            }
        }
        if places != self.places {
            return Err("the places are not the listings' runs".to_owned());
        }
        if last > issued {
            return Err(format!("{last} is held, but only {issued} ids were issued"));
        }
        Ok(())
    }

    /// What is held below `id`, counted node by node from the listings.
    fn recount(&self, id: NodeId) -> Holds {
        let mut found = Holds::default();
        let mut pending = vec![id];
        while let Some(next) = pending.pop() {
            for node in self
                .listing(next)
                .into_iter()
                .flat_map(|nodes| nodes.iter())
            {
                found = found.and(Holds::one(&node.name));
                pending.push(node.id);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests;
