//! The tree: expandable nodes shown as the rows of a virtual [`crate::list`](mod@crate::list).
//!
//! A host implements [`TreeNodes`] over its own hierarchy ([`TreeHierarchy`]: the children
//! of a node by index), with a name and the content of a range of rows, keeps a
//! [`TreeState`] in its view and draws [`tree`] with both. The tree keeps the visible nodes flattened in order with their
//! depth; unfolding a node inserts only its rows (its children, and the rows of the children
//! that were already unfolded) and folding removes only them, so a tree of a hundred thousand
//! rows asks the host only about the node that changes; finding a node by key and moving the
//! rows after it are done in memory, in proportion to the shown rows. The list's cursor and
//! top row follow their nodes through the change at once.
//!
//! A host that keeps the unfolded nodes in its own state hears every fold and unfold the tree
//! makes ([`Tree::on_toggled`]) and tells the tree of its own by key
//! ([`TreeState::set_expanded`]); a host that lists a node's children only when it is
//! unfolded hands them over once it has them ([`TreeState::replace_children`]), and one
//! child added or taken away is shown asking about that child alone
//! ([`TreeState::insert_child`], [`TreeState::remove_child`]).
//!
//! Keys are the list's ([`crate::list`](mod@crate::list)) plus Right, which unfolds the
//! cursor's node or moves to its first child, and Left, which folds it or moves to its parent
//! ([`crate::keymap::lists::tree`]). Activating a node with children (Enter, a double click,
//! or a single click with [`Tree::activate_on_click`]) folds or unfolds it; activating a leaf
//! calls the host. With [`Tree::activate_on_space`], Space is bound to activate as Enter
//! does, and Ctrl+Space types the space of a name being typed. A click on a row's disclosure
//! triangle, in the column before its content ([`DISCLOSURE_WIDTH`]), folds or unfolds its
//! node and does nothing else. Rows are all one height, or each the height of its content
//! ([`TreeState::measured`]), and each level is indented by [`INDENT`], or by
//! [`Tree::indent`], down to what [`Tree::min_content_width`] leaves in a narrow tree. For assistive technology the tree is a tree and each row a tree item with
//! its level, its folded or unfolded state, its position among its siblings and the
//! description its host gives ([`TreeNodes::description`]). A host may style each row as a
//! whole ([`TreeNodes::wrap_row`]), draw a row across the whole row
//! ([`TreeNodes::full_width`]), and have the cursor pass over rows that only tell something
//! ([`TreeNodes::skips`]). A second tree may draw the same rows with a list of its own
//! ([`TreeState::sharing_rows`]); an inert tree ([`Tree::inert`]) takes no focus, keys or
//! presses but scrolls, a locked one ([`Tree::locked`]) takes no input at all, and both stay
//! readable by assistive technology.
mod state;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_host;
#[cfg(test)]
mod tests_one;
#[cfg(test)]
mod tests_rows;
#[cfg(test)]
mod tests_work;

use std::rc::Rc;

use gpui::{
    AnyElement, App, EntityId, FocusHandle, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, Role, SharedString, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder,
};

pub use state::TreeState;

use crate::keymap::lists::tree as keys;
use crate::list::{
    List, ListRows, RowAccessibility, RowKey, RowState, list, starts_with_ignoring_case,
};
use crate::{icon, metrics};

/// The indentation of one level unless the host sets its own ([`Tree::indent`]), CSS
/// pixels.
pub const INDENT: f32 = 16.0;

/// The width of the column before a row's content that holds its disclosure triangle, CSS
/// pixels.
pub const DISCLOSURE_WIDTH: f32 = 16.0;

/// The size of the disclosure triangle, centred in its column, CSS pixels.
pub const DISCLOSURE_ICON: f32 = 12.0;

