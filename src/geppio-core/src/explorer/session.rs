//! `ExplorerSession`: the navigation state
//! shared by the Explorer activity panel and its widget, driven through the grant by an
//! [`ExplorerBridge`].
//!
//! The session holds the root, cached listings, expansion, per-folder errors,
//! the confirmed active file, focus and scroll, plus the session's half of a write
//! ([`ExplorerSession::mutate`]: the request check, the receipt's notice, the folder's new
//! listing and the focus). The editor following and the workspace flows stay with their
//! owners. Every operation is ignored while the session,
//! the editor or edit mode is busy; that gate belongs to the host, which calls these
//! operations one at a time. The bridge returns typed refusals.
//!
//! Listings are shared between the grant, a session and its copies, and the copies share the
//! index of which folder lists each node too, so copying a session costs per listed folder,
//! not per node. A new listing updates the index for its folder alone: the nodes it places
//! and the ones it forgets, with what was listed below them; the first change after a copy
//! copies the index once. The tree the rows show can be read by index
//! ([`ExplorerSession::shown_children`], [`ExplorerSession::shown_child`],
//! [`ExplorerSession::parent`], [`ExplorerSession::node`], [`ExplorerSession::path`]) without
//! building every row, and [`ExplorerSession::revision`] tells when those rows changed.
//!
//! The session's two messages stay until they are replaced; [`ExplorerSession::news`] gives each
//! one once, for whoever says it aloud.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use geppio_i18n::{Msg, Text, TextArg};

use super::limits::ExplorerError;
use super::listed::Listed;
use super::places::Places;
use super::write::{self, Mutation, Outcome, Receipt};
use super::{ExplorerNode, NodeId, NodeKind};
use geppio_fs::name as names;

mod disk;

/// The navigation calls of the `ExplorerBridge`, normally served by a
/// [`DirectoryStore`](super::DirectoryStore) and the host's folder picker.
pub trait ExplorerBridge {
    /// `select`: the picked and inspected root, or `Ok(None)` when the picker was canceled.
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError>;
    /// `list`: the sorted children of a held folder. No other folder's listing has their ids.
    fn list(&mut self, root: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError>;
    /// `release`: drops the grant.
    fn release(&mut self, root: NodeId) -> Result<(), ExplorerError>;
    /// Creating a file or a directory, or renaming a file: one write and its receipt. A bridge
    /// without writes refuses every request.
    fn mutate(&mut self, operation: Mutation, root: NodeId, node: NodeId, name: &str) -> Receipt {
        let _ = (operation, root, node, name);
        Receipt::refused(write::INVALID)
    }
}

/// The cached listings, by folder.
type Listings = BTreeMap<NodeId, Arc<Listed>>;

/// The folder that lists `id` and the node there, when that folder's listing has it.
fn placed<'a>(
    places: &Places,
    listings: &'a Listings,
    id: NodeId,
) -> Option<(NodeId, &'a ExplorerNode)> {
    let listing_of = |folder| listings.get(&folder).map(|listing| &**listing);
    let (folder, listing, at) = places.find(id, listing_of)?;
    Some((folder, listing.get(at)?))
}

/// A message of the session, the one time it is news ([`ExplorerSession::news`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct News {
    pub text: Text,
    /// It says why something that was asked for was not done.
    pub refused: bool,
}

