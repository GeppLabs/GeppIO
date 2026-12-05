//! The tree: expandable nodes shown as the rows of a virtual [`crate::list`](mod@crate::list).
//!
//! A host implements [`TreeNodes`] over its own hierarchy (the children of a node by
//! index, a name and the content of a range of rows), keeps a [`TreeState`] in its view and
//! draws [`tree`] with both. The tree keeps the visible nodes flattened in order with their
//! depth; unfolding a node inserts only its rows (its children, and the rows of the children
//! that were already unfolded) and folding removes only them, asking the host for nothing
//! else, so a tree of a hundred thousand rows unfolds one node at the cost of that node. The
//! list's cursor and top row follow their nodes through the change at once.
//!
//! Keys are the list's ([`crate::list`](mod@crate::list)) plus Right, which unfolds the cursor's node or moves
//! to its first child, and Left, which folds it or moves to its parent
//! ([`crate::keymap::lists::tree`]). Activating a node with children (Enter, a double click)
//! folds or unfolds it; activating a leaf calls the host. A click on a row's disclosure
//! triangle folds or unfolds its node. Rows are all one height. For assistive technology the
//! tree is a tree and each row a tree item with its level, its folded or unfolded state and
//! its position among its siblings.
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce, Role,
    SharedString, StyleRefinement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::keymap::lists::tree as keys;
use crate::list::{
    ListRows, ListState, RowAccessibility, RowHeights, RowKey, RowState, SelectionMode, list,
};
use crate::{icon, metrics};

/// The indentation of one level, CSS pixels.
pub const INDENT: f32 = 16.0;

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

/// A tree's nodes, from the host's own hierarchy. `None` stands for the top level.
pub trait TreeNodes {
    /// The number of children of `parent`.
    fn children(&self, parent: Option<RowKey>) -> usize;
    /// The key of `parent`'s child `index`; keys are unique in the whole tree.
    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey;
    /// Whether `node` has children (it can be unfolded).
    fn has_children(&self, node: RowKey) -> bool {
        self.children(Some(node)) > 0
    }
    /// The accessible name of `node`; type-ahead matches its start.
    fn name(&self, node: RowKey) -> SharedString;
    /// The content of a range of shown nodes, after their indentation and disclosure
    /// triangle, one per entry of `rows`, in order. Called once per frame.
    fn render(&self, rows: &[TreeRow], window: &mut Window, cx: &mut App) -> Vec<AnyElement>;
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    key: RowKey,
    depth: usize,
    /// The position among its siblings and their number.
    sibling: (usize, usize),
    has_children: bool,
}

/// A tree's state: the shown nodes, the unfolded ones and the list's state. Keep one per
/// tree in the owning view (clones share it).
#[derive(Clone)]
pub struct TreeState {
    inner: Rc<RefCell<Inner>>,
    list: ListState,
}

struct Inner {
    shown: Vec<Entry>,
    expanded: HashSet<RowKey>,
    built: bool,
    revision: u64,
    /// The last change of the shown rows: where, how many went and how many came.
    change: Option<(usize, usize, usize)>,
    /// A fold that took the cursor to its node, not told to the host yet.
    moved: Option<(RowKey, usize)>,
}

impl TreeState {
    /// A tree with rows `row_height` CSS pixels tall and nothing unfolded.
    pub fn new(row_height: f32) -> Self {
        Self {
            inner: Rc::new(RefCell::new(Inner {
                shown: Vec::new(),
                expanded: HashSet::new(),
                built: false,
                revision: 0,
                change: None,
                moved: None,
            })),
            list: ListState::new(RowHeights::Uniform(row_height), SelectionMode::Single),
        }
    }

    /// The list under the tree: its cursor, selection and shown rows.
    pub fn list(&self) -> &ListState {
        &self.list
    }

    /// The number of shown nodes.
    pub fn shown(&self) -> usize {
        self.inner.borrow().shown.len()
    }

    /// The key and depth of shown row `index`.
    pub fn row(&self, index: usize) -> Option<(RowKey, usize)> {
        self.inner
            .borrow()
            .shown
            .get(index)
            .map(|e| (e.key, e.depth))
    }

    /// Whether `node` is unfolded.
    pub fn is_expanded(&self, node: RowKey) -> bool {
        self.inner.borrow().expanded.contains(&node)
    }