/// One shown node, handed to [`TreeNodes::render`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeRow {
    /// The node's key.
    pub node: RowKey,
    /// Its depth: 0 for a top-level node.
    pub depth: usize,
    /// Whether it has children.
    pub has_children: bool,
    /// Whether its children are shown.
    pub expanded: bool,
    /// The row as the list shows it (selected, cursor, focus).
    pub row: RowState,
}

/// A tree's hierarchy, from the host's own: what [`TreeState`] reads to build its rows and to
/// fold, unfold and replace them. `None` stands for the top level.
///
/// The tree calls these with none of its own state borrowed: they may read the
/// [`TreeState`] (and its list), but must not change it.
pub trait TreeHierarchy {
    /// The number of children of `parent`.
    fn children(&self, parent: Option<RowKey>) -> usize;
    /// The key of `parent`'s child `index`; keys are unique in the whole tree.
    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey;
    /// Whether `node` has children (it can be unfolded). A host that lists children only
    /// when a node is unfolded answers for a node it has not listed yet. Asked mostly right
    /// after [`TreeHierarchy::child`] returned `node`, and about a shown node whose children
    /// the host changed ([`TreeState::replace_children`], [`TreeState::insert_child`],
    /// [`TreeState::remove_child`]).
    fn has_children(&self, node: RowKey) -> bool {
        self.children(Some(node)) > 0
    }
}

/// A tree's nodes as they are drawn: their hierarchy, names, descriptions and content.
///
/// The tree calls these with none of its own state borrowed, as [`TreeHierarchy`]'s.
pub trait TreeNodes: TreeHierarchy {
    /// The accessible name of `node`; type-ahead matches its start.
    fn name(&self, node: RowKey) -> SharedString;
    /// The accessible description of `node`, announced after its name (a state its row
    /// shows besides the name); none by default. Read for the rows a frame builds, as their
    /// names are.
    fn description(&self, _node: RowKey) -> Option<SharedString> {
        None
    }
    /// The first shown row from `start` on, wrapping around at the end, whose node's name
    /// starts with `prefix` (lowercase) ignoring case and that the cursor does not skip
    /// ([`TreeNodes::skips`]): type-ahead. `tree` gives the shown rows ([`TreeState::shown`],
    /// [`TreeState::row`], [`TreeState::index_of`]). The default reads names in that order
    /// until one matches, which is one `name` per shown row when none does; a host with an
    /// index of its names answers in fewer steps ([`starts_with_ignoring_case`] compares).
    fn find_prefix(&self, prefix: &str, start: usize, tree: &TreeState) -> Option<usize> {
        let count = tree.shown();
        (0..count)
            .map(|step| (start % count.max(1) + step) % count)
            .find(|i| {
                tree.row(*i).is_some_and(|(node, _)| {
                    !self.skips(node) && starts_with_ignoring_case(&self.name(node), prefix)
                })
            })
    }
    /// The content of a range of shown nodes, after their indentation and disclosure
    /// triangle (or across the whole row, [`TreeNodes::full_width`]), one per entry of
    /// `rows`, in order. Called once per frame, before [`TreeNodes::wrap_row`]: the frame's
    /// own setup belongs here.
    fn render(&self, rows: &[TreeRow], window: &mut Window, cx: &mut App) -> Vec<AnyElement>;
    /// Whether `node`'s row is its content alone, across the whole row, without indentation
    /// or triangle (a message under a node); none by default.
    fn full_width(&self, _node: RowKey) -> bool {
        false
    }
    /// The element of shown row `row` as a whole. `element` is the row as the tree builds
    /// it, filling the row: its indentation, its triangle's column and the content
    /// [`TreeNodes::render`] gave. A host that styles the whole row (a fill for the selected
    /// or open node, a hover fill, an outline, a tooltip, room before the indentation) wraps
    /// it in an element of its own that fills the row. Its element is the row's height: a
    /// row of a fixed height clips what passes it, a measured row
    /// ([`TreeState::measured`]) takes its height. An element returned in place of `element`
    /// drops the triangle and its press with it. By default `element` as it is. The row's
    /// place and what assistive technology reads of it stay the tree's. Called for each row
    /// a frame builds.
    fn wrap_row(
        &self,
        row: &TreeRow,
        element: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let _ = (row, window, cx);
        element
    }
    /// Whether the cursor passes over `node`: a row that only tells something about its
    /// parent (an empty folder, a refusal to list it), which the keys and type-ahead move
    /// past and a press does not select. None by default ([`ListRows::skips`]).
    fn skips(&self, _node: RowKey) -> bool {
        false
    }
}