/// The shared navigation state (`ExplorerState` plus the session's `focus` and `scroll`).
#[derive(Clone, Debug, Default)]
pub struct ExplorerSession {
    root: Option<ExplorerNode>,
    /// Each listed folder's children, shared with the grant and with the session's copies.
    children: Listings,
    /// The folder that lists each node reachable through the listings (none lists the root).
    /// Updated with every listing that changes ([`relist`](Self::relist)), so it always
    /// follows the listings, and shared with the session's copies until one of them changes a
    /// listing (a reset starts a new one). Following places from a node leads to the root: a
    /// node is placed under the folder that lists it, which is placed itself. A read finds the
    /// node in the listing its place names ([`placed`]).
    places: Arc<Places>,
    /// The work done on the index, for the counted tests.
    #[cfg(feature = "test-support")]
    work: SessionWork,
    /// Advances exactly when the rows change ([`revision`](Self::revision)); a session that
    /// replaces another goes on past it ([`replace_with`](Self::replace_with)).
    revision: u64,
    expanded: BTreeSet<NodeId>,
    errors: BTreeMap<NodeId, ExplorerError>,
    error: Option<Text>,
    active: Option<NodeId>,
    disk_version: u64,
    mutation_notice: Option<Text>,
    /// The panel's message and the last write's, until [`news`](Self::news) gave them.
    news: [Option<News>; 2],
    focus: Option<NodeId>,
    scroll: f64,
}

impl ExplorerSession {
    /// No folder open.
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts `next` in this session's place: an operation's result, or a new session once the
    /// project went. Whoever shows the session never sees one revision with two sets of rows:
    /// `next` keeps its revision when it is later than this one's, or equal with the same
    /// rows (an operation's copy that changed none); otherwise it goes on one past this one's.
    pub fn replace_with(&mut self, mut next: ExplorerSession) {
        let keeps = next.revision > self.revision
            || (next.revision == self.revision && next.same_rows_as(self));
        if !keeps {
            next.revision = self.revision + 1;
        }
        *self = next;
    }

    /// Whether the rows are certainly the same as `other`'s: the same listings (one shared
    /// index, so neither changed a listing since they were one session), root and expansion.
    fn same_rows_as(&self, other: &ExplorerSession) -> bool {
        Arc::ptr_eq(&self.places, &other.places)
            && self.root == other.root
            && self.expanded == other.expanded
    }

