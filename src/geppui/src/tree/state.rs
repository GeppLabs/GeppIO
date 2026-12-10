//! The state a host keeps for one tree: the shown nodes flattened in order with their depth,
//! the unfolded nodes, the last change of the shown rows and the list's state under them.
//!
//! A change asks the host's [`TreeHierarchy`] only about the rows that change, with none of this
//! state borrowed; finding a node by key and moving the rows after it are done in memory, at
//! a cost in proportion to the shown rows.
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use super::{TreeHierarchy, TreeRow};
use crate::list::{ListState, RowAccessibility, RowHeights, RowKey, RowState, SelectionMode};

/// One shown node.
#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    pub key: RowKey,
    pub depth: usize,
    /// The position among its siblings and their number.
    pub sibling: (usize, usize),
    pub has_children: bool,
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
    /// A change that took the cursor to a node, not told to the host yet.
    moved: Option<(RowKey, usize)>,
}

impl TreeState {
    /// A tree with rows `row_height` CSS pixels tall and nothing unfolded.
    pub fn new(row_height: f32) -> Self {
        Self::with(RowHeights::Uniform(row_height))
    }

    /// A tree whose rows are as tall as their content, measured when a frame first builds
    /// them; a row not built yet counts `estimate` CSS pixels, and only the rows measured at
    /// another height are kept ([`RowHeights::Measured`]): for rows mostly of one height,
    /// with a few taller ones (a message under a node), at the cost of uniform rows. A row is
    /// as tall as its element: the content [`super::TreeNodes::render`] gives, or the element
    /// [`super::TreeNodes::wrap_row`] gives.
    pub fn measured(estimate: f32) -> Self {
        Self::with(RowHeights::Measured(estimate))
    }

    /// A second state over the same shown rows and unfolded nodes, with a list of its own
    /// (its scroll position, cursor and selection): for a second copy of a tree drawn beside
    /// the first, which follows every change of the rows at no cost. Change the rows through
    /// either; a cursor that a change moves is told to the tree that listens to its cursor
    /// ([`super::Tree::on_select`]).
    pub fn sharing_rows(&self) -> Self {
        let s = self.list.0.borrow();
        let heights = s.mode;
        drop(s);
        Self {
            inner: self.inner.clone(),
            list: ListState::new(heights, SelectionMode::Single),
        }
    }

