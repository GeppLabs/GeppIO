//! What the Explorer's tree reads: the session's rows, asked for by index, and each row
//! prepared for a frame. [`super::ExplorerTree`] changes what is here; the component library's
//! tree and each frame read it.
//!
//! - [`Source`] reads a copy of the session by index ([`ExplorerSession::shown_children`] and
//!   the node lookups). A folder's line under it (its refused listing with "Try again", or
//!   "Empty folder") is a row of its own, first under the folder, with a reserved key
//!   ([`INLINE`]), across the row and of its own height ([`geppui::TreeState::measured`]). The
//!   keys pass over the empty folder's line; the refused one takes the cursor, and Enter there
//!   lists again. While a folder lists and reports its progress, its line is the progress row.
//! - Each frame prepares the rows the tree builds once, in the window's language, and draws
//!   them ([`crate::explorer_rows`]); the Git badges come with each Git snapshot, which a
//!   frame tells from the last one by its address.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use geppio_core::explorer::shown::{self, Inline};
use geppio_core::explorer::{ExplorerNode, ExplorerSession, Listed, NodeId, NodeKind};
use geppio_core::git::GitSnapshot;
use geppui::{RowKey, TreeHierarchy, TreeNodes, TreeRow, TreeState, own_order};
use gpui::{AnyElement, App, SharedString, Window};

use crate::explorer_rows::{self, Ink, Look, Prepared};
use crate::explorer_took::Took;
use crate::i18n::{Msg, Text, Tr};

/// The bit of a folder's line: its key is the folder's with this bit set. Node ids are
/// issued in order from 1 and never reach it.
pub(crate) const INLINE: RowKey = 1 << 63;

/// The row of node `id`.
pub(super) fn key(id: NodeId) -> RowKey {
    debug_assert!(id.0 & INLINE == 0, "node ids never reach the line bit");
    id.0
}

/// The node of a row; `None` for a folder's line.
pub(super) fn node_of(key: RowKey) -> Option<NodeId> {
    (key & INLINE == 0).then_some(NodeId(key))
}

/// The node a row stands for: its own, or the folder of a line.
pub(super) fn owner(key: RowKey) -> NodeId {
    NodeId(key & !INLINE)
}

/// What the tree asked of the Explorer, counted in tests.
#[derive(Clone, Copy)]
pub(super) enum What {
    Asked,
    Renders,
    Built,
    Names,
    Described,
    Syncs,
    Decorated,
    Badged,
    Bare,
    Folded,
    Recomputed,
    Relisted,
    Aside,
}

/// A listing whose progress row shows: its operation's ticket, its folder and the entries
/// listed so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub ticket: u64,
    pub folder: NodeId,
    pub count: usize,
}

/// What type-ahead reads at one depth of the shown rows as it walks them: the listing the
/// rows at that depth come from, the index of the next row there, and the node read last at
/// that depth (the folder of the rows one level deeper).
#[derive(Default)]
struct Level {
    listing: Option<Arc<Listed>>,
    next: usize,
    current: Option<NodeId>,
}

/// A folder whose rows the tree asks about: whether a line of its own comes first, and its
/// listing.
type Below = (NodeId, bool, Option<Arc<Listed>>);

/// The session as the tree reads it: a copy taken at the last sync (the listings are shared
/// with the session, so it costs per listed folder), and what the frames prepare from it.
#[derive(Default)]
pub(super) struct Source {
    pub(super) session: RefCell<ExplorerSession>,
    /// The Git snapshot whose badges the rows show, held here alone in the tree.
    git: RefCell<Option<Arc<GitSnapshot>>>,
    /// The rows the last frame built, prepared in its window's language.
    frame: RefCell<HashMap<RowKey, Prepared>>,
    /// The last child [`TreeHierarchy::child`] returned, and whether it is a folder.
    last: Cell<Option<(RowKey, bool)>>,
    /// The listing whose progress shows: its operation's ticket, its folder and the entries
    /// listed so far.
    listing: Cell<Option<Shown>>,
    /// The folder whose rows the tree asked about last, whether a line of its own comes first
    /// and its listing: the tree asks about one folder's children in a row, each a plain index
    /// here. Forgotten whenever the session ([`Self::read`]) or the folder with a progress row
    /// ([`Self::show`]) changes.
    below_last: RefCell<Option<Below>>,
    /// A folder whose progress row went while the tree held it folded and the session open:
    /// the next sync unfolds it.
    pub(super) reopen: Cell<Option<NodeId>>,
    /// How long the Explorer holds the interface's thread, for the timed runs.
    pub(super) took: Took,
    #[cfg(test)]
    pub(super) work: Cell<Work>,
}