    /// The open root.
    pub fn root(&self) -> Option<&ExplorerNode> {
        self.root.as_ref()
    }
    /// The cached listing of a folder, if it was listed.
    pub fn children(&self, id: NodeId) -> Option<&[ExplorerNode]> {
        self.children.get(&id).map(|nodes| &nodes[..])
    }
    /// The cached listing of a folder as the session shares it: a copy costs a count, so a
    /// reader may keep it while it asks about the folder's children one by one.
    pub fn listing(&self, id: NodeId) -> Option<Arc<Listed>> {
        self.children.get(&id).cloned()
    }
    /// Every cached listing, by folder id.
    pub fn listings(&self) -> impl Iterator<Item = (NodeId, &[ExplorerNode])> {
        self.children.iter().map(|(&id, nodes)| (id, &nodes[..]))
    }
    /// Whether a folder is expanded.
    pub fn is_expanded(&self, id: NodeId) -> bool {
        self.expanded.contains(&id)
    }
    /// The expanded folder ids, ascending. This may briefly hold an id
    /// that a listing during [`toggle`](Self::toggle) detached; the next listing or refresh
    /// forgets it.
    pub fn expanded(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.expanded.iter().copied()
    }
    /// The refusal of a folder's last listing, shown inline with a retry.
    pub fn error_of(&self, id: NodeId) -> Option<ExplorerError> {
        self.errors.get(&id).copied()
    }
    /// Every per-folder refusal, by folder id.
    pub fn errors(&self) -> impl Iterator<Item = (NodeId, ExplorerError)> + '_ {
        self.errors.iter().map(|(&id, &error)| (id, error))
    }
    /// The panel-level feedback message.
    pub fn error(&self) -> Option<&Text> {
        self.error.as_ref()
    }
    /// Replaces the panel-level message (a project operation's refusal, or `None` when one
    /// starts).
    pub fn set_error(&mut self, error: Option<Text>) {
        self.news[0] = error.clone().map(|text| {
            // Who stopped a listing was not refused it.
            let refused = text.msg() != ExplorerError::Canceled.message();
            News { text, refused }
        });
        self.error = error;
    }
    /// The last write's message, cleared by a new root and a refresh.
    pub fn mutation_notice(&self) -> Option<&Text> {
        self.mutation_notice.as_ref()
    }
    /// Replaces the last write's message; `refused`: it says why the write was not made.
    fn set_notice(&mut self, notice: Option<Text>, refused: bool) {
        self.news[1] = notice.clone().map(|text| News { text, refused });
        self.mutation_notice = notice;
    }
    /// The panel's message and the last write's, each only the first time since it was set: the
    /// same words set again are news again.
    pub fn news(&mut self) -> [Option<News>; 2] {
        std::mem::take(&mut self.news)
    }
    /// The file whose open was confirmed (the selected tree item).
    pub fn active(&self) -> Option<NodeId> {
        self.active
    }
    /// Advances whenever the disk may have changed under cached results (refresh, refused
    /// listings, failed opens); other owners expire their results with it.
    pub fn disk_version(&self) -> u64 {
        self.disk_version
    }
    /// The roving focus as last set; see [`tree::focused`](super::tree::focused).
    pub fn focus(&self) -> Option<NodeId> {
        self.focus
    }
    /// Moves the roving focus.
    pub fn set_focus(&mut self, focus: Option<NodeId>) {
        self.focus = focus;
    }
    /// The tree's scroll offset, restored when a presentation remounts.
    pub fn scroll(&self) -> f64 {
        self.scroll
    }
    /// Remembers the tree's scroll offset.
    pub fn set_scroll(&mut self, scroll: f64) {
        self.scroll = scroll;
    }

    /// Opens a folder (`select`): a refusal keeps the current tree and shows the message, a
    /// canceled picker changes nothing, and a new root starts focused with its listing
    /// loaded and expanded (collapsed when its listing was stopped).
    pub fn select(&mut self, bridge: &mut impl ExplorerBridge) {
        self.set_error(None);
        match bridge.select() {
            Err(error) => self.set_error(Some(error.text())),
            Ok(None) => {}
            Ok(Some(root)) => {
                let id = root.id;
                self.scroll = 0.0;
                self.focus = Some(id);
                self.reset(Some(root));
                if self.load(id, bridge) {
                    self.expanded = BTreeSet::from([id]);
                    self.expansion_changed(id);
                }
            }
        }
    }

    /// Closes the folder (`release`).
    pub fn release(&mut self, bridge: &mut impl ExplorerBridge) {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return;
        };
        self.set_error(None);
        match bridge.release(root) {
            Err(error) => self.set_error(Some(error.text())),
            Ok(()) => {
                self.scroll = 0.0;
                self.focus = None;
                self.reset(None);
            }
        }
    }

    fn reset(&mut self, root: Option<ExplorerNode>) {
        // The rows become the new root alone, or none.
        let below = self
            .root
            .as_ref()
            .is_some_and(|old| self.shown_children(Some(old.id)) > 0);
        if self.root != root || below {
            self.revision += 1;
        }
        self.set_notice(None, false);
        self.root = root;
        self.children.clear();
        self.places = Arc::default();
        self.expanded.clear();
        self.errors.clear();
        self.active = None;
    }

    /// Whether expanding a folder lists it: never listed, or its last listing was refused.
    /// Unopened folders are never scanned.
    pub fn needs_listing(&self, id: NodeId) -> bool {
        !self.children.contains_key(&id) || self.errors.contains_key(&id)
    }

    /// Collapses an expanded folder or expands it (`toggle`), listing it first when
    /// [`needs_listing`](Self::needs_listing). A refused listing still expands, showing
    /// its error; a stopped one leaves the folder collapsed. Anything but a folder is
    /// ignored.
    pub fn toggle(&mut self, id: NodeId, kind: NodeKind, bridge: &mut impl ExplorerBridge) {
        if kind != NodeKind::Directory {
            return;
        }
        // The set is copied before listing and the copy is written back afterwards.
        let mut expanded = self.expanded.clone();
        if expanded.remove(&id) {
            self.expanded = expanded;
            self.expansion_changed(id);
            return;
        }
        if self.needs_listing(id) && !self.load(id, bridge) {
            return;
        }
        expanded.insert(id);
        self.expanded = expanded;
        self.expansion_changed(id);
    }

    /// Lists again only the root and the expanded folders reachable through expanded
    /// folders, depth first in tree order, skipping below a refused listing (`refresh`). Each
    /// listing updates the index for its folder alone, so a refresh costs its folders, not
    /// the tree. A stopped listing ends the refresh: the folders listed before it keep their
    /// new listings, the others their previous ones.
    pub fn refresh(&mut self, bridge: &mut impl ExplorerBridge) {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return;
        };
        self.set_error(None);
        self.set_notice(None, false);
        self.disk_version += 1;
        self.visit(root, bridge);
        self.forget_unreachable();
    }

    /// Lists `id` and the expanded folders below it; whether no listing was stopped.
    fn visit(&mut self, id: NodeId, bridge: &mut impl ExplorerBridge) -> bool {
        if !self.load(id, bridge) {
            return false;
        }
        if self.errors.contains_key(&id) {
            return true;
        }
        let Some(listed) = self.children.get(&id).cloned() else {
            return true;
        };
        listed.iter().all(|child| {
            child.kind != NodeKind::Directory
                || !self.expanded.contains(&child.id)
                || self.visit(child.id, bridge)
        })
    }

    /// Lists one folder and applies the result (`load`): a refusal is kept for that folder
    /// (its previous listing stays cached); a listing replaces the cache, clears the error
    /// (and the panel's message of a stopped listing), updates the index for that folder
    /// ([`Self::relist`]) and forgets the state of nodes no longer held; a listing the host
    /// stopped ([`ExplorerError::Canceled`]) changes nothing here but the panel's message,
    /// which says so (and no held node or id in the grant).
    /// Whether the listing was not stopped.
    pub fn load(&mut self, id: NodeId, bridge: &mut impl ExplorerBridge) -> bool {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return true;
        };
        match bridge.list(root, id) {
            Err(ExplorerError::Canceled) => {
                self.set_error(Some(ExplorerError::Canceled.text()));
                return false;
            }
            Err(error) => {
                self.errors.insert(id, error);
                self.disk_version += 1;
            }
            Ok(children) => self.take(id, children),
        }
        true
    }

    /// Applies folder `id`'s listing, which the grant holds: one just made ([`Self::load`]) or
    /// the one a write's receipt carries ([`Self::mutate`]).
    fn take(&mut self, id: NodeId, children: Arc<Listed>) {
        self.errors.remove(&id);
        // A listing that ends takes the place of the message of one that stopped.
        let stopped = ExplorerError::Canceled.message();
        if self
            .error
            .as_ref()
            .is_some_and(|error| error.msg() == stopped)
        {
            self.set_error(None);
        }
        // The rows change when the folder shows its children and they differ; an equal listing
        // (the grant answers the one it held when nothing changed) keeps the one held, so its
        // copies stay shared.
        let cached = self.children.get(&id);
        let same = cached.is_some_and(|held| Arc::ptr_eq(held, &children) || *held == children);
        let differs = !same && (cached.is_some() || !children.is_empty());
        if differs && self.shows_children_of(id) {
            self.revision += 1;
        }
        if !same {
            self.relist(id, children);
        }
        self.forget_unreachable();
    }

    /// Puts `listing` in the place of folder `id`'s cached one and updates the index for
    /// that folder alone: each node it lists is placed there, and each node it no longer lists
    /// is forgotten with everything listed below it (its listing, and whether it was
    /// expanded, refused or the active file). The cost is the runs of ids of the two listings
    /// and what went; the first change after a copy of the session also copies the index
    /// once. A folder the root does not reach keeps no listing.
    fn relist(&mut self, id: NodeId, listing: Arc<Listed>) {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return;
        };
        if id != root && self.placed(id).is_none() {
            self.children.remove(&id);
            return;
        }
        #[cfg(feature = "test-support")]
        if Arc::strong_count(&self.places) > 1 {
            self.work.copies += 1;
        }
        let places = Arc::make_mut(&mut self.places);
        let mut gone: Vec<NodeId> = Vec::new();
        if let Some(old) = self.children.insert(id, listing.clone()) {
            places.remove(id, &old);
            gone.extend(old.without(&listing));
        }
        let mut indexed = listing.len();
        while let Some(node) = gone.pop() {
            indexed += 1;
            self.expanded.remove(&node);
            self.errors.remove(&node);
            // A file goes with its folder's listing, so none below is looked at.
            if let Some(below) = self.children.remove(&node) {
                places.remove(node, &below);
                gone.extend(below.folders());
            }
        }
        places.insert(id, &listing);
        let is_held = |id: &NodeId| placed(places, &self.children, *id).is_some();
        self.active = self.active.filter(is_held);
        #[cfg(feature = "test-support")]
        {
            self.work.indexed += indexed;
        }
        #[cfg(not(feature = "test-support"))]
        let _ = indexed;
        // By the runs, which are what the index holds: the timed builds check this too, and an
        // answer from the disk is taken between two frames.
        debug_assert!(
            listing.runs().all(|(first, last)| {
                let is_there = |node| self.parent(node) == Some(id);
                is_there(first) && is_there(last)
            }),
            "the index places every node where its folder lists it"
        );
    }

    /// Forgets that nodes the session no longer holds were expanded, refused or the active
    /// file: an expansion written back after a listing detached its folder
    /// ([`Self::toggle`]). Its cost is that state's, not the tree's.
    fn forget_unreachable(&mut self) {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return;
        };
        let (places, listings) = (&self.places, &self.children);
        let reachable = |id: &NodeId| *id == root || placed(places, listings, *id).is_some();
        self.expanded.retain(|id| reachable(id));
        self.errors.retain(|id, _| reachable(id));
        self.active = self.active.filter(|id| reachable(id));
    }

    /// Opens a file through the document owner (`open`): `open(root, id)` confirms it or
    /// returns the editor's message. Confirmation selects the file; failure shows the
    /// message and advances [`disk_version`](Self::disk_version). Non-files are ignored.
    pub fn open(
        &mut self,
        id: NodeId,
        kind: NodeKind,
        open: impl FnOnce(NodeId, NodeId) -> Result<(), Option<Text>>,
    ) {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return;
        };
        if kind != NodeKind::File {
            return;
        }
        self.set_error(None);
        match open(root, id) {
            Ok(()) => self.active = Some(id),
            Err(error) => {
                self.set_error(error);
                self.disk_version += 1;
            }
        }
    }
}

