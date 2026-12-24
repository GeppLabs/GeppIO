//! The Explorer's tree: the session's rows drawn by the component library's windowed tree
//! ([`geppui::tree`]), which lays out and builds the rows on screen and a few more, whatever
//! the number of rows.
//!
//! - [`ExplorerTree`] keeps the tree's state and a copy of the session that the tree reads.
//!   The session changes in one place, which hands the result here
//!   ([`ExplorerTree::sync`]): after an operation and after a fold, never per frame. The
//!   session stays the one source of truth for what is unfolded: a fold the tree makes goes
//!   to the session's own operations, then the tree shows what the session holds (a folder
//!   listed in the background unfolds when its listing arrives; a fold refused while the
//!   Explorer is busy is undone at once). The tree's cursor is the Explorer's focus; an
//!   operation that sets the session's focus (a new root, a write) moves it there.
//! - The tree reads the session by index ([`ExplorerSession::shown_children`] and the node
//!   lookups). A folder's line under it (its refused listing with "Try again", or
//!   "Empty folder") is a row of its own, first under the folder, with a reserved key
//!   ([`INLINE`]), across the row and of its own height ([`TreeState::measured`]). The keys
//!   pass over the empty folder's line; the refused one takes the cursor, and Enter there
//!   lists again.
//! - While a folder lists and reports its progress, its line is the progress row ("Listing…
//!   N items" with "Stop", [`ExplorerTree::show_listing`]): the folder shows unfolded with
//!   that line first, and its listing below while the session holds it unfolded. The line
//!   takes the cursor, and Enter there stops the listing. A new count changes the line
//!   alone; when the listing ends the folder shows again as the session holds it
//!   ([`ExplorerTree::end_listing`]).
//! - Each frame prepares the rows the tree builds once, in the window's language, and draws
//!   them ([`crate::explorer_rows`]); the Git badges come with each Git snapshot, which a
//!   frame tells from the last one by its address.
//! - The static copy under the floating Sidebar shares the live tree's rows with a list of
//!   its own and takes no input ([`geppui::Tree::locked`]); while Edit locks the widget the
//!   tree takes only the wheel ([`geppui::Tree::inert`]).
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use geppio_core::explorer::shown::{self, Inline};
use geppio_core::explorer::write::Mutation;
use geppio_core::explorer::{ExplorerNode, ExplorerSession, Listed, NodeId, NodeKind};
use geppio_core::git::GitSnapshot;
use geppui::tree::{DISCLOSURE_ICON, DISCLOSURE_WIDTH};
use geppui::{RowKey, ScrollTo, Tree, TreeHierarchy, TreeNodes, TreeRow, TreeState};
use gpui::{
    AnyElement, App, BackgroundExecutor, Context, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, SharedString, Styled, Window, div, prelude::FluentBuilder,
};

use crate::explorer_rows::{EDGE, Ink, Intent, Intents, Look, PAD_RIGHT, Prepared, ROW};
use crate::explorer_took::{Part, Took};
use crate::i18n::{Msg, Text, Tr};
use crate::workbench::Workbench;

/// The indentation of each level, CSS pixels.
const INDENT: f32 = 12.0;
/// How far from the panel's right edge the triangle may start at most
/// (`max(6, width - 70)`), CSS pixels.
const TRIANGLE_ROOM: f32 = 70.0;
/// The least width a row keeps for its content in a narrow panel, CSS pixels: a deep row's
/// indentation shrinks first, so that the triangle starts at most [`TRIANGLE_ROOM`] before
/// the panel's right edge. The tree's body is the panel less the scroll bar; the row's edge
/// and padding come on the right, and the triangle sits centred in its column.
const MIN_CONTENT: f32 =
    TRIANGLE_ROOM - geppui::scrollbar::CLASSIC_GUTTER - EDGE - PAD_RIGHT - DISCLOSURE_WIDTH
        + (DISCLOSURE_WIDTH - DISCLOSURE_ICON) / 2.0;