    fn with(heights: RowHeights) -> Self {
        Self {
            inner: Rc::new(RefCell::new(Inner {
                shown: Vec::new(),
                expanded: HashSet::new(),
                built: false,
                revision: 0,
                change: None,
                moved: None,
            })),
            list: ListState::new(heights, SelectionMode::Single),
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

    /// The shown row of `node`, if it is shown. It looks first where the node most likely is
    /// (the cursor's row, the rows the last frame built, then the rows above them, where
    /// their parents are), then at the rest: it reads shown keys, never the host, at a cost
    /// in proportion to the shown rows when the node is far from the view or not shown.
    pub fn index_of(&self, node: RowKey) -> Option<usize> {
        let (cursor, rendered) = (self.list.cursor(), self.list.rendered_range());
        let s = self.inner.borrow();
        let len = s.shown.len();
        let at = |i: &usize| s.shown.get(*i).is_some_and(|e| e.key == node);
        let start = rendered.start.min(len);
        let end = rendered.end.clamp(start, len);
        cursor
            .map(|(_, i)| i)
            .filter(at)
            .or_else(|| (start..end).find(at))
            .or_else(|| (0..start).rev().find(at))
            .or_else(|| (end..len).find(at))
    }

    /// Rebuilds the shown nodes from the host's hierarchy at the next frame (after the
    /// hierarchy changed); the unfolded nodes stay unfolded. It asks the host about every
    /// shown row once.
    pub fn reload(&self) {
        self.inner.borrow_mut().built = false;
    }

    /// Marks `nodes` unfolded without inserting their rows: they show from the next build
    /// (the first frame, or after [`TreeState::reload`]), in one pass. A node already shown
    /// is only recorded, and its rows do not show before that build: unfold a shown node with
    /// [`TreeState::set_expanded`], which inserts them at once.
    pub fn mark_expanded(&self, nodes: impl IntoIterator<Item = RowKey>) {
        self.inner.borrow_mut().expanded.extend(nodes);
    }

    /// Marks `nodes` folded without removing their rows: they show folded from the next
    /// build ([`TreeState::reload`], or [`TreeState::replace_children`] of the top level), in
    /// one pass. Fold a shown node with [`TreeState::set_expanded`], which removes its rows at
    /// once.
    pub fn mark_folded(&self, nodes: impl IntoIterator<Item = RowKey>) {
        let mut s = self.inner.borrow_mut();
        for node in nodes {
            s.expanded.remove(&node);
        }
    }

    /// Unfolds or folds `node` by its key, as the host's own state says. A shown node's rows
    /// are inserted or removed at once, as [`TreeState::expand`] and [`TreeState::collapse`]
    /// do (the host is asked about its rows alone); a node that is not shown is only
    /// recorded, so that it shows unfolded or folded when it shows again, and folding it is
    /// how the host makes the tree forget a key. A shown node without children is not
    /// unfolded. Finding the node is [`TreeState::index_of`]. Returns whether anything
    /// changed.
    pub fn set_expanded(&self, node: RowKey, expanded: bool, nodes: &dyn TreeHierarchy) -> bool {
        match self.index_of(node) {
            Some(index) if expanded => self.expand(index, nodes),
            Some(index) => self.collapse(index),
            None if expanded => self.inner.borrow_mut().expanded.insert(node),
            None => self.inner.borrow_mut().expanded.remove(&node),
        }
    }

    /// Unfolds or folds shown row `index`; returns whether it changed.
    pub fn toggle(&self, index: usize, nodes: &dyn TreeHierarchy) -> bool {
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
    /// descendants, after it. Asks `nodes` only about them. A node recorded unfolded whose
    /// rows are not shown ([`TreeState::mark_expanded`]) gets them.
    pub fn expand(&self, index: usize, nodes: &dyn TreeHierarchy) -> bool {
        let Some(entry) = self.entry(index) else {
            return false;
        };
        let shown = {
            let s = self.inner.borrow();
            s.expanded.contains(&entry.key)
                && s.shown
                    .get(index + 1)
                    .is_some_and(|e| e.depth > entry.depth)
        };
        if !entry.has_children || shown {
            return false;
        }
        let rows = self.descendants_of(nodes, Some(entry.key), entry.depth + 1);
        let mut s = self.inner.borrow_mut();
        // A host that changed the tree while it was asked (not supported) changes nothing.
        if !s.holds(index, entry.key) || (!s.expanded.insert(entry.key) && rows.is_empty()) {
            return false;
        }
        let count = rows.len();
        s.shown.splice(index + 1..index + 1, rows);
        s.changed(index + 1, 0, count);
        true
    }

    /// Folds shown row `index`: removes the rows below it that are deeper. A cursor among
    /// them moves to the folded node, which becomes the selected row; the tree's
    /// [`super::Tree::on_select`] hears about it (from a click on the triangle at once,
    /// otherwise when the tree is next drawn).
    pub fn collapse(&self, index: usize) -> bool {
        let mut s = self.inner.borrow_mut();
        let Some(entry) = s.shown.get(index).copied() else {
            return false;
        };
        if !s.expanded.remove(&entry.key) {
            return false;
        }
        let end = s.end_of(index);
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

    /// Reads the children of `parent` again from `nodes` (`None`: the top level), after the
    /// host changed them (it listed a folder, or listed it again). When `parent` is shown and
    /// unfolded, the rows below it become its children now, with the rows of those already
    /// unfolded; when it is shown and folded, only whether it has children is read again; the
    /// top level is read whole, as the first frame reads it.
    ///
    /// The host is asked about `parent` and its new rows alone. Finding `parent`
    /// ([`TreeState::index_of`]) and moving the rows after it are done in memory, in
    /// proportion to the shown rows (moving the rows after a node near the top of a hundred
    /// thousand is the larger part). To change many nodes at once (a refresh of every
    /// unfolded node), [`TreeState::reload`] asks about every shown row once, which costs
    /// less than a replacement per node when the nodes are many (more than about ten at a
    /// hundred thousand rows, with a host that answers at once) or hold most of the rows.
    ///
    /// The cursor stays on its node while that node is still shown; a cursor whose node went
    /// moves to `parent` (for the top level, to the row now at its place), which
    /// [`super::Tree::on_select`] hears when the tree is next drawn. The unfolded state of
    /// rows that went and did not come back is forgotten. Rows inserted or removed above the
    /// view leave the rows on screen in place. Returns whether what the tree shows changed.
    pub fn replace_children(&self, parent: Option<RowKey>, nodes: &dyn TreeHierarchy) -> bool {
        // Where the new rows go, at what depth, whether the triangle changed, and whether to
        // ask for the children at all.
        let (start, depth, disclosure, ask) = match parent {
            None => (0, 0, false, true),
            Some(node) => {
                let Some(index) = self.index_of(node) else {
                    return false;
                };
                let Some(entry) = self.entry(index) else {
                    return false;
                };
                let has_children = nodes.has_children(node);
                let mut s = self.inner.borrow_mut();
                if !s.holds(index, node) {
                    return false;
                }
                s.shown[index].has_children = has_children;
                let disclosure = has_children != entry.has_children;
                if !s.expanded.contains(&node) {
                    return disclosure;
                }
                (index + 1, entry.depth + 1, disclosure, has_children)
            }
        };
        let rows = if ask {
            self.descendants_of(nodes, parent, depth)
        } else {
            Vec::new()
        };
        let cursor = self.list.cursor();
        let mut s = self.inner.borrow_mut();
        let end = match parent {
            // A host that changed the tree while it was asked (not supported): no more.
            Some(node) if !s.holds(start - 1, node) => return disclosure,
            Some(_) => s.end_of(start - 1),
            None => {
                s.built = true;
                s.shown.len()
            }
        };
        let (removed, inserted) = (end - start, rows.len());
        if removed == 0 && inserted == 0 {
            return disclosure;
        }
        let lost = cursor.is_some_and(|(key, _)| {
            s.shown[start..end].iter().any(|e| e.key == key) && !rows.iter().any(|e| e.key == key)
        });
        s.forget_unfolded(start..end, &rows);
        s.shown.splice(start..end, rows);
        s.changed(start, removed, inserted);
        if lost {
            let target = match (parent, cursor) {
                (Some(node), _) => Some((start - 1, node)),
                (None, Some((_, was))) => {
                    let index = was.min(s.shown.len().saturating_sub(1));
                    s.shown.get(index).map(|e| (index, e.key))
                }
                (None, None) => None,
            };
            if let Some((index, key)) = target {
                self.list.select(index, key);
                s.moved = Some((key, index));
            }
        }
        true
    }

    /// A move of the cursor by a change that the host has not heard about yet.
    pub(super) fn take_moved(&self) -> Option<(RowKey, usize)> {
        self.inner.borrow_mut().moved.take()
    }

    /// The shown row of `index`'s parent: the nearest row above it one level up.
    pub(super) fn parent(&self, index: usize) -> Option<usize> {
        let s = self.inner.borrow();
        let depth = s.shown.get(index)?.depth.checked_sub(1)?;
        s.shown[..index].iter().rposition(|e| e.depth == depth)
    }

    /// Shown row `index`, if any.
    pub(super) fn entry(&self, index: usize) -> Option<Entry> {
        self.inner.borrow().shown.get(index).copied()
    }

    /// The revision of the shown rows: it changes whenever they do.
    pub(super) fn revision(&self) -> u64 {
        self.inner.borrow().revision
    }

    /// The shown rows the list builds, as the host's [`TreeNodes::render`] receives them.
    pub(super) fn tree_rows(&self, rows: &[RowState]) -> Vec<TreeRow> {
        let s = self.inner.borrow();
        rows.iter()
            .map(|row| {
                // The list builds rows it counted from this state in the same frame; a row
                // past the end would be a node without children.
                let e = s.shown.get(row.index).copied().unwrap_or(Entry {
                    key: row.key,
                    depth: 0,
                    sibling: (0, 0),
                    has_children: false,
                });
                TreeRow {
                    node: e.key,
                    depth: e.depth,
                    has_children: e.has_children,
                    expanded: s.expanded.contains(&e.key),
                    row: *row,
                }
            })
            .collect()
    }

    /// The shown row of `key`, which was at `was` before the last change (an index the list
    /// stored at a frame): `was` itself when the row is still there, else `was` moved by that
    /// change, else the row found by reading every shown key. It never reads the list's
    /// state, which may be borrowed while this runs (the list's
    /// [`crate::list::ListRows::index_of`]).
    pub(super) fn locate(&self, key: RowKey, was: usize) -> Option<usize> {
        let s = self.inner.borrow();
        if s.holds(was, key) {
            return Some(was);
        }
        let moved = match s.change {
            Some((at, removed, inserted)) if was >= at + removed => Some(was - removed + inserted),
            _ => None,
        };
        if let Some(index) = moved.filter(|i| s.holds(*i, key)) {
            return Some(index);
        }
        s.shown.iter().position(|e| e.key == key)
    }

    /// Shown row `index`'s level, folded or unfolded state and position among its siblings.
    pub(super) fn accessibility(&self, index: usize) -> RowAccessibility {
        let s = self.inner.borrow();
        let Some(e) = s.shown.get(index) else {
            return RowAccessibility::default();
        };
        RowAccessibility {
            level: Some(e.depth + 1),
            expanded: e.has_children.then(|| s.expanded.contains(&e.key)),
            position: Some((e.sibling.0 + 1, e.sibling.1)),
        }
    }

    /// Builds the shown nodes from the host's hierarchy, unless they are built already.
    pub(super) fn build(&self, nodes: &dyn TreeHierarchy) {
        if self.inner.borrow().built {
            return;
        }
        let rows = self.descendants_of(nodes, None, 0);
        let mut s = self.inner.borrow_mut();
        let total = s.shown.len();
        let count = rows.len();
        s.shown = rows;
        s.built = true;
        s.changed(0, total, count);
    }

    /// The rows under `parent` (at `depth`) in order, depth first, without recursion, with
    /// the rows of its unfolded descendants. The host is asked with none of the state
    /// borrowed, so it may read it meanwhile.
    fn descendants_of(
        &self,
        nodes: &dyn TreeHierarchy,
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
            if has_children && self.is_expanded(key) {
                stack.push((Some(key), depth + 1, 0, nodes.children(Some(key))));
            }
        }
        out
    }
}

impl Inner {
    fn changed(&mut self, at: usize, removed: usize, inserted: usize) {
        self.revision += 1;
        self.change = Some((at, removed, inserted));
    }

    /// Whether shown row `index` is the node of `key`.
    fn holds(&self, index: usize, key: RowKey) -> bool {
        self.shown.get(index).is_some_and(|e| e.key == key)
    }

    /// The index after the rows below shown row `index` that are deeper than it. `index`
    /// must be a shown row.
    fn end_of(&self, index: usize) -> usize {
        let depth = self.shown[index].depth;
        self.shown[index + 1..]
            .iter()
            .position(|e| e.depth <= depth)
            .map_or(self.shown.len(), |at| index + 1 + at)
    }

    /// Forgets the unfolded state of the shown rows `went` that are not among `rows`, the
    /// rows that take their place; a node's unfolded descendants that were not shown are
    /// not known here. The new rows are read until every unfolded one is found again.
    fn forget_unfolded(&mut self, went: std::ops::Range<usize>, rows: &[Entry]) {
        let mut gone: HashSet<RowKey> = self.shown[went]
            .iter()
            .filter(|e| self.expanded.contains(&e.key))
            .map(|e| e.key)
            .collect();
        for row in rows {
            if gone.is_empty() {
                return;
            }
            gone.remove(&row.key);
        }
        for key in gone {
            self.expanded.remove(&key);
        }
    }
}
