//! The state a host keeps for one list: its rows' heights, the scroll position, the cursor
//! and the selection by key, and what the last frame showed.
use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui::{Bounds, Pixels, Point, point, px};

use super::heights::Heights;
use super::{ListRows, RowHeights, RowKey, SelectionMode};
use crate::scrollbar::ScrollTarget;

/// Where [`ListState::scroll_to`] puts a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollTo {
    /// Only as far as needed to show the whole row.
    Nearest,
    /// The row at the top of the viewport.
    Top,
    /// The row in the middle of the viewport.
    Center,
}

/// A list's state; keep one per list in the owning view (clones share it). See
/// [`crate::list`](mod@crate::list).
#[derive(Clone)]
pub struct ListState(pub(crate) Rc<RefCell<Inner>>);

pub(crate) struct Inner {
    pub mode: RowHeights,
    pub selection_mode: SelectionMode,
    pub heights: Heights,
    /// The provider's revision the heights and keys were read at; none before the first
    /// frame.
    pub revision: Option<u64>,
    /// CSS pixels scrolled from the top.
    pub scroll: f64,
    /// The viewport's height in CSS pixels and its bounds in the window, at the last frame.
    pub viewport: f64,
    pub bounds: Bounds<Pixels>,
    /// Window pixels per CSS pixel at the last frame.
    pub scale: f32,
    pub pending: Option<(usize, ScrollTo)>,
    /// The top row's key and index, and how far into it the viewport starts.
    pub anchor: Option<(RowKey, usize, f64)>,
    /// The cursor's row: its key and index.
    pub cursor: Option<(RowKey, usize)>,
    /// The other end of a range selection: its key and index.
    pub anchor_row: Option<(RowKey, usize)>,
    pub selected: HashSet<RowKey>,
    /// Rows on screen, and rows laid out with the overscan, at the last frame.
    pub visible: Range<usize>,
    pub rendered: Range<usize>,
    /// The keys of the rows laid out at the last frame, in the order of `rendered`.
    pub drawn: Vec<RowKey>,
    /// The rows measured at another height than the estimate ([`RowHeights::Measured`]), by
    /// key: their height and the index they had.
    pub measured: std::collections::HashMap<RowKey, (f32, usize)>,
    /// The type-ahead text and when its last character came (ms on GeppUI's clock).
    pub typed: (String, f64),
}

impl ListState {
    /// A list whose rows are `heights` tall, with `selection` of one row or several.
    pub fn new(heights: RowHeights, selection: SelectionMode) -> Self {
        Self(Rc::new(RefCell::new(Inner {
            mode: heights,
            selection_mode: selection,
            heights: Heights::uniform(0, 1.0),
            revision: None,
            scroll: 0.0,
            viewport: 0.0,
            bounds: Bounds::default(),
            scale: 1.0,
            pending: None,
            anchor: None,
            cursor: None,
            anchor_row: None,
            selected: HashSet::new(),
            visible: 0..0,
            rendered: 0..0,
            drawn: Vec::new(),
            measured: std::collections::HashMap::new(),
            typed: (String::new(), f64::NEG_INFINITY),
        })))
    }

    /// The number of rows at the last frame.
    pub fn total(&self) -> usize {
        self.0.borrow().heights.count()
    }

    /// The rows the last frame showed, at least in part (indices).
    pub fn visible_range(&self) -> Range<usize> {
        self.0.borrow().visible.clone()
    }

    /// The rows the last frame laid out: the visible ones and a few more on each side.
    pub fn rendered_range(&self) -> Range<usize> {
        self.0.borrow().rendered.clone()
    }

    /// The cursor's row (the keyboard's position): its key and index.
    pub fn cursor(&self) -> Option<(RowKey, usize)> {
        self.0.borrow().cursor
    }

    /// Whether the row of `key` is selected.
    pub fn is_selected(&self, key: RowKey) -> bool {
        self.0.borrow().selected.contains(&key)
    }

    /// The selected rows' keys, in no particular order.
    pub fn selected(&self) -> Vec<RowKey> {
        self.0.borrow().selected.iter().copied().collect()
    }

    /// CSS pixels scrolled from the top.
    pub fn scroll_top(&self) -> f64 {
        self.0.borrow().scroll
    }

    /// The most the list scrolls, in CSS pixels: its rows' height less the viewport's, as
    /// the last frame laid them out.
    pub fn max_scroll(&self) -> f64 {
        self.0.borrow().max_scroll()
    }

    /// Scrolls row `index` into view at the next frame.
    pub fn scroll_to(&self, index: usize, to: ScrollTo) {
        self.0.borrow_mut().pending = Some((index, to));
    }

    /// Makes row `index` (key `key`) the cursor and the only selected row, and shows it.
    pub fn select(&self, index: usize, key: RowKey) {
        let mut s = self.0.borrow_mut();
        s.cursor = Some((key, index));
        s.anchor_row = Some((key, index));
        s.selected.clear();
        s.selected.insert(key);
        s.pending = Some((index, ScrollTo::Nearest));
    }

    /// Clears the selection; the cursor stays.
    pub fn clear_selection(&self) {
        self.0.borrow_mut().selected.clear();
    }
}