impl Source {
    pub(super) fn count(&self, what: What, n: usize) {
        #[cfg(test)]
        {
            let mut w = self.work.get();
            match what {
                What::Asked => w.asked += n,
                What::Renders => w.renders += n,
                What::Built => w.built += n,
                What::Names => w.names += n,
                What::Described => w.described += n,
                What::Syncs => w.syncs += n,
                What::Decorated => w.decorated += n,
                What::Badged => w.badged += n,
                What::Bare => w.bare += n,
                What::Folded => w.folded += n,
                What::Recomputed => w.recomputed += n,
                What::Relisted => w.relisted += n,
                What::Aside => w.aside += n,
            }
            self.work.set(w);
        }
        #[cfg(not(test))]
        let _ = (what, n);
    }

    /// The rows show the badges of `snapshot` from now on. Gives back the one it displaces.
    pub(super) fn mark(&self, snapshot: Option<&Arc<GitSnapshot>>) -> Option<Arc<GitSnapshot>> {
        let mut held = self.git.borrow_mut();
        if held.as_ref().map(Arc::as_ptr) == snapshot.map(Arc::as_ptr) {
            return None;
        }
        self.count(What::Decorated, 1);
        std::mem::replace(&mut *held, snapshot.cloned())
    }

    /// Row `key` prepared for a frame, in the language `tr`.
    fn prepare(&self, s: &ExplorerSession, key: RowKey, tr: Tr) -> Prepared {
        let Some(id) = node_of(key) else {
            let folder = owner(key);
            if let Some(Shown { ticket, count, .. }) = self.listed(folder) {
                let text =
                    Text::count_grouped(count, Msg::ExplorerListingOne, Msg::ExplorerListingOther);
                let stop = tr.t(Msg::ExplorerStop);
                let name = match s.node(folder) {
                    Some(node) => tr.f(Msg::ExplorerStopListing, &[&tr.arg(&node.label())]),
                    None => stop.clone(),
                };
                return Prepared::Progress {
                    ticket,
                    folder,
                    text: tr.text(&text),
                    stop,
                    name,
                };
            }
            let (line, _) = shown::below(s, folder);
            let line = line.unwrap_or(Inline::Empty);
            let text = match line {
                Inline::Empty => tr.t(Msg::ExplorerEmptyFolder),
                Inline::Refused(error) => tr.text(&error.text()),
            };
            return Prepared::Line { folder, line, text };
        };
        let Some(node) = s.node(id) else {
            return Prepared::Line {
                folder: id,
                line: Inline::Empty,
                text: SharedString::default(),
            };
        };
        let git = self.git.borrow();
        let badges = git.as_ref().map(|snapshot| snapshot.badges());
        let map = badges.and_then(|badges| match node.kind {
            NodeKind::Directory => Some(&badges.folders),
            NodeKind::File => Some(&badges.files),
            NodeKind::Blocked | NodeKind::Unavailable => None,
        });
        let decoration = map
            .filter(|map| !map.is_empty())
            .and_then(|map| map.get(&s.path(id)?));
        let badge = decoration.map(|d| (tr.arg(&d.badge), tr.text(&d.description)));
        // The row takes the listing's own text, but for a name that would turn its order; only a
        // volume's root, which has no name, is shown by its label.
        let name = SharedString::from(node.name.shared());
        let label = if name.is_empty() {
            tr.arg(&node.label())
        } else {
            own_order(name.clone())
        };
        let refused = match node.kind {
            NodeKind::Directory | NodeKind::File => None,
            NodeKind::Blocked => Some(Msg::ExplorerRowUnsupported),
            NodeKind::Unavailable => Some(Msg::ExplorerRowUnavailable),
        };
        let said = refused.map(Text::new);
        let said = said.or_else(|| decoration.map(|d| d.description.clone()));
        let title = said.map(|said| explorer_rows::title(tr, node.label(), said));
        Prepared::Node {
            id,
            kind: node.kind,
            name,
            title: title.unwrap_or_else(|| label.clone()),
            label,
            badge,
            refused: refused.map(|reason| tr.t(reason)),
        }
    }