/// What a tree calls with a leaf: its key and shown row.
pub type NodeHandler = Rc<dyn Fn(RowKey, usize, &mut Window, &mut App)>;

/// What a tree calls after it folded or unfolded a node: its key and whether it is unfolded.
type ToggledHandler = Rc<dyn Fn(RowKey, bool, &mut Window, &mut App)>;

/// What the tree's rows, keys and pointer share: its state, the host's nodes, the view to
/// redraw and the host's handlers.
#[derive(Clone)]
struct Shared {
    tree: TreeState,
    nodes: Rc<dyn TreeNodes>,
    view: Option<EntityId>,
    on_select: Option<NodeHandler>,
    on_toggled: Option<ToggledHandler>,
}

impl Shared {
    fn redraw(&self, window: &mut Window, cx: &mut App) {
        match self.view {
            Some(view) => cx.notify(view),
            None => window.refresh(),
        }
    }

    /// Folds or unfolds shown row `index`; when it changed, see [`Shared::toggled`].
    fn toggle(&self, index: usize, window: &mut Window, cx: &mut App) {
        if self.tree.toggle(index, self.nodes.as_ref()) {
            self.toggled(index, window, cx);
        }
    }

    /// After shown row `index` was folded or unfolded: redraws, then tells the host of the
    /// node's new state and of a cursor that the fold took to the node.
    fn toggled(&self, index: usize, window: &mut Window, cx: &mut App) {
        self.redraw(window, cx);
        if let (Some(toggled), Some((key, _))) = (&self.on_toggled, self.tree.row(index)) {
            toggled(key, self.tree.is_expanded(key), window, cx);
        }
        if let (Some((key, at)), Some(select)) = (self.tree.take_moved(), &self.on_select) {
            select(key, at, window, cx);
        }
    }
}

/// The shown nodes as the list's rows.
struct Rows {
    shared: Shared,
    indent: f32,
    min_content: Option<f32>,
    /// The triangle's colour; the theme's muted text by default.
    disclosure: Option<Hsla>,
    /// A press on a triangle folds or unfolds its node (not in an inert tree).
    presses: bool,
}

impl Rows {
    /// A row's element around the host's content: the indentation, the triangle's column
    /// and the content. Without a minimum for the content the indentation is fixed; with
    /// one, it shrinks first.
    fn row(
        &self,
        row: &TreeRow,
        content: AnyElement,
        m: crate::Metrics,
        t: crate::Theme,
    ) -> AnyElement {
        if self.shared.nodes.full_width(row.node) {
            return div().size_full().child(content).into_any_element();
        }
        let disclosure = row.has_children.then(|| {
            let (shared, key, index) = (self.shared.clone(), row.node, row.row.index);
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .when(self.presses, |el| {
                    el.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        // By key: rows may have moved since the frame that drew this one.
                        if let Some(index) = shared.tree.locate(key, index) {
                            shared.toggle(index, window, cx);
                        }
                    })
                })
                .child(
                    icon("chevron-right", m)
                        .size(DISCLOSURE_ICON)
                        .color(self.disclosure.unwrap_or(t.text_muted))
                        .rotate_half_turns(if row.expanded { 0.5 } else { 0.0 }),
                )
        });
        let indent = m.px(self.indent * row.depth as f32);
        let spacer = match self.min_content {
            Some(_) => div().flex_shrink_1().min_w_0().w(indent),
            None => div().flex_none().w(indent),
        };
        div()
            .size_full()
            .flex()
            .items_center()
            .child(spacer)
            .child(
                div()
                    .flex_none()
                    .w(m.px(DISCLOSURE_WIDTH))
                    .h_full()
                    .children(disclosure),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(m.px(self.min_content.unwrap_or(0.0)))
                    .child(content),
            )
            .into_any_element()
    }
}

