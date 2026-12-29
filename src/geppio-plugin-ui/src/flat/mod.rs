//! What scrolls and holds much, laid flat: a long column of parts, of which only those in view are
//! drawn, whatever their number.
//!
//! **What is a part.** Columns in one another, and what the open tab of `tabs` holds, are one column
//! to whoever looks at them: each thing in them is a part, with the space at its sides and above it
//! that the columns gave ([`Piece::is_flat`]). Everything else is one part as a whole: a row with
//! what is in it, a list, and a column that is only as wide as what it holds.
//!
//! **What is laid flat.** The area, or a `scroll`, when what it holds counts more than [`FEW`]
//! ([`Prepared::is_flat`], [`Piece::is_long`]), its nodes and their texts; the height is never asked.
//! An area is not in which something takes the room that the rest leaves, a `scroll`, a list or a
//! column that shares out its free space: how high the rest is matters there. A `scroll` is not that
//! is as wide as what is in it, for all of that says how wide, nor one in a row of a list or in a row
//! that wraps, which are as high as what is in them: it would have all of its parts in view. A node is
//! as high and as wide in one form as in the other, and the ids of what is drawn are the same.
//!
//! Nothing here keeps a node of a tree, or the values.
//!
//! [`FEW`]: crate::prepared::FEW

mod about;

use std::ops::Range;
use std::sync::{Arc, Weak};

use geppio_plugin_api::view::kind::{Align, Kind};
use geppui::{GroupKey, PartKey, TabWay};

use crate::look::RING;
use crate::prepared::{Piece, Prepared, What};
use about::{Height, stops};
pub(crate) use about::{Now, is_titles, room_of, stop_in};

/// The parts of something that is laid flat, in order, as they show.
pub(crate) struct Laid {
    tree: Weak<Prepared>,
    /// The number of what is in the area ([`crate::kept::Stay`]): another one, and the parts may be
    /// others, or others as high.
    pub(crate) contents: u64,
    parts: Vec<Part>,
    /// The parts in which Tab stops, by their places in `parts`, in order.
    stops: Vec<usize>,
    /// The open tabs that parts are in, each after what it is in itself.
    tabs: Vec<Open>,
}

/// A part.
#[derive(Clone, Copy)]
pub(crate) struct Part {
    /// The node, by its place in the tree, and its number ([`Piece::space`]).
    node: u32,
    space: u64,
    /// The space around it, CSS pixels.
    pub(crate) above: f32,
    pub(crate) below: f32,
    pub(crate) side: f32,
    /// Where it is from side to side when it does not take the whole width.
    pub(crate) align: Align,
    height: Height,
    /// The open tab that it is in, by its place in [`Laid::tabs`].
    tab: Option<usize>,
    /// The open tab of these titles, by its place in the tree, when nothing in it is a part.
    empty: Option<u32>,
}

/// An open tab.
#[derive(Clone, Copy)]
struct Open {
    node: u32,
    space: u64,
    /// The one that its `tabs` are in.
    around: Option<usize>,
}

/// What a column gives to what is in it.
#[derive(Clone, Copy)]
struct Column {
    gap: f32,
    padding: f32,
    /// The space at each side, with that of the columns around.
    side: f32,
    align: Align,
    tab: Option<usize>,
}

impl Column {
    /// A column with nothing around what is in it.
    const PLAIN: Column = Column {
        gap: 0.0,
        padding: 0.0,
        side: 0.0,
        align: Align::Stretch,
        tab: None,
    };
}

impl Laid {
    /// The parts of `scroll`, a node of `tree`, or of the whole area, as they are `now`. The ring of a
    /// control in them has room at each edge.
    pub(crate) fn new(
        tree: &Arc<Prepared>,
        scroll: Option<&Piece>,
        now: Now<'_>,
        contents: u64,
    ) -> Laid {
        let mut layer = Layer {
            now,
            above: 0.0,
            laid: Laid {
                tree: Arc::downgrade(tree),
                contents,
                parts: Vec::new(),
                stops: Vec::new(),
                tabs: Vec::new(),
            },
        };
        let children = scroll.map_or(std::slice::from_ref(tree.root()), Piece::children);
        layer.column(children, Column::PLAIN);
        let (mut laid, below) = (layer.laid, layer.above);
        if let Some(first) = laid.parts.first_mut() {
            first.above += RING;
        }
        if let Some(last) = laid.parts.last_mut() {
            last.below = below + RING;
        }
        for part in &mut laid.parts {
            part.side += RING;
        }
        laid
    }

    pub(crate) fn count(&self) -> usize {
        self.parts.len()
    }

    pub(crate) fn part(&self, index: usize) -> &Part {
        &self.parts[index]
    }

    /// The node of `part`, while its tree is the one that is drawn.
    pub(crate) fn node(&self, part: &Part) -> Option<Arc<Piece>> {
        self.tree.upgrade()?.node(part.node).cloned()
    }