    /// Row `key` as the last frame prepared it, or prepared now in the process's language.
    fn prepared(&self, key: RowKey) -> Prepared {
        if let Some(row) = self.frame.borrow().get(&key) {
            return row.clone();
        }
        self.prepare(&self.session.borrow(), key, crate::i18n::current())
    }

    /// Node `id`, shown at `depth` in the rows type-ahead walks, given to `f`: from the
    /// listing its folder shares, at the index after the node read before it at that depth,
    /// or, when the walk did not come there from its folder (the first row it reads, the
    /// root), from the session, which then gives that depth's listing and place once.
    fn reach<R>(
        &self,
        s: &ExplorerSession,
        levels: &mut Vec<Level>,
        (id, depth): (NodeId, usize),
        f: impl FnOnce(&ExplorerNode) -> R,
    ) -> Option<R> {
        levels.truncate(depth + 1);
        if depth > 0 && levels.len() == depth {
            let folder = levels[depth - 1].current;
            levels.push(Level {
                listing: folder.and_then(|folder| s.listing(folder)),
                ..Level::default()
            });
        }
        if let Some(level) = levels.get_mut(depth) {
            let at = level.next;
            let listed = level.listing.as_deref().and_then(|nodes| nodes.get(at));
            if listed.is_some_and(|node| node.id == id) {
                (level.next, level.current) = (at + 1, Some(id));
                return level
                    .listing
                    .as_deref()
                    .and_then(|nodes| nodes.get(at))
                    .map(f);
            }
        }
        let node = s.node(id)?;
        let listing = s.parent(id).and_then(|folder| s.listing(folder));
        let place = listing.as_deref().and_then(|nodes| nodes.position(id));
        levels.truncate(depth);
        levels.resize_with(depth, Level::default);
        levels.push(Level {
            listing,
            next: place.map_or(0, |at| at + 1),
            current: Some(id),
        });
        Some(f(node))
    }
}

impl Source {
    /// The tree reads `session` from now on. Returns the one it read until now.
    pub(super) fn read(&self, session: ExplorerSession) -> ExplorerSession {
        self.below_last.take();
        self.session.replace(session)
    }

    /// `listing` shows its progress from now on, or none does. Returns the one that did.
    pub(super) fn show(&self, listing: Option<Shown>) -> Option<Shown> {
        let before = self.listing.replace(listing);
        let folder = |shown: Option<Shown>| shown.map(|shown| shown.folder);
        if folder(before) != folder(listing) {
            self.below_last.take();
        }
        before
    }

    /// The listing whose progress shows.
    pub(super) fn listing(&self) -> Option<Shown> {
        self.listing.get()
    }

    /// Whether the cursor passes over line `key`: an empty folder's.
    pub(super) fn skips_line(&self, key: RowKey) -> bool {
        node_of(key).is_none()
            && self.listed(owner(key)).is_none()
            && self.session.borrow().error_of(owner(key)).is_none()
    }

    /// Folder `id`'s listing, when its progress shows.
    pub(super) fn listed(&self, id: NodeId) -> Option<Shown> {
        self.listing.get().filter(|shown| shown.folder == id)
    }

    /// Whether folder `id` shows a line of its own while open: empty, or its refused listing.
    pub(super) fn own_line(&self, id: NodeId) -> bool {
        shown::below(&self.session.borrow(), id).0.is_some()
    }