impl ListRows for Rows {
    fn count(&self) -> usize {
        self.shared.tree.shown()
    }
    fn key(&self, index: usize) -> RowKey {
        self.shared.tree.entry(index).map_or(0, |e| e.key)
    }
    fn name(&self, index: usize) -> SharedString {
        self.shared.nodes.name(self.key(index))
    }
    fn description(&self, index: usize) -> Option<SharedString> {
        self.shared.nodes.description(self.key(index))
    }
    fn render(&self, rows: &[RowState], window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let m = metrics(window, cx);
        let t = crate::theme(cx);
        let shown = self.shared.tree.tree_rows(rows);
        let contents = self.shared.nodes.render(&shown, window, cx);
        let nodes = &self.shared.nodes;
        shown
            .iter()
            .zip(contents)
            .map(|(row, content)| {
                let element = self.row(row, content, m, t);
                nodes.wrap_row(row, element, window, cx)
            })
            .collect()
    }
    fn revision(&self) -> u64 {
        self.shared.tree.revision()
    }
    fn index_of(&self, key: RowKey, was: usize) -> Option<usize> {
        self.shared.tree.locate(key, was)
    }
    fn accessibility(&self, index: usize) -> RowAccessibility {
        self.shared.tree.accessibility(index)
    }
    fn find_prefix(&self, prefix: &str, start: usize) -> Option<usize> {
        self.shared
            .nodes
            .find_prefix(prefix, start, &self.shared.tree)
    }
    fn skips(&self, index: usize) -> bool {
        self.shared
            .tree
            .entry(index)
            .is_some_and(|e| self.shared.nodes.skips(e.key))
    }
}

/// A tree; build it with [`tree`].
#[derive(IntoElement)]
pub struct Tree {
    id: SharedString,
    state: TreeState,
    nodes: Rc<dyn TreeNodes>,
    name: Option<SharedString>,
    on_activate: Option<NodeHandler>,
    on_select: Option<NodeHandler>,
    on_toggled: Option<ToggledHandler>,
    indent: f32,
    min_content: Option<f32>,
    activate_on_click: bool,
    activate_on_space: bool,
    keep_cursor: bool,
    disclosure: Option<Hsla>,
    inert: bool,
    locked: bool,
    style: StyleRefinement,
}

/// The tree `id` over `nodes`, with its `state`. Size it as a `div`.
pub fn tree(id: impl Into<SharedString>, state: &TreeState, nodes: Rc<dyn TreeNodes>) -> Tree {
    Tree {
        id: id.into(),
        state: state.clone(),
        nodes,
        name: None,
        on_activate: None,
        on_select: None,
        on_toggled: None,
        indent: INDENT,
        min_content: None,
        activate_on_click: false,
        activate_on_space: false,
        keep_cursor: false,
        disclosure: None,
        inert: false,
        locked: false,
        style: StyleRefinement::default(),
    }
}