/// The live tree's id: its rows are `explorer-tree-row-{key}`.
pub(crate) const ID: &str = "explorer-tree";
/// The id of the static copy drawn under the floating Sidebar.
const COPY_ID: &str = "explorer-tree-copy";
/// The bit of a folder's line: its key is the folder's with this bit set. Node ids are
/// issued in order from 1 and never reach it.
pub(crate) const INLINE: RowKey = 1 << 63;
/// When the rows below what changed would move more often than this ([`shown::Changes::moves`]),
/// the tree reads its rows again whole, which then costs less than changing them folder by
/// folder. In a tree of 300,000 rows, a file renamed in a folder at the top is two moves and
/// takes about 1 ms, and reading all the rows takes about 6 ms (`t-explorer-ceiling`).
const BULK: usize = 10;

/// The row of node `id`.
fn key(id: NodeId) -> RowKey {
    debug_assert!(id.0 & INLINE == 0, "node ids never reach the line bit");
    id.0
}

/// The node of a row; `None` for a folder's line.
fn node_of(key: RowKey) -> Option<NodeId> {
    (key & INLINE == 0).then_some(NodeId(key))
}

/// The node a row stands for: its own, or the folder of a line.
fn owner(key: RowKey) -> NodeId {
    NodeId(key & !INLINE)
}