    /// What shows under unfolded folder `id`: whether a line of its own comes first, then
    /// its listing, given to `f`. While its listing shows its progress, the line is the
    /// progress row, and the listing shows only when the session holds the folder unfolded.
    /// The last folder asked about is kept, so asking about its children one by one costs an
    /// index each.
    fn with_below<R>(
        &self,
        s: &ExplorerSession,
        id: NodeId,
        f: impl FnOnce(bool, &[ExplorerNode]) -> R,
    ) -> R {
        let mut last = self.below_last.borrow_mut();
        if last.as_ref().is_none_or(|(at, _, _)| *at != id) {
            self.count(What::Recomputed, 1);
            let (line, _) = shown::below(s, id);
            *last = Some(match self.listed(id) {
                Some(_) if s.is_expanded(id) => (id, true, s.listing(id)),
                Some(_) => (id, true, None),
                None => (id, line.is_some(), s.listing(id)),
            });
        }
        match last.as_ref() {
            Some((_, line, listed)) => {
                f(*line, listed.as_ref().map_or(&[][..], |nodes| &nodes[..]))
            }
            None => f(false, &[]),
        }
    }
}

/// Whether `node`'s name, lowercased as it is read, starts with `prefix`: nothing is copied,
/// and the reading stops at the first character that differs. A volume root, which has no
/// name, is read by its label.
fn folds_to(node: &ExplorerNode, prefix: &str) -> bool {
    let starts = |name: &str| {
        let mut folded = name.chars().flat_map(char::to_lowercase);
        prefix.chars().all(|c| folded.next() == Some(c))
    };
    if node.name.is_empty() {
        starts(&crate::i18n::current().arg(&node.label()))
    } else {
        starts(&node.name)
    }
}

impl TreeHierarchy for Source {
    fn children(&self, parent: Option<RowKey>) -> usize {
        self.count(What::Asked, 1);
        let s = self.session.borrow();
        match parent.map(node_of) {
            None => s.shown_children(None),
            Some(None) => 0,
            Some(Some(id)) => {
                self.with_below(&s, id, |line, listed| usize::from(line) + listed.len())
            }
        }
    }

    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey {
        self.count(What::Asked, 1);
        let s = self.session.borrow();
        let found = match parent {
            None => s.root().map(|root| (key(root.id), true)),
            Some(parent) => self.with_below(&s, owner(parent), |line, listed| {
                match index.checked_sub(usize::from(line)) {
                    Some(at) => listed
                        .get(at)
                        .map(|node| (key(node.id), node.kind == NodeKind::Directory)),
                    None => Some((parent | INLINE, false)),
                }
            }),
        };
        self.last.set(found);
        found.map_or(INLINE, |(key, _)| key)
    }

    fn has_children(&self, node: RowKey) -> bool {
        self.count(What::Asked, 1);
        // Asked right after `child` returned it: no lookup.
        if let Some((last, folder)) = self.last.get()
            && last == node
        {
            return folder;
        }
        let s = self.session.borrow();
        node_of(node)
            .and_then(|id| s.node(id))
            .is_some_and(|node| node.kind == NodeKind::Directory)
    }

    /// The rows of a folder as they come in its listing, with no lookup for any of them.
    fn each_child(&self, parent: Option<RowKey>, count: usize, take: &mut dyn FnMut(RowKey, bool)) {
        self.count(What::Asked, count);
        let s = self.session.borrow();
        let Some(parent) = parent else {
            let root = s.root().into_iter().take(count);
            return root.for_each(|root| take(key(root.id), true));
        };
        self.with_below(&s, owner(parent), |line, listed| {
            let line = line.then_some((parent | INLINE, false));
            let nodes = listed
                .iter()
                .map(|node| (key(node.id), node.kind == NodeKind::Directory));
            let rows = line.into_iter().chain(nodes).take(count);
            rows.for_each(|(row, folder)| take(row, folder));
        });
    }
}

/// The tree's nodes for one drawn copy: the source and what the copy shows.
pub(super) struct Rows {
    pub(super) source: Rc<Source>,
    pub(super) look: Look,
}

impl TreeHierarchy for Rows {
    fn children(&self, parent: Option<RowKey>) -> usize {
        self.source.children(parent)
    }
    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey {
        self.source.child(parent, index)
    }
    fn has_children(&self, node: RowKey) -> bool {
        self.source.has_children(node)
    }
    fn each_child(&self, parent: Option<RowKey>, count: usize, take: &mut dyn FnMut(RowKey, bool)) {
        self.source.each_child(parent, count, take);
    }
}

