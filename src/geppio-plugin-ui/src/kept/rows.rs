//! The rows of a list and the tabs of a strip as the library knows them: each by a number, which
//! stays its own while trees have it and is never another's.
//!
//! Nothing here keeps a tree or the values: a list that is not drawn, or was not yet, knows its
//! rows by their keys.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use geppio_plugin_api::view::NodeKey;
use geppui::{ListState, RowHeights, RowKey, ScrollTo, SelectionMode, TabStripState};
use gpui::Pixels;

use crate::look::ROW;
use crate::prepared::Piece;
use crate::values::Values;

/// The number of each child of a node.
pub(crate) struct Numbers {
    /// The node, as its last tree had it: to know it again.
    piece: Weak<Piece>,
    /// The numbers of its children, in order.
    order: Vec<u64>,
    of: HashMap<NodeKey, u64>,
    last: u64,
}

impl Numbers {
    pub(crate) fn new(piece: &Arc<Piece>) -> Numbers {
        let mut own = Numbers {
            piece: Weak::new(),
            order: Vec::new(),
            of: HashMap::new(),
            last: 0,
        };
        own.follow(piece);
        own
    }

    /// The node is `piece` now, whose children are numbered: with the number its key had, or with a
    /// new one. Whether it is another one than before.
    pub(crate) fn follow(&mut self, piece: &Arc<Piece>) -> bool {
        if std::ptr::eq(self.piece.as_ptr(), Arc::as_ptr(piece)) {
            return false;
        }
        self.piece = Arc::downgrade(piece);
        let mut before = std::mem::take(&mut self.of);
        self.order.clear();
        // The contract gives every row and every tab a key.
        for key in piece.children().iter().filter_map(|child| child.key()) {
            let (key, number) = before.remove_entry(key).unwrap_or_else(|| {
                self.last += 1;
                (key.clone(), self.last)
            });
            self.of.insert(key, number);
            self.order.push(number);
        }
        true
    }

    /// The numbers of the children, in order.
    pub(crate) fn order(&self) -> &[u64] {
        &self.order
    }

    pub(crate) fn of(&self, key: &NodeKey) -> Option<u64> {
        self.of.get(key).copied()
    }

    /// The key of the child `number`. It looks at them all: it is asked when the person acts.
    pub(crate) fn key(&self, number: u64) -> Option<&NodeKey> {
        let mut all = self.of.iter();
        all.find(|(_, own)| **own == number).map(|(key, _)| key)
    }
}

/// The values that an area goes by now. Those of its last draw may be gone: the area is not drawn
/// for a change of what it does not show.
#[derive(Clone, Default)]
pub(crate) struct Present(Rc<RefCell<Weak<Values>>>);

impl Present {
    pub(crate) fn set(&self, values: &Arc<Values>) {
        self.0.replace(Arc::downgrade(values));
    }
}

/// How high each row of a list was when it was drawn last, by its number: one that comes back into
/// view and waits for its turn there keeps to that.
#[derive(Clone, Default)]
struct Highs(Rc<RefCell<HashMap<RowKey, Pixels>>>);

impl Highs {
    /// The list has these rows now, and nothing is kept of another one.
    fn follow(&self, numbers: &Numbers) {
        let mut of = self.0.borrow_mut();
        let all = numbers.order().iter();
        *of = all.filter_map(|own| of.remove_entry(own)).collect();
    }
}

/// The rows of a list that show, in order.
pub(crate) struct Shown {
    /// The list and the values, as they were drawn.
    list: Weak<Piece>,
    values: Weak<Values>,
    present: Present,
    highs: Highs,
    rows: Vec<Row>,
    /// A number that changes when another row shows, or in another place.
    pub(crate) revision: u64,
}

/// A row that shows.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Row {
    /// Its place among all the rows of the list.
    place: usize,
    number: RowKey,
}

impl Shown {
    fn new(
        piece: &Arc<Piece>,
        numbers: &Numbers,
        values: &Arc<Values>,
        (present, highs): (Present, Highs),
        revision: u64,
    ) -> Shown {
        let all = std::iter::zip(piece.children(), numbers.order()).enumerate();
        Shown {
            list: Arc::downgrade(piece),
            values: Arc::downgrade(values),
            present,
            highs,
            rows: all
                .filter(|(_, (row, _))| row.is_shown(values))
                .map(|(place, (_, number))| Row {
                    place,
                    number: *number,
                })
                .collect(),
            revision,
        }
    }

