//! The Explorer's tree: the session's rows drawn by the component library's windowed tree
//! ([`geppui::tree`]), which lays out and builds the rows on screen and a few more, whatever
//! the number of rows.
//!
//! - [`ExplorerTree`] keeps the tree's state and a copy of the session that the tree reads.
//!   The session changes in two ways, each handed here, never per frame: an operation or a
//!   fold ([`ExplorerTree::sync`]) and what was found on the disk ([`disk`]). The
//!   session stays the one source of truth for what is unfolded: a fold the tree makes goes
//!   to the session's own operations, then the tree shows what the session holds (a folder
//!   listed in the background unfolds when its listing arrives; a fold refused while the
//!   Explorer is busy is undone at once). The tree's cursor is the Explorer's focus; an
//!   operation that sets the session's focus (a new root, a write) moves it there.
//! - What the tree reads of that copy, and how each frame prepares its rows, is
//!   [`source`]'s.
//! - While a folder lists and reports its progress, its line is the progress row ("Listing…
//!   N items" with "Stop", [`ExplorerTree::show_listing`]): the folder shows unfolded with
//!   that line first, and its listing below while the session holds it unfolded. The line
//!   takes the cursor, and Enter there stops the listing. A new count changes the line
//!   alone; when the listing ends the folder shows again as the session holds it
//!   ([`ExplorerTree::end_listing`]).
//! - The static copy under the floating Sidebar shares the live tree's rows with a list of
//!   its own and takes no input ([`geppui::Tree::locked`]); while Edit locks the widget the
//!   tree takes only the wheel ([`geppui::Tree::inert`]).
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use geppio_core::explorer::shown;
use geppio_core::explorer::write::Mutation;
use geppio_core::explorer::{ExplorerSession, NodeId, NodeKind};
use geppio_core::git::GitSnapshot;
use geppui::tree::{DISCLOSURE_ICON, DISCLOSURE_WIDTH};
use geppui::{ScrollTo, Tree, TreeHierarchy, TreeState};
use gpui::{
    AnyElement, App, BackgroundExecutor, Context, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, SharedString, Styled, Window, div, prelude::FluentBuilder,
};

use crate::explorer_rows::{EDGE, Intent, Intents, Look, PAD_RIGHT, ROW};
use crate::explorer_took::{Part, Took};
use crate::i18n::{Msg, Tr};
use crate::workbench::Workbench;

mod disk;
mod source;

pub(crate) use source::{INLINE, Shown};
use source::{Rows, Source, What, key, node_of, owner};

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
/// When the rows below what changed would move more often than this ([`shown::Changes::moves`]),
/// the tree reads its rows again whole, which then costs less than changing them folder by
/// folder. In a tree of 300,000 rows, a file renamed in a folder at the top is two moves and
/// takes about 1 ms, and reading all the rows takes about 6 ms (`t-explorer-ceiling`).
const BULK: usize = 10;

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
    /// How often the tree followed the session.
    changes: u64,
    /// Whether the last frame has the tree.
    pub(crate) on_screen: std::cell::Cell<bool>,
    /// What was given to be freed off the interface's thread, by its type.
    #[cfg(test)]
    freed: std::cell::RefCell<Vec<&'static str>>,
}

impl ExplorerTree {
    pub(crate) fn new(drops: BackgroundExecutor) -> Self {
        let state = TreeState::measured(ROW);
        Self {
            source: Rc::default(),
            copy: state.sharing_rows(),
            state,
            drops,
            changes: 0,
            on_screen: Default::default(),
            #[cfg(test)]
            freed: Default::default(),
        }
    }

    /// How often the tree followed the session: what the session unfolds and lists is the same
    /// while this is.
    pub(crate) fn changes(&self) -> u64 {
        self.changes
    }

    /// How long the interface's thread is held to follow the session ([`Self::sync`]) and the disk
    /// ([`disk`]), and to show and end a listing's progress row, for the timed runs.
    pub(crate) fn took(&self) -> &Took {
        &self.source.took
    }

    /// Frees `value` off the interface's thread: a session a change displaced (with the
    /// listings and index no one else shares), a revoked grant's nodes.
    pub(crate) fn drop_later<T: Send + 'static>(&self, value: T) {
        #[cfg(test)]
        self.freed.borrow_mut().push(std::any::type_name::<T>());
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

    /// Where the item with the cursor is in the project, as a person reads it: its path from the
    /// project's folder, and for that folder its name.
    pub(crate) fn place(&self, session: &ExplorerSession, tr: Tr) -> Option<SharedString> {
        let path = session.path(self.focused(session)?);
        let path = path.filter(|path| !path.is_empty());
        let path = path.map(|path| crate::i18n::own_path(&path));
        path.or_else(|| session.root().map(|root| tr.arg(&root.label())))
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
        let follow = || self.follow(session, focus, touched, &HashMap::new());
        source.took.time(Part::Change, follow);
    }

    /// [`Self::sync`], when how the rows of some folders changed is `known` already.
    fn follow(
        &mut self,
        session: &ExplorerSession,
        focus: Option<NodeId>,
        touched: Option<NodeId>,
        known: &HashMap<NodeId, shown::Rows>,
    ) {
        self.changes += 1;
        let source = self.source.clone();
        source.count(What::Syncs, 1);
        let old = source.read(session.clone());
        let nodes: &dyn TreeHierarchy = &*source;
        let root = |s: &ExplorerSession| s.root().map(|root| root.id);
        if root(&old) != root(session) {
            self.state = TreeState::measured(ROW);
            self.copy = self.state.sharing_rows();
            self.state.mark_expanded(session.expanded().map(key));
            self.state.replace_children(None, nodes);
        } else if !shown::same_view(&old, session) {
            let changes = shown::changes(&old, session, known);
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
            source.show(Some(listing));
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
        source.show(Some(listing));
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
        self.source.listing()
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
        let Some(Shown { folder: id, .. }) = self.source.show(None) else {
            return false;
        };
        let source = self.source.clone();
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
            self.on_screen.set(true);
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

#[cfg(test)]
pub(crate) use source::Work;

#[cfg(test)]
impl ExplorerTree {
    /// The work the tree asked of the Explorer since the last call.
    pub(crate) fn take_work(&self) -> Work {
        self.source.work.take()
    }

    /// The types of what was given to be freed off the interface's thread since the last call.
    pub(crate) fn take_freed(&self) -> Vec<&'static str> {
        self.freed.take()
    }
}

#[cfg(any(test, feature = "automation"))]
impl ExplorerTree {
    /// The live tree's state.
    pub(crate) fn state(&self) -> &TreeState {
        &self.state
    }
}