    /// Rebuilds the shown nodes from the host's hierarchy at the next frame (after the
    /// hierarchy changed); the unfolded nodes stay unfolded.
    pub fn reload(&self) {
        self.inner.borrow_mut().built = false;
    }

    /// Marks `nodes` unfolded without inserting their rows: they show from the next build
    /// (the first frame, or after [`TreeState::reload`]), in one pass.
    pub fn mark_expanded(&self, nodes: impl IntoIterator<Item = RowKey>) {
        self.inner.borrow_mut().expanded.extend(nodes);
    }

    /// Unfolds or folds shown row `index`; returns whether it changed.
    pub fn toggle(&self, index: usize, nodes: &dyn TreeNodes) -> bool {
        let expanded = self
            .row(index)
            .is_some_and(|(key, _)| self.is_expanded(key));
        if expanded {
            self.collapse(index)
        } else {
            self.expand(index, nodes)
        }
    }

    /// Unfolds shown row `index`: inserts its children, and those of its unfolded
    /// descendants, after it. Asks `nodes` only about them.
    pub fn expand(&self, index: usize, nodes: &dyn TreeNodes) -> bool {
        let mut s = self.inner.borrow_mut();
        let Some(entry) = s.shown.get(index).copied() else {
            return false;
        };
        if !entry.has_children || !s.expanded.insert(entry.key) {
            return false;
        }
        let rows = s.descendants(nodes, entry.key, entry.depth + 1);
        let count = rows.len();
        s.shown.splice(index + 1..index + 1, rows);
        s.changed(index + 1, 0, count);
        true
    }

    /// Folds shown row `index`: removes the rows below it that are deeper. A cursor among
    /// them moves to the folded node, which becomes the selected row; the tree's
    /// [`Tree::on_select`] hears about it (from a click on the triangle at once, otherwise
    /// when the tree is next drawn).
    pub fn collapse(&self, index: usize) -> bool {
        let mut s = self.inner.borrow_mut();
        let Some(entry) = s.shown.get(index).copied() else {
            return false;
        };
        if !s.expanded.remove(&entry.key) {
            return false;
        }
        let end = s.shown[index + 1..]
            .iter()
            .position(|e| e.depth <= entry.depth)
            .map_or(s.shown.len(), |at| index + 1 + at);
        // By key: the cursor's index may predate an earlier change in this frame.
        let cursor = self.list.cursor().map(|(key, _)| key);
        let held = s.shown[index + 1..end]
            .iter()
            .any(|e| Some(e.key) == cursor);
        s.shown.drain(index + 1..end);
        s.changed(index + 1, end - index - 1, 0);
        if held {
            self.list.select(index, entry.key);
            s.moved = Some((entry.key, index));
        }
        true
    }

    /// A move of the cursor by a fold that the host has not heard about yet.
    fn take_moved(&self) -> Option<(RowKey, usize)> {
        self.inner.borrow_mut().moved.take()
    }

    /// The shown row of `index`'s parent: the nearest row above it one level up.
    fn parent(&self, index: usize) -> Option<usize> {
        let s = self.inner.borrow();
        let depth = s.shown.get(index)?.depth.checked_sub(1)?;
        s.shown[..index].iter().rposition(|e| e.depth == depth)
    }

    fn build(&self, nodes: &dyn TreeNodes) {
        let mut s = self.inner.borrow_mut();
        if s.built {
            return;
        }
        let total = s.shown.len();
        let rows = s.descendants_of(nodes, None, 0);
        let count = rows.len();
        s.shown = rows;
        s.built = true;
        s.changed(0, total, count);
    }
}

impl Inner {
    fn changed(&mut self, at: usize, removed: usize, inserted: usize) {
        self.revision += 1;
        self.change = Some((at, removed, inserted));
    }

    /// The rows under `node` (at `depth`), with the rows of its unfolded descendants.
    fn descendants(&self, nodes: &dyn TreeNodes, node: RowKey, depth: usize) -> Vec<Entry> {
        self.descendants_of(nodes, Some(node), depth)
    }