/// The tree by index: what [`tree::rows`](super::tree::rows) shows, read one folder at a time
/// without building the rows. Walking [`Self::shown_children`] and [`Self::shown_child`] from
/// `None`, depth first, visits the rows in their order.
impl ExplorerSession {
    /// Advances exactly when the rows change: a new or released root, a new listing of a
    /// folder whose children are shown, and a shown folder with listed children expanded or
    /// collapsed. Focus, scroll, errors, notices and the active file leave it as it is. A copy
    /// goes on from the revision it was copied at; a session put in another's place with
    /// [`Self::replace_with`] never repeats a revision of it with other rows.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// How many rows sit directly below `parent`: for `None`, the root's row (one, or none
    /// without a folder); for a folder, its cached listing while it is expanded, else none.
    pub fn shown_children(&self, parent: Option<NodeId>) -> usize {
        match parent {
            None => usize::from(self.root.is_some()),
            Some(id) if self.expanded.contains(&id) => {
                self.children.get(&id).map_or(0, |nodes| nodes.len())
            }
            Some(_) => 0,
        }
    }

    /// The row at `index` directly below `parent`, in display order (see
    /// [`Self::shown_children`]).
    pub fn shown_child(&self, parent: Option<NodeId>, index: usize) -> Option<&ExplorerNode> {
        match parent {
            None => self.root.as_ref().filter(|_| index == 0),
            Some(id) if self.expanded.contains(&id) => self.children.get(&id)?.get(index),
            Some(_) => None,
        }
    }

