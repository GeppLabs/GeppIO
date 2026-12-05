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

use std::collections::{BTreeMap, BTreeSet};

use geppio_i18n::{Msg, Text, TextArg};

use super::limits::ExplorerError;
use super::write::{self, Mutation, Outcome, Receipt};
use super::{ExplorerNode, NodeId, NodeKind};
use geppio_fs::name as names;

/// The navigation calls of the `ExplorerBridge`, normally served by a
/// [`DirectoryStore`](super::DirectoryStore) and the host's folder picker.
pub trait ExplorerBridge {
    /// `select`: the picked and inspected root, or `Ok(None)` when the picker was canceled.
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError>;
    /// `list`: the sorted children of a held folder.
    fn list(&mut self, root: NodeId, id: NodeId) -> Result<Vec<ExplorerNode>, ExplorerError>;
    /// `release`: drops the grant.
    fn release(&mut self, root: NodeId) -> Result<(), ExplorerError>;
    /// Creating a file or a directory, or renaming a file: one write and its receipt. A bridge
    /// without writes refuses every request.
    fn mutate(&mut self, operation: Mutation, root: NodeId, node: NodeId, name: &str) -> Receipt {
        let _ = (operation, root, node, name);
        Receipt::refused(write::INVALID)
    }
}

/// The shared navigation state (`ExplorerState` plus the session's `focus` and `scroll`).
#[derive(Clone, Debug, Default)]
pub struct ExplorerSession {
    root: Option<ExplorerNode>,
    children: BTreeMap<NodeId, Vec<ExplorerNode>>,
    expanded: BTreeSet<NodeId>,
    errors: BTreeMap<NodeId, ExplorerError>,
    error: Option<Text>,
    active: Option<NodeId>,
    disk_version: u64,
    mutation_notice: Option<Text>,
    focus: Option<NodeId>,
    scroll: f64,
}

impl ExplorerSession {
    /// No folder open.
    pub fn new() -> Self {
        Self::default()
    }