    /// The rows under `parent` in order, depth first, without recursion.
    fn descendants_of(
        &self,
        nodes: &dyn TreeNodes,
        parent: Option<RowKey>,
        depth: usize,
    ) -> Vec<Entry> {
        let mut out = Vec::new();
        // Each level: its parent, its depth, the next child and the number of children.
        let mut stack = vec![(parent, depth, 0, nodes.children(parent))];
        while let Some(top) = stack.last_mut() {
            let (parent, depth, next, count) = *top;
            if next == count {
                stack.pop();
                continue;
            }
            top.2 += 1;
            let key = nodes.child(parent, next);
            let has_children = nodes.has_children(key);
            out.push(Entry {
                key,
                depth,
                sibling: (next, count),
                has_children,
            });
            if has_children && self.expanded.contains(&key) {
                stack.push((Some(key), depth + 1, 0, nodes.children(Some(key))));
            }
        }
        out
    }
}

/// The shown nodes as the list's rows.
struct Rows {
    tree: TreeState,
    nodes: Rc<dyn TreeNodes>,
    indent: f32,
    view: Option<gpui::EntityId>,
    on_select: Option<NodeHandler>,
}

impl ListRows for Rows {
    fn count(&self) -> usize {
        self.tree.shown()
    }
    fn key(&self, index: usize) -> RowKey {
        self.tree
            .inner
            .borrow()
            .shown
            .get(index)
            .map_or(0, |e| e.key)
    }
    fn name(&self, index: usize) -> SharedString {
        self.nodes.name(self.key(index))
    }
    fn render(&self, rows: &[RowState], window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let m = metrics(window, cx);
        let t = crate::theme(cx);
        let shown: Vec<TreeRow> = {
            let s = self.tree.inner.borrow();
            rows.iter()
                .map(|row| {
                    let e = s.shown[row.index];
                    TreeRow {
                        node: e.key,
                        depth: e.depth,
                        has_children: e.has_children,
                        expanded: s.expanded.contains(&e.key),
                        row: *row,
                    }
                })
                .collect()
        };
        let contents = self.nodes.render(&shown, window, cx);
        shown
            .iter()
            .zip(contents)
            .map(|(row, content)| {
                let disclosure = row.has_children.then(|| {
                    let (tree, nodes, view) = (self.tree.clone(), self.nodes.clone(), self.view);
                    let select = self.on_select.clone();
                    let index = row.row.index;
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            tree.toggle(index, nodes.as_ref());
                            redraw(view, window, cx);
                            if let (Some((key, at)), Some(select)) = (tree.take_moved(), &select) {
                                select(key, at, window, cx);
                            }
                        })
                        .child(
                            icon("chevron-right", m)
                                .size(12.0)
                                .color(t.text_muted)
                                .rotate_half_turns(if row.expanded { 0.5 } else { 0.0 }),
                        )
                });
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .pl(m.px(self.indent * row.depth as f32))
                    .child(
                        div()
                            .flex_none()
                            .w(m.px(INDENT))
                            .h_full()
                            .children(disclosure),
                    )
                    .child(div().flex_1().min_w_0().child(content))
                    .into_any_element()
            })
            .collect()
    }
    fn revision(&self) -> u64 {
        self.tree.inner.borrow().revision
    }
    fn index_of(&self, key: RowKey, was: usize) -> Option<usize> {
        let s = self.tree.inner.borrow();
        let moved = match s.change {
            Some((at, _, _)) if was < at => Some(was),
            Some((at, removed, inserted)) if was >= at + removed => Some(was - removed + inserted),
            Some(_) => None,
            None => Some(was),
        };
        if let Some(index) = moved.filter(|i| s.shown.get(*i).is_some_and(|e| e.key == key)) {
            return Some(index);
        }
        s.shown.iter().position(|e| e.key == key)
    }
    fn accessibility(&self, index: usize) -> RowAccessibility {
        let s = self.tree.inner.borrow();
        let Some(e) = s.shown.get(index) else {
            return RowAccessibility::default();
        };
        RowAccessibility {
            level: Some(e.depth + 1),
            expanded: e.has_children.then(|| s.expanded.contains(&e.key)),
            position: Some((e.sibling.0 + 1, e.sibling.1)),
        }
    }
}

fn redraw(view: Option<gpui::EntityId>, window: &mut Window, cx: &mut App) {
    match view {
        Some(view) => cx.notify(view),
        None => window.refresh(),
    }
}