    /// The node `id` when the session holds it: the root, or an entry of a listing reachable
    /// from it (shown or below a collapsed folder).
    pub fn node(&self, id: NodeId) -> Option<&ExplorerNode> {
        if let Some(root) = self.root.as_ref().filter(|root| root.id == id) {
            return Some(root);
        }
        self.placed(id).map(|(_, node)| node)
    }

    /// The folder that lists `id`; `None` for the root and for a node the session does not
    /// hold.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.placed(id).map(|(folder, _)| folder)
    }

    /// The root-relative display path of a held node, joined with `/` and empty for the root:
    /// its row's [`path`](super::tree::Row::path).
    pub fn path(&self, id: NodeId) -> Option<String> {
        let root = self.root.as_ref()?.id;
        let mut names = Vec::new();
        let mut current = id;
        while current != root {
            let (folder, node) = self.placed(current)?;
            names.push(node.name.as_str());
            current = folder;
        }
        names.reverse();
        Some(names.join("/"))
    }

    /// The folder that lists `id` and the node there; nothing for the root and for a node the
    /// session does not hold.
    fn placed(&self, id: NodeId) -> Option<(NodeId, &ExplorerNode)> {
        placed(&self.places, &self.children, id)
    }

    /// Whether `id` is a row: the root, or listed by an expanded folder that is a row.
    fn is_shown(&self, id: NodeId) -> bool {
        let mut current = id;
        loop {
            if self.root.as_ref().is_some_and(|root| root.id == current) {
                return true;
            }
            match self.placed(current) {
                Some((folder, _)) if self.expanded.contains(&folder) => current = folder,
                _ => return false,
            }
        }
    }

    /// Whether the rows show `id`'s children (when it has any): it is an expanded row.
    fn shows_children_of(&self, id: NodeId) -> bool {
        self.expanded.contains(&id) && self.is_shown(id)
    }

    /// `id` was just expanded or collapsed: the rows changed when it is a row with listed
    /// children.
    fn expansion_changed(&mut self, id: NodeId) {
        if self
            .children
            .get(&id)
            .is_some_and(|nodes| !nodes.is_empty())
            && self.is_shown(id)
        {
            self.revision += 1;
        }
    }
}