impl TreeNodes for Rows {
    fn name(&self, node: RowKey) -> SharedString {
        self.source.count(What::Names, 1);
        self.source.prepared(node).name()
    }

    fn description(&self, node: RowKey) -> Option<SharedString> {
        self.source.count(What::Described, 1);
        self.source.prepared(node).description()
    }

    /// Type-ahead over the shown rows' names, from `start` on and round to it: each row is
    /// reached through its folder's shared listing and its name compared as it is read, with
    /// no copy, until a row matches; lines never match. A match near the cursor reads the rows
    /// it passed; a miss reads every row once.
    fn find_prefix(&self, prefix: &str, start: usize, tree: &TreeState) -> Option<usize> {
        let s = self.source.session.borrow();
        let count = tree.shown();
        let mut levels: Vec<Level> = Vec::new();
        let mut read = 0;
        let found = (0..count)
            .map(|step| (start % count.max(1) + step) % count)
            .find(|row| {
                if *row == 0 {
                    // Round to the top: the walk starts again from the root.
                    levels.clear();
                }
                let Some((id, depth)) = tree
                    .row(*row)
                    .and_then(|(key, depth)| node_of(key).map(|id| (id, depth)))
                else {
                    return false;
                };
                read += 1;
                let reached = self
                    .source
                    .reach(&s, &mut levels, (id, depth), |node| folds_to(node, prefix));
                reached.unwrap_or(false)
            });
        self.source.count(What::Folded, read);
        found
    }

    fn render(&self, rows: &[TreeRow], window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        self.source.count(What::Renders, 1);
        self.source.count(What::Built, rows.len());
        let ink = Ink::of(window, cx);
        let mut frame = self.source.frame.borrow_mut();
        frame.clear();
        let s = self.source.session.borrow();
        let mut badged = 0;
        let built = rows
            .iter()
            .map(|row| {
                let prepared = self.source.prepare(&s, row.node, ink.tr);
                badged += usize::from(matches!(&prepared, Prepared::Node { badge: Some(_), .. }));
                let current = self.look.intents.is_some() && row.row.cursor && row.row.focused;
                let content = self.look.content(&prepared, current, ink);
                frame.insert(row.node, prepared);
                content
            })
            .collect();
        self.source.count(What::Badged, badged);
        self.source.count(What::Bare, usize::from(badged == 0));
        built
    }

    fn full_width(&self, node: RowKey) -> bool {
        node_of(node).is_none()
    }

    fn wrap_row(
        &self,
        row: &TreeRow,
        element: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let frame = self.source.frame.borrow();
        let Some(prepared) = frame.get(&row.node) else {
            return element;
        };
        let current = self.look.intents.is_some() && row.row.cursor && row.row.focused;
        let outline = current && window.last_input_was_keyboard();
        self.look
            .whole(prepared, element, outline, Ink::of(window, cx))
    }

    /// The keys and a press pass over an empty folder's line; a refused listing's line
    /// takes the cursor, so that Enter lists it again.
    fn skips(&self, node: RowKey) -> bool {
        self.source.skips_line(node)
    }
}

/// The work the tree asked of the Explorer since the last reading: questions about the
/// hierarchy (a row given with its siblings counts as one), render calls, rows built, names and
/// descriptions read, syncs, the Git snapshots taken for their badges, the rows built with a
/// badge and the renders that built none.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    pub asked: usize,
    pub renders: usize,
    pub built: usize,
    pub names: usize,
    pub described: usize,
    pub syncs: usize,
    pub decorated: usize,
    pub badged: usize,
    pub bare: usize,
    /// Rows type-ahead read, each once, comparing its name as it read it.
    pub folded: usize,
    /// Folders whose line and listing the tree's questions looked up, not kept from the
    /// question before.
    pub recomputed: usize,
    /// Folders changed one by one after a new listing, each with passes over the tree's rows to
    /// find them.
    pub relisted: usize,
    /// Rows asked whether they stay, to put the cursor on one before its own goes.
    pub aside: usize,
}