/// What a tree calls with a leaf: its key and shown row.
pub type NodeHandler = Rc<dyn Fn(RowKey, usize, &mut Window, &mut App)>;

/// A tree; build it with [`tree`].
#[derive(IntoElement)]
pub struct Tree {
    id: SharedString,
    state: TreeState,
    nodes: Rc<dyn TreeNodes>,
    name: Option<SharedString>,
    on_activate: Option<NodeHandler>,
    on_select: Option<NodeHandler>,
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
        style: StyleRefinement::default(),
    }
}

impl Tree {
    /// The accessible name of the tree.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// Called when a leaf is activated (Enter once per press, or a double click).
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
}

impl Styled for Tree {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Tree {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.state.build(self.nodes.as_ref());
        let view = Some(window.current_view());
        // A fold by the host's own call moved the cursor: the host hears it after this frame.
        if let (Some((key, at)), Some(select)) = (self.state.take_moved(), self.on_select.clone()) {
            window.defer(cx, move |window, cx| select(key, at, window, cx));
        }
        let rows = Rc::new(Rows {
            tree: self.state.clone(),
            nodes: self.nodes.clone(),
            indent: INDENT,
            view,
            on_select: self.on_select.clone(),
        });
        let (tree, nodes, leaf) = (self.state.clone(), self.nodes.clone(), self.on_activate);
        let activate = move |key: RowKey, index: usize, window: &mut Window, cx: &mut App| {
            if tree
                .inner
                .borrow()
                .shown
                .get(index)
                .is_some_and(|e| e.has_children)
            {
                tree.toggle(index, nodes.as_ref());
                redraw(view, window, cx);
            } else if let Some(leaf) = &leaf {
                leaf(key, index, window, cx);
            }
        };
        let step = Step {
            tree: self.state.clone(),
            nodes: self.nodes.clone(),
            view,
            on_select: self.on_select.clone(),
            focus: crate::focus::handle(&self.id, window, cx),
        };
        let mut element = list(self.id, &self.state.list, rows)
            .roles(Role::Tree, Role::TreeItem)
            .on_activate(activate)
            .when_some(self.name, |el, name| el.name(name))
            .when_some(self.on_select, |el, select| {
                el.on_select(move |key, index, window, cx| select(key, index, window, cx))
            })
            .wrap(move |el| {
                let context = format!("{} {}", crate::keymap::lists::list::CONTEXT, keys::CONTEXT);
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
    tree: TreeState,
    nodes: Rc<dyn TreeNodes>,
    view: Option<gpui::EntityId>,
    on_select: Option<NodeHandler>,
    /// The tree's own focused element (its list's).
    focus: gpui::FocusHandle,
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
            if let Some((_, index)) = step.tree.list.cursor() {
                f(&step, index, window, cx);
            }
        }
    }

    /// Right: unfolds the cursor's node, or moves to its first child once unfolded.
    fn expand(&self, index: usize, window: &mut Window, cx: &mut App) {
        let Some((key, _)) = self.tree.row(index) else {
            return;
        };
        if self.tree.is_expanded(key) {
            if self
                .tree
                .row(index + 1)
                .is_some_and(|(_, d)| d > self.depth(index))
            {
                self.go(index + 1, window, cx);
            }
        } else if self.tree.expand(index, self.nodes.as_ref()) {
            redraw(self.view, window, cx);
        }
    }

    /// Left: folds the cursor's node, or moves to its parent when folded or a leaf.
    fn collapse(&self, index: usize, window: &mut Window, cx: &mut App) {
        if self.tree.collapse(index) {
            redraw(self.view, window, cx);
        } else if let Some(parent) = self.tree.parent(index) {
            self.go(parent, window, cx);
        }
    }

    fn depth(&self, index: usize) -> usize {
        self.tree.row(index).map_or(0, |(_, d)| d)
    }

    fn go(&self, index: usize, window: &mut Window, cx: &mut App) {
        let Some((key, _)) = self.tree.row(index) else {
            return;
        };
        self.tree.list.select(index, key);
        redraw(self.view, window, cx);
        if let Some(select) = &self.on_select {
            select(key, index, window, cx);
        }
    }
}