    pub(crate) fn count(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn number(&self, index: usize) -> RowKey {
        self.rows[index].number
    }

    /// The list, while its tree is the one that is drawn.
    pub(crate) fn list(&self) -> Option<Arc<Piece>> {
        self.list.upgrade()
    }

    /// The values now. A name is read from them when the person types it.
    pub(crate) fn values(&self) -> Option<Arc<Values>> {
        self.present.0.borrow().upgrade()
    }

    /// The row at `index`, of `list` as [`Shown::list`] gives it.
    pub(crate) fn row<'a>(&self, list: &'a Piece, index: usize) -> &'a Arc<Piece> {
        &list.children()[self.rows[index].place]
    }

    /// How high the row at `index` was when it was drawn last; none when it never was.
    pub(crate) fn height(&self, index: usize) -> Option<Pixels> {
        self.highs.0.borrow().get(&self.number(index)).copied()
    }

    /// What is told how high the row at `index` is, which is drawn now.
    pub(crate) fn sees(&self, index: usize) -> impl Fn(Pixels) + 'static {
        let (highs, number) = (self.highs.clone(), self.number(index));
        move |height| {
            highs.0.borrow_mut().insert(number, height);
        }
    }

    fn numbers(&self) -> impl Iterator<Item = RowKey> {
        self.rows.iter().map(|row| row.number)
    }
}

/// What goes on of a list: its place, its cursor and the heights of its rows.
pub(crate) struct Lines {
    pub(crate) state: ListState,
    pub(crate) numbers: Numbers,
    shown: Rc<Shown>,
    /// How far it was scrolled in the last draw.
    was_at: f64,
}

impl Lines {
    pub(crate) fn new(piece: &Arc<Piece>, values: &Arc<Values>, present: Present) -> Lines {
        let numbers = Numbers::new(piece);
        let kept = (present, Highs::default());
        let shown = Rc::new(Shown::new(piece, &numbers, values, kept, 0));
        Lines {
            state: ListState::new(RowHeights::Measured(ROW), SelectionMode::Single),
            numbers,
            shown,
            was_at: 0.0,
        }
    }

    /// Whether it is scrolled to another place than in the last draw.
    pub(crate) fn moves(&mut self) -> bool {
        let top = self.state.scroll_top();
        (std::mem::replace(&mut self.was_at, top) - top).abs() > f64::EPSILON
    }

    /// The rows of `piece` that show with `values`. They are worked out again only when one of the
    /// two is another one, whatever else is drawn.
    pub(crate) fn shown(&mut self, piece: &Arc<Piece>, values: &Arc<Values>) -> &Rc<Shown> {
        let another = self.numbers.follow(piece);
        if another || !std::ptr::eq(self.shown.values.as_ptr(), Arc::as_ptr(values)) {
            let (present, highs) = (self.shown.present.clone(), self.shown.highs.clone());
            if another {
                highs.follow(&self.numbers);
            }
            let revision = self.shown.revision;
            let kept = (present, highs);
            let mut next = Shown::new(piece, &self.numbers, values, kept, revision);
            if !next.numbers().eq(self.shown.numbers()) {
                next.revision += 1;
            }
            self.shown = Rc::new(next);
        }
        &self.shown
    }

    /// Makes `chosen` the row that is chosen in the list too, and brings it into view if `bring`.
    pub(crate) fn choose(&self, chosen: Option<&NodeKey>, bring: bool) {
        match chosen.and_then(|key| self.place(key)) {
            Some((index, number)) if bring => self.state.select(index, number),
            Some((index, number)) if !self.state.is_selected(number) => {
                self.state.set_cursor(index, number);
            }
            Some(_) => {}
            // None is, or the one that is does not show.
            None => self.state.clear_selection(),
        }
    }

    /// Brings the row `key` into view.
    pub(crate) fn bring(&self, key: &NodeKey) {
        if let Some((index, _)) = self.place(key) {
            self.state.scroll_to(index, ScrollTo::Nearest);
        }
    }

    /// The place of the row `key` among those that show, and its number.
    fn place(&self, key: &NodeKey) -> Option<(usize, RowKey)> {
        let number = self.numbers.of(key)?;
        let index = self.shown.numbers().position(|own| own == number)?;
        Some((index, number))
    }
}

/// What goes on of `tabs`: how far its titles went, and the number of each.
pub(crate) struct Strip {
    pub(crate) state: TabStripState,
    pub(crate) numbers: Numbers,
}

impl Strip {
    pub(crate) fn new(piece: &Arc<Piece>) -> Strip {
        Strip {
            state: TabStripState::new(),
            numbers: Numbers::new(piece),
        }
    }
}

#[cfg(test)]
mod tests;