impl Tree {
    /// The accessible name of the tree.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// Called when a leaf is activated: Enter once per press, a double click, or the single
    /// click and Space that [`Tree::activate_on_click`] and [`Tree::activate_on_space`] add.
    pub fn on_activate(
        mut self,
        handler: impl Fn(RowKey, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_activate = Some(Rc::new(handler));
        self
    }
    /// Called when the cursor moves to a node.
    pub fn on_select(
        mut self,
        handler: impl Fn(RowKey, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
    /// Called after the tree folded or unfolded a node by its keys or the pointer (Right,
    /// Left, an activation, a click on the triangle), with the node's key and whether it is
    /// unfolded now. The tree has already changed: a host that keeps the unfolded nodes in
    /// its own state mirrors it there (and may start listing a node it lists only when
    /// unfolded). [`Tree::on_select`] hears a cursor that the fold moved afterwards. Changes
    /// the host makes itself through [`TreeState`] are not reported.
    pub fn on_toggled(
        mut self,
        handler: impl Fn(RowKey, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggled = Some(Rc::new(handler));
        self
    }
    /// The indentation of each level, in CSS pixels ([`INDENT`] by default); a value that is
    /// not a finite number keeps the default and a negative one counts as none.
    pub fn indent(mut self, px: f32) -> Self {
        self.indent = if px.is_finite() { px.max(0.0) } else { INDENT };
        self
    }
    /// Keeps at least `px` CSS pixels for each row's content in a narrow tree: a deep row's
    /// indentation shrinks, down to none, before its content does, and the triangle's column
    /// keeps its width. Without it a row's indentation never shrinks. A value that is not a
    /// finite number, or not positive, asks for nothing.
    pub fn min_content_width(mut self, px: f32) -> Self {
        self.min_content = (px.is_finite() && px > 0.0).then_some(px);
        self
    }
    /// A single click activates a node: it folds or unfolds a node with children and calls
    /// [`Tree::on_activate`] with a leaf (a double click does by default, never both).
    pub fn activate_on_click(mut self) -> Self {
        self.activate_on_click = true;
        self
    }
    /// Space activates the cursor's node as Enter does, once per press: the tree adds the
    /// key context [`keys::SPACE_ACTIVATES`], where the default keymap binds Space to the
    /// list's Enter, so a host rebinds it like any other key. Ctrl+Space keeps the list's
    /// meaning, so a name with a space is typed (type-ahead) with Ctrl+Space. By default
    /// Space selects the cursor's node or, while a name is being typed, continues it.
    pub fn activate_on_space(mut self) -> Self {
        self.activate_on_space = true;
        self
    }
    /// Keeps the cursor's row in view when the tree gets shorter, as
    /// [`List::keep_cursor_in_view`] does.
    pub fn keep_cursor_in_view(mut self) -> Self {
        self.keep_cursor = true;
        self
    }
    /// The colour of the disclosure triangles (the theme's muted text by default); pass one
    /// of the theme's colours.
    pub fn disclosure_color(mut self, color: Hsla) -> Self {
        self.disclosure = Some(color);
        self
    }
    /// When `inert`, draws the tree as it is and takes no focus, no keys and no press on
    /// its rows or their triangles ([`List::inert`]); the wheel and the scrollbar still
    /// scroll it, the rows' own controls stay the host's, and assistive technology still
    /// reads its rows. For a tree shown inert.
    pub fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }
    /// When `locked`, [`Tree::inert`], and it does not scroll either ([`List::locked`]): a
    /// second copy of a tree drawn beside the live one ([`TreeState::sharing_rows`]).
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }
}

impl Styled for Tree {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Tree {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.state.build(self.nodes.as_ref());
        // A change by the host's own call moved the cursor: the host hears it after this
        // frame. A tree nobody listens to leaves it to the one that does (two trees may
        // share their rows).
        if let Some(select) = self.on_select.clone()
            && let Some((key, at)) = self.state.take_moved()
        {
            window.defer(cx, move |window, cx| select(key, at, window, cx));
        }
        let shared = Shared {
            tree: self.state.clone(),
            nodes: self.nodes.clone(),
            view: Some(window.current_view()),
            on_select: self.on_select.clone(),
            on_toggled: self.on_toggled,
        };
        let rows = Rc::new(Rows {
            shared: shared.clone(),
            indent: self.indent,
            min_content: self.min_content,
            disclosure: self.disclosure,
            presses: !(self.inert || self.locked),
        });
        let (node, leaf) = (shared.clone(), self.on_activate);
        let activate = move |key: RowKey, index: usize, window: &mut Window, cx: &mut App| {
            if node.tree.entry(index).is_some_and(|e| e.has_children) {
                node.toggle(index, window, cx);
            } else if let Some(leaf) = &leaf {
                leaf(key, index, window, cx);
            }
        };
        let step = Step {
            shared,
            focus: crate::focus::handle(&self.id, window, cx),
        };
        let mut context = format!("{} {}", crate::keymap::lists::list::CONTEXT, keys::CONTEXT);
        if self.activate_on_space {
            context.push(' ');
            context.push_str(keys::SPACE_ACTIVATES);
        }
        let mut element = list(self.id, self.state.list(), rows)
            .roles(Role::Tree, Role::TreeItem)
            .on_activate(activate)
            .when(self.activate_on_click, List::activate_on_click)
            .when(self.keep_cursor, List::keep_cursor_in_view)
            .inert(self.inert)
            .locked(self.locked)
            .when_some(self.name, |el, name| el.name(name))
            .when_some(self.on_select, |el, select| {
                el.on_select(move |key, index, window, cx| select(key, index, window, cx))
            })
            .wrap(move |el| {
                el.key_context(context.as_str())
                    .on_action(step.on::<keys::Expand>(Step::expand))
                    .on_action(step.on::<keys::Collapse>(Step::collapse))
            });
        gpui::prelude::Refineable::refine(element.style(), &self.style);
        element
    }
}

/// Left and Right on the tree.
#[derive(Clone)]
struct Step {
    shared: Shared,
    /// The tree's own focused element (its list's).
    focus: FocusHandle,
}

impl Step {
    fn on<A: gpui::Action>(
        &self,
        f: fn(&Step, usize, &mut Window, &mut App),
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        let step = self.clone();
        move |_, window, cx| {
            // With the focus on a control inside, the key goes on.
            if !step.focus.is_focused(window) {
                cx.propagate();
                return;
            }
            // By key: rows may have moved since the frame that stored the cursor's index.
            let tree = &step.shared.tree;
            if let Some((key, was)) = tree.list().cursor()
                && let Some(index) = tree.locate(key, was)
            {
                f(&step, index, window, cx);
            }
        }
    }

    /// Right: unfolds the cursor's node, or moves to its first child once unfolded (the
    /// first the cursor does not skip; none when it skips them all).
    fn expand(&self, index: usize, window: &mut Window, cx: &mut App) {
        let tree = &self.shared.tree;
        let Some((key, depth)) = tree.row(index) else {
            return;
        };
        if tree.is_expanded(key) && tree.row(index + 1).is_some_and(|(_, d)| d > depth) {
            let nodes = self.shared.nodes.as_ref();
            let child = (index + 1..)
                .map_while(|i| tree.row(i).filter(|(_, d)| *d > depth).map(|(k, _)| (i, k)))
                .find(|(_, key)| !nodes.skips(*key));
            if let Some((child, _)) = child {
                self.go(child, window, cx);
            }
        } else if tree.expand(index, self.shared.nodes.as_ref()) {
            self.shared.toggled(index, window, cx);
        }
    }

    /// Left: folds the cursor's node, or moves to its parent when folded or a leaf.
    fn collapse(&self, index: usize, window: &mut Window, cx: &mut App) {
        if self.shared.tree.collapse(index) {
            self.shared.toggled(index, window, cx);
        } else if let Some(parent) = self.shared.tree.parent(index) {
            self.go(parent, window, cx);
        }
    }

    fn go(&self, index: usize, window: &mut Window, cx: &mut App) {
        let Some((key, _)) = self.shared.tree.row(index) else {
            return;
        };
        self.shared.tree.list().select(index, key);
        self.shared.redraw(window, cx);
        if let Some(select) = &self.shared.on_select {
            select(key, index, window, cx);
        }
    }
}