    /// The open root.
    pub fn root(&self) -> Option<&ExplorerNode> {
        self.root.as_ref()
    }
    /// The cached listing of a folder, if it was listed.
    pub fn children(&self, id: NodeId) -> Option<&[ExplorerNode]> {
        self.children.get(&id).map(Vec::as_slice)
    }
    /// Every cached listing, by folder id.
    pub fn listings(&self) -> impl Iterator<Item = (NodeId, &[ExplorerNode])> {
        self.children
            .iter()
            .map(|(&id, nodes)| (id, nodes.as_slice()))
    }
    /// Whether a folder is expanded.
    pub fn is_expanded(&self, id: NodeId) -> bool {
        self.expanded.contains(&id)
    }
    /// The expanded folder ids, ascending. This may briefly hold an id
    /// that a listing during [`toggle`](Self::toggle) detached; the next prune drops it.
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
        self.error = error;
    }
    /// The last write's message, cleared by a new root and a refresh.
    pub fn mutation_notice(&self) -> Option<&Text> {
        self.mutation_notice.as_ref()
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
    /// loaded and expanded.
    pub fn select(&mut self, bridge: &mut impl ExplorerBridge) {
        self.error = None;
        match bridge.select() {
            Err(error) => self.error = Some(error.message().into()),
            Ok(None) => {}
            Ok(Some(root)) => {
                let id = root.id;
                self.scroll = 0.0;
                self.focus = Some(id);
                self.reset(Some(root));
                self.load(id, bridge);
                self.expanded = BTreeSet::from([id]);
            }
        }
    }

    /// Closes the folder (`release`).
    pub fn release(&mut self, bridge: &mut impl ExplorerBridge) {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return;
        };
        self.error = None;
        match bridge.release(root) {
            Err(error) => self.error = Some(error.message().into()),
            Ok(()) => {
                self.scroll = 0.0;
                self.focus = None;
                self.reset(None);
            }
        }
    }

    fn reset(&mut self, root: Option<ExplorerNode>) {
        self.mutation_notice = None;
        self.root = root;
        self.children.clear();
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
    /// its error. Files and blocked entries are ignored.
    pub fn toggle(&mut self, id: NodeId, kind: NodeKind, bridge: &mut impl ExplorerBridge) {
        if kind != NodeKind::Directory {
            return;
        }
        // The set is copied before listing and the copy is written back afterwards.
        let mut expanded = self.expanded.clone();
        if expanded.remove(&id) {
            self.expanded = expanded;
            return;
        }
        if self.needs_listing(id) {
            self.load(id, bridge);
        }
        expanded.insert(id);
        self.expanded = expanded;
    }

    /// Lists again only the root and the expanded folders reachable through expanded
    /// folders, depth first in tree order, skipping below a refused listing, then prunes
    /// detached metadata (`refresh`).
    pub fn refresh(&mut self, bridge: &mut impl ExplorerBridge) {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return;
        };
        self.error = None;
        self.mutation_notice = None;
        self.disk_version += 1;
        self.visit(root, bridge);
        self.prune();
    }

    fn visit(&mut self, id: NodeId, bridge: &mut impl ExplorerBridge) {
        self.load(id, bridge);
        if self.errors.contains_key(&id) {
            return;
        }
        let listed = self.children.get(&id).cloned().unwrap_or_default();
        for child in listed {
            if child.kind == NodeKind::Directory && self.expanded.contains(&child.id) {
                self.visit(child.id, bridge);
            }
        }
    }

    /// Lists one folder and applies the result (`load`): a refusal is kept for that folder
    /// (its previous listing stays cached); a listing replaces the cache, clears the error
    /// and prunes.
    pub fn load(&mut self, id: NodeId, bridge: &mut impl ExplorerBridge) {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return;
        };
        match bridge.list(root, id) {
            Err(error) => {
                self.errors.insert(id, error);
                self.disk_version += 1;
            }
            Ok(children) => {
                self.errors.remove(&id);
                self.children.insert(id, children);
                self.prune();
            }
        }
    }

    /// Keeps only metadata reachable from the root through cached listings (`prune`).
    pub fn prune(&mut self) {
        let Some(root) = self.root.as_ref().map(|root| root.id) else {
            return;
        };
        let mut reachable = BTreeSet::from([root]);
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            for node in self.children.get(&id).into_iter().flatten() {
                if reachable.insert(node.id) {
                    pending.push(node.id);
                }
            }
        }
        self.children.retain(|id, _| reachable.contains(id));
        self.expanded.retain(|id| reachable.contains(id));
        self.errors.retain(|id, _| reachable.contains(id));
        self.active = self.active.filter(|id| reachable.contains(id));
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
        self.error = None;
        match open(root, id) {
            Ok(()) => self.active = Some(id),
            Err(error) => {
                self.error = error;
                self.disk_version += 1;
            }
        }
    }
}

impl ExplorerSession {
    /// A write requested from the name form (`mutate`), run through `bridge`.
    ///
    /// The node must still be listed where the form found it (the root, or a child of
    /// `parent`) with the operation's kind, the name must be allowed and a rename needs its
    /// parent and a name that differs in more than case; otherwise only the notice
    /// [`write::CHECK_NAME`] is set. The receipt's message becomes the notice. Unless it was
    /// refused, the receiving folder is listed again and expanded (its refusal appends
    /// [`write::TREE_NOT_UPDATED`]). A confirmed folder or rename moves the focus to the new
    /// name (or the folder). A confirmed file takes the focus when the new listing shows the
    /// very node the write registered, else [`write::NOT_OPENED`] is appended. That file is
    /// returned: the host opens it in the editor next ([`Self::open_failed`] when it
    /// cannot).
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
            self.mutation_notice = Some(write::CHECK_NAME.into());
            return None;
        }
        let directory = if rename {
            parent.unwrap_or(root.id)
        } else {
            node
        };
        self.error = None;
        self.mutation_notice = None;
        let receipt = bridge.mutate(operation, root.id, node, name);
        self.mutation_notice = Some(receipt.message.into());
        if receipt.outcome == Outcome::Refused {
            return None;
        }
        self.disk_version += 1;
        self.load(directory, bridge);
        if self.errors.contains_key(&directory) {
            self.notice_append(write::TREE_NOT_UPDATED, None);
            return None;
        }
        self.expanded.insert(directory);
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
        self.mutation_notice = Some(notice);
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