impl Inner {
    /// Reads the provider's heights and moves the cursor, the selection and the scroll
    /// anchor to the rows' new places when its revision changed since the last frame. One
    /// pass over the rows for rows of known heights; for measured rows, one
    /// [`ListRows::index_of`] per row measured at another height than the estimate; nothing
    /// per row otherwise.
    pub fn sync(&mut self, rows: &dyn ListRows) {
        let revision = rows.revision();
        let count = rows.count();
        if self.revision == Some(revision) && self.heights.count() == count {
            return;
        }
        let first = self.revision.is_none();
        self.revision = Some(revision);
        self.heights = match self.mode {
            RowHeights::Uniform(height) => Heights::uniform(count, height),
            RowHeights::Known => Heights::varied((0..count).map(|i| rows.height(i)).collect()),
            RowHeights::Measured(estimate) => {
                // Each row measured at another height is found again by its key; a row that
                // went is forgotten.
                let measured = std::mem::take(&mut self.measured);
                let mut kept = std::collections::HashMap::new();
                let mut own = Vec::new();
                for (key, (height, was)) in measured {
                    if let Some(index) = rows.index_of(key, was) {
                        kept.insert(key, (height, index));
                        own.push((index, height));
                    }
                }
                self.measured = kept;
                Heights::sparse(count, estimate, own)
            }
        };
        if first {
            return;
        }
        let last = count.saturating_sub(1);
        let before = self.cursor.map(|(_, i)| i);
        if let Some((key, old)) = self.cursor {
            let index = rows.index_of(key, old).unwrap_or(old.min(last));
            self.cursor = (count > 0).then(|| (rows.key(index), index));
        }
        // A scroll asked for the cursor's row follows the row.
        if let (Some(before), Some((_, now)), Some((target, _))) =
            (before, self.cursor, self.pending.as_mut())
            && *target == before
        {
            *target = now;
        }
        if let Some((key, old)) = self.anchor_row {
            let index = rows.index_of(key, old).unwrap_or(old.min(last));
            self.anchor_row = (count > 0).then(|| (rows.key(index), index));
        }
        if !self.selected.is_empty() {
            match self.selection_mode {
                // One row: the cursor's, wherever it went.
                SelectionMode::Single => {
                    self.selected.clear();
                    self.selected.extend(self.cursor.map(|(key, _)| key));
                }
                // Several rows: the ones still present, in one pass over the keys.
                SelectionMode::Multiple => {
                    let present: HashSet<RowKey> = (0..count).map(|i| rows.key(i)).collect();
                    self.selected.retain(|key| present.contains(key));
                }
            }
        }
        if let Some((key, was, into)) = self.anchor
            && let Some(index) = rows.index_of(key, was)
        {
            self.scroll = self.heights.top(index) + into;
        }
    }

    /// The most the list scrolls, CSS pixels.
    pub fn max_scroll(&self) -> f64 {
        (self.heights.total() - self.viewport).max(0.0)
    }

    /// After the viewport shrank from `before` CSS pixels: a cursor's row that was whole in
    /// view at that height (at the current position, the rows' changes since the last frame
    /// applied) asks to stay in view, as far as needed ([`ScrollTo::Nearest`]), unless another
    /// scroll is pending.
    pub fn keep_cursor(&mut self, before: f64) {
        /// What rounding may leave of a row that sat exactly at an edge, CSS pixels.
        const SLACK: f64 = 0.01;
        if self.pending.is_some() {
            return;
        }
        let Some((_, index)) = self.cursor.filter(|(_, i)| *i < self.heights.count()) else {
            return;
        };
        let top = self.heights.top(index);
        let bottom = top + self.heights.height(index);
        if top >= self.scroll - SLACK && bottom <= self.scroll + before + SLACK {
            self.pending = Some((index, ScrollTo::Nearest));
        }
    }

    /// Applies a pending scroll to a row and keeps the position in range.
    pub fn settle_scroll(&mut self) {
        if let Some((index, to)) = self.pending.take()
            && index < self.heights.count()
        {
            let top = self.heights.top(index);
            let bottom = top + self.heights.height(index);
            self.scroll = match to {
                ScrollTo::Top => top,
                ScrollTo::Center => top - (self.viewport - (bottom - top)) / 2.0,
                ScrollTo::Nearest if top < self.scroll => top,
                ScrollTo::Nearest if bottom > self.scroll + self.viewport => bottom - self.viewport,
                ScrollTo::Nearest => self.scroll,
            };
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Rows per page: the viewport's height in rows of the cursor's height, at least one.
    pub fn page_rows(&self) -> usize {
        let height = self
            .cursor
            .map_or(self.heights.height(0), |(_, i)| self.heights.height(i))
            .max(1.0);
        ((self.viewport / height).floor() as usize).max(1)
    }
}

/// The list as a scroll target: what its scrollbar reads and moves, unless the list is
/// locked (`true`), when the bar moves nothing.
pub(crate) struct Scroll(pub ListState, pub bool);

impl ScrollTarget for Scroll {
    fn offset(&self) -> Point<Pixels> {
        let s = self.0.0.borrow();
        point(px(0.0), px(-(s.scroll as f32) * s.scale))
    }
    fn max_offset(&self) -> Point<Pixels> {
        let s = self.0.0.borrow();
        point(px(0.0), px(s.max_scroll() as f32 * s.scale))
    }
    fn viewport(&self) -> Bounds<Pixels> {
        self.0.0.borrow().bounds
    }
    fn set_offset(&self, offset: Point<Pixels>) {
        if self.1 {
            return;
        }
        let mut s = self.0.0.borrow_mut();
        let scale = s.scale.max(f32::EPSILON);
        s.scroll = f64::from(-f32::from(offset.y) / scale);
        s.scroll = s.scroll.clamp(0.0, s.max_scroll());
    }
}