/// What the tree asked of the Explorer, counted in tests.
#[derive(Clone, Copy)]
enum What {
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
struct Source {
    session: RefCell<ExplorerSession>,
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
    /// here. Cleared whenever the session or a progress row changes.
    below_last: RefCell<Option<Below>>,
    /// A folder whose progress row went while the tree held it folded and the session open:
    /// the next sync unfolds it.
    reopen: Cell<Option<NodeId>>,
    /// The tree's clock, for the timed runs.
    took: Took,
    #[cfg(test)]
    work: Cell<Work>,
}

impl Source {
    fn count(&self, what: What, n: usize) {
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
            }
            self.work.set(w);
        }
        #[cfg(not(test))]
        let _ = (what, n);
    }

    /// The rows show the badges of `snapshot` from now on. Gives back the one it displaces.
    fn mark(&self, snapshot: Option<&Arc<GitSnapshot>>) -> Option<Arc<GitSnapshot>> {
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
        let badge = map
            .filter(|map| !map.is_empty())
            .and_then(|map| map.get(&s.path(id)?))
            .map(|d| (tr.arg(&d.badge), tr.text(&d.description)));
        // The row takes the listing's own text; only a volume's root, which has no name, is
        // shown by its label.
        let name = SharedString::from(node.name.shared());
        let label = if name.is_empty() {
            tr.arg(&node.label())
        } else {
            name.clone()
        };
        let refused = match node.kind {
            NodeKind::Directory | NodeKind::File => None,
            NodeKind::Blocked => Some(Msg::ExplorerRowUnsupported),
            NodeKind::Unavailable => Some(Msg::ExplorerRowUnavailable),
        };
        Prepared::Node {
            id,
            kind: node.kind,
            name,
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
struct Rows {
    source: Rc<Source>,
    look: Look,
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

/// What the live tree tells its host about a node.
type OnNode = Rc<dyn Fn(NodeId, &mut Window, &mut App)>;
/// What the live tree tells its host about a fold: the folder and whether it is unfolded.
type OnFold = Rc<dyn Fn(NodeId, bool, &mut Window, &mut App)>;

/// What the live tree tells its host.
pub(crate) struct Host {
    /// A file activated (a press, Enter or Space): open it.
    pub open: OnNode,
    /// The tree folded or unfolded a folder: the session decides.
    pub toggled: OnFold,
    /// A row's control, or Enter on a refused listing's line.
    pub intents: Intents,
}

/// The Explorer's tree: its state, the static copy's, and the session it reads.
pub(crate) struct ExplorerTree {
    source: Rc<Source>,
    state: TreeState,
    /// The static copy's state: the same rows, a list of its own.
    copy: TreeState,
    /// Where data the Explorer no longer shows is freed, off the interface's thread.
    drops: BackgroundExecutor,
}

impl ExplorerTree {
    pub(crate) fn new(drops: BackgroundExecutor) -> Self {
        let state = TreeState::measured(ROW);
        Self {
            source: Rc::new(Source {
                session: RefCell::new(ExplorerSession::new()),
                git: RefCell::default(),
                frame: RefCell::default(),
                last: Cell::default(),
                listing: Cell::default(),
                below_last: RefCell::default(),
                reopen: Cell::default(),
                took: Took::default(),
                #[cfg(test)]
                work: Cell::default(),
            }),
            copy: state.sharing_rows(),
            state,
            drops,
        }
    }

    /// How long the tree holds the interface's thread to follow the session ([`Self::sync`])
    /// and to show and end a listing's progress row, for the timed runs.
    pub(crate) fn took(&self) -> &Took {
        &self.source.took
    }

    /// Frees `value` off the interface's thread: a session a change displaced (with the
    /// listings and index no one else shares), a revoked grant's nodes.
    pub(crate) fn drop_later<T: Send + 'static>(&self, value: T) {
        self.drops.spawn(async move { drop(value) }).detach();
    }

    /// The rows show the badges of `snapshot`, the open root's, from their next frame on, and the
    /// one it displaces is let go now: a tree that is not drawn keeps no old snapshot.
    pub(crate) fn mark(&self, snapshot: Option<&Arc<GitSnapshot>>) {
        if let Some(gone) = self.source.mark(snapshot) {
            self.drop_later(gone);
        }
    }

    /// The node the cursor is on (a folder's line stands for its folder), else the first
    /// row: the Explorer's focus, which the selected line, the writes and F2 act on.
    pub(crate) fn focused(&self, session: &ExplorerSession) -> Option<NodeId> {
        self.state
            .list()
            .cursor()
            .map(|(key, _)| owner(key))
            .filter(|id| session.node(*id).is_some())
            .or_else(|| session.root().map(|root| root.id))
    }

    /// Puts the cursor on `id` when the tree shows it, and scrolls it into view.
    pub(crate) fn select(&self, id: NodeId) {
        if let Some(index) = self.state.index_of(key(id)) {
            self.state.list().select(index, key(id));
        }
    }

    /// Follows `session` after it changed. A new root starts a new tree, at the top;
    /// otherwise, unless nothing a tree shows changed, the folders the session folded or
    /// unfolded and those whose rows below them changed are read again, one by one or, past
    /// [`BULK`], all at once; a folder where one row alone came, went or moved is asked about
    /// that row ([`Self::relist`]). `touched`, which the tree just folded or unfolded, shows what
    /// the session holds. `focus`, a focus the change set, takes the cursor. The work is per
    /// listed folder, plus what the tree does for the rows that change.
    pub(crate) fn sync(
        &mut self,
        session: &ExplorerSession,
        focus: Option<NodeId>,
        touched: Option<NodeId>,
    ) {
        let source = self.source.clone();
        let follow = || self.follow(session, focus, touched);
        source.took.time(Part::Change, follow);
    }

    fn follow(
        &mut self,
        session: &ExplorerSession,
        focus: Option<NodeId>,
        touched: Option<NodeId>,
    ) {
        let source = self.source.clone();
        source.count(What::Syncs, 1);
        let old = source.session.replace(session.clone());
        source.below_last.replace(None);
        let nodes: &dyn TreeHierarchy = &*source;
        let root = |s: &ExplorerSession| s.root().map(|root| root.id);
        if root(&old) != root(session) {
            self.state = TreeState::measured(ROW);
            self.copy = self.state.sharing_rows();
            self.state.mark_expanded(session.expanded().map(key));
            self.state.replace_children(None, nodes);
        } else if !shown::same_view(&old, session) {
            let changes = shown::changes(&old, session);
            if changes.moves() > BULK {
                let open = |(id, open): &(NodeId, bool)| open.then_some(key(*id));
                let shut = |(id, open): &(NodeId, bool)| (!open).then_some(key(*id));
                self.state
                    .mark_folded(changes.folds.iter().filter_map(shut));
                self.state
                    .mark_expanded(changes.folds.iter().filter_map(open));
                self.state.replace_children(None, nodes);
            } else {
                for (id, open) in changes.folds {
                    self.state.set_expanded(key(id), open, nodes);
                }
                for (id, rows) in changes.relisted {
                    self.relist(id, rows, nodes);
                }
            }
        }
        // A listing folder's progress row decides whether the tree shows it unfolded; a
        // folder whose row went while the tree held it folded unfolds now, reading its rows
        // once with whatever this sync brought.
        for id in touched.into_iter().chain(source.reopen.take()) {
            if source.listed(id).is_none()
                && self.state.is_expanded(key(id)) != session.is_expanded(id)
            {
                self.state
                    .set_expanded(key(id), session.is_expanded(id), nodes);
            }
        }
        let cursor = self.state.list().cursor().map(|(key, _)| owner(key));
        if let Some(focus) = focus
            && cursor != Some(focus)
        {
            self.select(focus);
        }
        // The copy the tree read until now holds the last references to what the change
        // replaced (a listing read again, the index): they are freed off this thread.
        self.drop_later(old);
    }

    /// Shows folder `id`'s rows as the session now lists them: one row that came, went or moved
    /// changes alone. Any other change has the folder's rows read again, and so does any change
    /// while the folder's progress row shows, since its rows are then not the listing's alone. A
    /// folder under a folded one has no row to change, which is known without a pass over the rows.
    fn relist(&self, id: NodeId, rows: shown::Rows, nodes: &dyn TreeHierarchy) {
        if !self.unfolded_to(id) {
            return;
        }
        self.source.count(What::Relisted, 1);
        let folder = Some(key(id));
        match rows {
            shown::Rows::One { gone, come } if self.source.listed(id).is_none() => {
                if let Some(gone) = gone {
                    self.state.remove_child(folder, key(gone), nodes);
                }
                if let Some(come) = come {
                    self.state.insert_child(folder, come, nodes);
                }
            }
            _ => {
                self.state.replace_children(folder, nodes);
            }
        }
    }

    /// Shows `listing`'s progress as its folder's line, first under the folder. A new count
    /// of the row that shows changes its content alone, asking nothing, and needs a frame
    /// only while the row is among those the last frame built. A new row asks about that row
    /// alone: a folded folder unfolds to show it (the session holds it folded while it lists
    /// for the first time), an open one gets it as its first child, and a folder whose own
    /// line (empty, or its refused listing) shows has it in that line's place. Another
    /// folder's progress row goes first. A folder that is not a row shows nothing. Whether
    /// the window needs a frame.
    pub(crate) fn show_listing(&mut self, listing: Shown) -> bool {
        let source = self.source.clone();
        (source.took).time(Part::Progress, || self.show_progress(listing))
    }

    fn show_progress(&mut self, listing: Shown) -> bool {
        let source = self.source.clone();
        let id = listing.folder;
        if let Some(shown) = source.listed(id) {
            source.listing.set(Some(listing));
            let line = key(id) | INLINE;
            let built = self.state.list().rendered_range();
            let drawn = built
                .into_iter()
                .any(|row| self.state.row(row).is_some_and(|(at, _)| at == line));
            return shown != listing && drawn;
        }
        let ended = self.end_progress();
        // Whether the folder is a row: its folders up to the root unfold, read in memory, then
        // its place, so a folder the tree does not show costs no pass over the rows.
        if !self.unfolded_to(id) || self.state.index_of(key(id)).is_none() {
            return ended;
        }
        let lined = source.own_line(id);
        source.listing.set(Some(listing));
        source.below_last.replace(None);
        let nodes: &dyn TreeHierarchy = &*source;
        if !self.state.is_expanded(key(id)) {
            self.state.set_expanded(key(id), true, nodes);
        } else if !lined {
            self.state.insert_child(Some(key(id)), 0, nodes);
        }
        true
    }

    /// The listing whose progress row shows.
    pub(crate) fn listing(&self) -> Option<Shown> {
        self.source.listing.get()
    }

    /// The progress row goes, asking nothing: its folder shows again as the session holds
    /// it, folded, or open with its own line (empty, or its refused listing) in the row's
    /// place or without the row. A listing the folder got meanwhile shows with the next sync,
    /// which also unfolds a folder the session holds open and the tree folded meanwhile (one
    /// read of its rows for both). Whether a row went.
    pub(crate) fn end_listing(&mut self) -> bool {
        let source = self.source.clone();
        (source.took).time(Part::Progress, || self.end_progress())
    }

    fn end_progress(&mut self) -> bool {
        let Some(Shown { folder: id, .. }) = self.source.listing.take() else {
            return false;
        };
        let source = self.source.clone();
        source.below_last.replace(None);
        let nodes: &dyn TreeHierarchy = &*source;
        let open = source.session.borrow().is_expanded(id);
        match (self.state.is_expanded(key(id)), open) {
            (true, false) => {
                self.state.set_expanded(key(id), false, nodes);
            }
            (false, true) => source.reopen.set(Some(id)),
            (true, true) if !source.own_line(id) => {
                self.state
                    .remove_child(Some(key(id)), key(id) | INLINE, nodes);
            }
            _ => {}
        }
        true
    }

    /// Whether the tree shows every folder above `id` unfolded, up to the root, as the
    /// session places it: read in memory, in proportion to its depth.
    fn unfolded_to(&self, id: NodeId) -> bool {
        let s = self.source.session.borrow();
        if s.root().is_some_and(|root| root.id == id) {
            return true;
        }
        if s.node(id).is_none() {
            return false;
        }
        let mut current = id;
        while let Some(parent) = s.parent(current) {
            if !self.state.is_expanded(key(parent)) {
                return false;
            }
            current = parent;
        }
        s.root().is_some_and(|root| root.id == current)
    }

    /// The tree for one drawn copy: the live one with `host`, else the static copy (which
    /// takes no input) or, while `inert`, the live one taking only the wheel. `git` is the
    /// open root's Git snapshot.
    pub(crate) fn element(
        &self,
        look: Look,
        host: Option<Host>,
        inert: bool,
        git: Option<&Arc<GitSnapshot>>,
        name: SharedString,
        color: gpui::Hsla,
    ) -> Tree {
        let copy = !inert && host.is_none();
        let (id, state) = if copy {
            // It shows what the live tree shows, from the same top row.
            let top = self.state.list().visible_range().start;
            self.copy.list().scroll_to(top, ScrollTo::Top);
            (COPY_ID, &self.copy)
        } else {
            self.source.took.drawn();
            (ID, &self.state)
        };
        self.mark(git);
        let nodes = Rc::new(Rows {
            source: self.source.clone(),
            look,
        });
        let tree = geppui::tree(id, state, nodes)
            .name(name)
            .disclosure_color(color)
            .indent(INDENT)
            .min_content_width(MIN_CONTENT)
            .activate_on_click()
            .activate_on_space()
            // The cursor's row stays in view when the tree gets shorter: a created or renamed
            // item scrolled into view stays there when the Git line above grows a frame later.
            .keep_cursor_in_view()
            .inert(inert)
            .locked(copy)
            .size_full();
        let Some(host) = host else {
            return tree;
        };
        let source = self.source.clone();
        let Host {
            open,
            toggled,
            intents,
        } = host;
        tree.on_activate(move |key, _, window, cx| match node_of(key) {
            Some(id) => open(id, window, cx),
            // A refused listing's line: Enter lists again; a progress row's: Enter stops the
            // listing. A press only selects either, as their buttons act.
            None if window.last_input_was_keyboard() && !source.skips_line(key) => {
                let intent = match source.listed(owner(key)) {
                    Some(shown) => Intent::Stop(shown.ticket),
                    None => Intent::Retry,
                };
                intents(intent, window, cx)
            }
            None => {}
        })
        .on_toggled(move |key, open, window, cx| {
            if let Some(id) = node_of(key) {
                toggled(id, open, window, cx);
            }
        })
    }
}

impl Source {
    /// Whether the cursor passes over line `key`: an empty folder's.
    fn skips_line(&self, key: RowKey) -> bool {
        node_of(key).is_none()
            && self.listed(owner(key)).is_none()
            && self.session.borrow().error_of(owner(key)).is_none()
    }

    /// Folder `id`'s listing, when its progress shows.
    fn listed(&self, id: NodeId) -> Option<Shown> {
        self.listing.get().filter(|shown| shown.folder == id)
    }

    /// Whether folder `id` shows a line of its own while open: empty, or its refused listing.
    fn own_line(&self, id: NodeId) -> bool {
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

/// The Workbench as the tree's host: what the tree, its keys and its rows' controls ask.
impl Workbench {
    /// The Explorer's tree in a panel. `interactive` is false for the static copy painted
    /// under the floating Sidebar; `live` is false for that copy and while Edit locks the
    /// widget, when the tree takes only the wheel.
    pub(crate) fn explorer_tree(
        &self,
        interactive: bool,
        live: bool,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let session = self.explorer.session();
        let view = cx.weak_entity();
        let host = live.then(|| {
            let (open, toggled, ask) = (view.clone(), view.clone(), view);
            Host {
                open: Rc::new(move |id, _, cx| {
                    let _ = open.update(cx, |this, cx| this.document_open_node(id, cx));
                }),
                toggled: Rc::new(move |id, open, _, cx| {
                    let _ = toggled.update(cx, |this, cx| this.explorer_tree_toggled(id, open, cx));
                }),
                intents: Rc::new(move |intent, window, cx| {
                    let _ =
                        ask.update(cx, |this, cx| this.explorer_tree_intent(intent, window, cx));
                }),
            }
        });
        let look = Look {
            disabled,
            active: session.active(),
            intents: host.as_ref().map(|host| host.intents.clone()),
            ids: interactive,
        };
        let git = self.git.snapshot_of(session.root().map(|root| root.id));
        let name = crate::i18n::tr(cx).t(Msg::ExplorerTree);
        let tree = self.explorer.tree.element(
            look,
            host,
            interactive && !live,
            git,
            name,
            geppui::theme(cx).text,
        );
        div()
            .size_full()
            .when(live, |el| {
                el.on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    this.explorer_tree_key(e, window, cx)
                }))
            })
            .child(tree)
            .into_any_element()
    }

    /// The tree folded or unfolded folder `id`: the session's own operation decides (at once
    /// for a listed folder, a listing in the background otherwise, nothing while the
    /// Explorer is busy), and the tree shows what the session then holds.
    fn explorer_tree_toggled(&mut self, id: NodeId, open: bool, cx: &mut Context<Self>) {
        if self.explorer.session().is_expanded(id) == open {
            self.explorer.update(Some(id), |_| ());
        } else {
            self.explorer_toggle(id, NodeKind::Directory, cx);
        }
        cx.notify();
    }

    /// F2 while the tree holds the focus asks to rename the focused row.
    fn explorer_tree_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.key != "f2" || !geppui::focus::handle(ID, window, cx).is_focused(window) {
            return;
        }
        cx.stop_propagation();
        let focused = self.explorer.tree.focused(self.explorer.session());
        if let Some(id) = focused {
            self.explorer_prompt(Mutation::RenameFile, Some(id), window, cx);
        }
    }

    /// A row's control: the pencil puts the cursor on its row, gives the tree the focus and
    /// opens the rename form; "Try again" lists the open folders again.
    fn explorer_tree_intent(
        &mut self,
        intent: Intent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match intent {
            Intent::Rename(id) => {
                self.explorer.tree.select(id);
                window.focus(&geppui::focus::handle(ID, window, cx), cx);
                self.explorer_prompt(Mutation::RenameFile, Some(id), window, cx);
            }
            Intent::Retry => self.explorer_refresh(cx),
            Intent::Stop(ticket) => self.explorer_stop_listing(ticket, cx),
        }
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
}

#[cfg(test)]
impl ExplorerTree {
    /// The work the tree asked of the Explorer since the last call.
    pub(crate) fn take_work(&self) -> Work {
        self.source.work.take()
    }
}

#[cfg(any(test, feature = "automation"))]
impl ExplorerTree {
    /// The live tree's state.
    pub(crate) fn state(&self) -> &TreeState {
        &self.state
    }
}