    /// The open tab of the titles in `part`, when it has nothing in it, the same way.
    pub(crate) fn empty_tab(&self, part: &Part) -> Option<Arc<Piece>> {
        self.tree.upgrade()?.node(part.empty?).cloned()
    }

    /// The open tab of this number, the same way.
    pub(crate) fn tab(&self, space: GroupKey) -> Option<Arc<Piece>> {
        let own = self.tabs.iter().find(|own| own.space == space)?;
        self.tree.upgrade()?.node(own.node).cloned()
    }

    /// The open tabs that part `index` is in, from the outermost in.
    pub(crate) fn tabs_of(&self, index: usize) -> Vec<GroupKey> {
        let mut next = self.parts[index].tab;
        let mut around = Vec::new();
        while let Some(own) = next.map(|at| self.tabs[at]) {
            around.push(own.space);
            next = own.around;
        }
        around.reverse();
        around
    }

    /// The part that a node is, or is in: `way` is what the node is in, from what is laid flat on,
    /// and itself.
    pub(crate) fn index_of(&self, way: &[Arc<Piece>]) -> Option<usize> {
        let whole = |own: &&Arc<Piece>| !own.is_flat() && own.kind() != Kind::Tab;
        let own = way.iter().find(whole).or(way.last())?;
        let mut parts = self.parts.iter();
        parts.position(|part| part.space == own.space())
    }

    /// The node that Tab stops at first in part `index`, going this way.
    pub(crate) fn stop_in(&self, index: usize, way: TabWay, now: Now<'_>) -> Option<Arc<Piece>> {
        let node = self.node(self.part(index))?;
        if is_titles(&node) {
            return Some(node);
        }
        about::stop_in(&node, way, now).cloned()
    }

    /// The first of the parts `among` in which Tab stops, going that way.
    pub(crate) fn stop(&self, among: Range<usize>, way: TabWay) -> Option<usize> {
        let place = |index: usize| self.stops.partition_point(|stop| *stop < index);
        let own = self.stops.get(place(among.start)..place(among.end))?;
        let stop = match way {
            TabWay::Forward => own.first(),
            TabWay::Backward => own.last(),
        };
        stop.copied()
    }
}

impl Part {
    pub(crate) fn key(&self) -> PartKey {
        self.space
    }

    /// About how high it is in a place so wide, with the space around it, CSS pixels.
    pub(crate) fn height(&self, width: f32) -> f32 {
        self.above + self.below + self.height.at(width - 2.0 * self.side)
    }
}

struct Layer<'a> {
    now: Now<'a>,
    /// The space between the part before and the next one.
    above: f32,
    laid: Laid,
}

impl Layer<'_> {
    fn column(&mut self, children: &[Arc<Piece>], own: Column) {
        self.above += own.padding;
        let mut first = true;
        let values = self.now.values;
        for child in children.iter().filter(|child| child.is_there(values)) {
            if !std::mem::take(&mut first) {
                self.above += own.gap;
            }
            match child.what() {
                What::Column(style) if child.is_flat() => {
                    let padding = style.padding.pixels() as f32;
                    let inside = Column {
                        gap: style.gap.pixels() as f32,
                        padding,
                        side: own.side + padding,
                        align: style.align,
                        tab: own.tab,
                    };
                    self.column(child.children(), inside);
                }
                _ if is_titles(child) => {
                    // They are a part, and then comes what the open tab holds.
                    self.part(child, Height::of_titles(), own);
                    self.open_tab(child, own);
                }
                _ => {
                    let (height, _) = about::room_of(child, self.now);
                    self.part(child, height, own);
                }
            }
        }
        self.above += own.padding;
    }

    fn part(&mut self, piece: &Piece, height: Height, own: Column) {
        if stops(piece, self.now.values) {
            self.laid.stops.push(self.laid.parts.len());
        }
        self.laid.parts.push(Part {
            node: piece.place(),
            space: piece.space(),
            above: std::mem::take(&mut self.above),
            below: 0.0,
            side: own.side,
            align: own.align,
            height,
            tab: own.tab,
            empty: None,
        });
    }

    fn open_tab(&mut self, tabs: &Piece, own: Column) {
        let Some(open) = self.now.open_tab(tabs) else {
            return;
        };
        let around = own.tab;
        let own = Column {
            side: own.side,
            tab: Some(self.laid.tabs.len()),
            ..Column::PLAIN
        };
        self.laid.tabs.push(Open {
            node: open.place(),
            space: open.space(),
            around,
        });
        let titles = self.laid.parts.len() - 1;
        self.column(open.children(), own);
        if self.laid.parts.len() == titles + 1 {
            // One that shows nothing is there all the same for who does not see the screen.
            self.laid.tabs.pop();
            self.laid.parts[titles].empty = Some(open.place());
        }
    }
}

#[cfg(test)]
mod tests;