impl ExplorerSession {
    /// A write requested from the name form (`mutate`), run through `bridge`.
    ///
    /// The node must still be listed where the form found it (the root, or a child of
    /// `parent`) with the operation's kind, the name must be allowed and a rename needs its
    /// parent and a name that differs in more than case; otherwise only the notice
    /// [`write::CHECK_NAME`] is set. The receipt's message becomes the notice, and a listing it
    /// carries becomes the receiving folder's, a refusal's included (it shows what already has
    /// the name). Unless the write was refused, the folder is expanded, and listed again when
    /// the listing carried is not proven or there is none (its refusal or a stopped listing
    /// appends [`write::TREE_NOT_UPDATED`]; what the write made or renamed shows all the same,
    /// since the grant holds it so). A confirmed folder or rename moves the focus to the new
    /// name (or the folder). A confirmed file takes the focus when the new listing shows the
    /// very node the write registered, else [`write::NOT_OPENED`] is appended. That file is
    /// returned: the host opens it in the editor next ([`Self::open_failed`] when it cannot).
    ///
    /// A refused write leaves [`Self::disk_version`] as it is, whatever listing it brings: it
    /// changed nothing on the disk. Any other write advances it.
    pub fn mutate(
        &mut self,
        operation: Mutation,
        node: NodeId,
        parent: Option<NodeId>,
        name: &str,
        bridge: &mut impl ExplorerBridge,
    ) -> Option<NodeId> {
        let root = self.root.clone()?;
        let target = if node == root.id {
            Some(root.clone())
        } else {
            parent
                .and_then(|parent| self.children.get(&parent))
                .and_then(|children| children.iter().find(|child| child.id == node))
                .cloned()
        };
        let rename = operation.renames();
        let refused = match &target {
            None => true,
            Some(target) => {
                names::created(name).is_err()
                    || target.kind != operation.source_kind()
                    || rename && (parent.is_none() || write::same_folded(&target.name, name))
            }
        };
        if refused {
            self.set_notice(Some(write::CHECK_NAME.into()), true);
            return None;
        }
        let directory = if rename {
            parent.unwrap_or(root.id)
        } else {
            node
        };
        self.set_error(None);
        self.set_notice(None, false);
        let receipt = bridge.mutate(operation, root.id, node, name);
        self.set_notice(Some(receipt.message), receipt.outcome == Outcome::Refused);
        if let Some(listing) = receipt.listing {
            self.take(directory, listing);
        }
        if receipt.outcome == Outcome::Refused {
            return None;
        }
        self.disk_version += 1;
        if !receipt.proven
            && (!self.load(directory, bridge) || self.errors.contains_key(&directory))
        {
            self.notice_append(write::TREE_NOT_UPDATED, None);
            return None;
        }
        if self.expanded.insert(directory) {
            self.expansion_changed(directory);
        }
        let Outcome::Confirmed { created } = receipt.outcome else {
            return None;
        };
        let child = self
            .children
            .get(&directory)
            .and_then(|children| find_child(children, name, false))
            .cloned();
        if operation != Mutation::CreateFile {
            self.focus = Some(child.map_or(directory, |child| child.id));
            return None;
        }
        match child {
            Some(child) if child.kind == NodeKind::File && Some(child.id) == created => {
                self.focus = Some(child.id);
                Some(child.id)
            }
            _ => {
                self.notice_append(write::NOT_OPENED, None);
                None
            }
        }
    }

    /// The created file did not open: the notice says so and why (the editor's message,
    /// [`write::NOT_OPENED_BECAUSE`], or [`write::NOT_OPENED`]'s advice when the editor was
    /// busy).
    pub fn open_failed(&mut self, reason: Option<Text>) {
        match reason {
            Some(reason) => self.notice_append(write::NOT_OPENED_BECAUSE, Some(reason)),
            None => self.notice_append(write::NOT_OPENED, None),
        }
    }

    /// The notice `tail`, whose `{0}` is the current notice (empty without one) and whose
    /// `{1}` is `reason`.
    fn notice_append(&mut self, tail: Msg, reason: Option<Text>) {
        let current = self
            .mutation_notice
            .take()
            .map_or_else(|| TextArg::from(""), TextArg::from);
        let mut notice = Text::new(tail).arg(current);
        if let Some(reason) = reason {
            notice = notice.arg(reason);
        }
        self.set_notice(Some(notice), false);
    }
}

/// The display association of a tab's name in a listing. The exact
/// name wins; with `case_insensitive` (Windows), a unique lowercase match is accepted and
/// an ambiguous one is not. This never authorizes a native operation.
pub fn find_child<'a>(
    nodes: &'a [ExplorerNode],
    name: &str,
    case_insensitive: bool,
) -> Option<&'a ExplorerNode> {
    let exact = nodes.iter().find(|node| node.name == name);
    if exact.is_some() || !case_insensitive {
        return exact;
    }
    let folded = name.to_lowercase();
    let mut matches = nodes
        .iter()
        .filter(|node| node.name.to_lowercase() == folded);
    match (matches.next(), matches.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// The work a session did on its index, for the counted tests (the `test-support` feature): it
/// grows with the listings that changed, never with the nodes held elsewhere.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionWork {
    /// Nodes the index placed, and those looked at because they went.
    pub indexed: usize,
    /// Copies of the whole index, made by the first change after a copy of the session.
    pub copies: usize,
}

#[cfg(feature = "test-support")]
impl ExplorerSession {
    /// The work done on the index since the session was made or this was last called (a
    /// copy of the session carries the count it was copied with).
    pub fn take_work(&mut self) -> SessionWork {
        std::mem::take(&mut self.work)
    }

    /// How many nodes the index places: exactly the nodes of the listings it holds.
    pub fn indexed(&self) -> usize {
        self.places.covered()
    }
}
