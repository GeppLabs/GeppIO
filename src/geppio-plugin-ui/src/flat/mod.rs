//! What scrolls and holds much, laid flat: a long column of parts, of which only those in view are
//! drawn, whatever their number.
//!
//! **What is a part.** Columns in one another, and what the open tab of `tabs` holds, are one column
//! to whoever looks at them: each thing in them is a part, with the space at its sides and above it
//! that the columns gave ([`Piece::is_flat`]). Of a written text each block is one. Everything else is
//! one part as a whole: a row with what is in it, a list, and a column that is only as wide as what it
//! holds.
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

use std::iter::zip;
use std::ops::Range;
use std::sync::{Arc, Weak};

use geppio_plugin_api::view::kind::{Align, Kind};
use geppui::{GroupKey, PartKey, RichText, TabWay};

use crate::look::RING;
use crate::prepared::{Piece, Prepared, What};
use about::{Height, stops};
pub(crate) use about::{Now, Row, is_titles, room_of, rows_of, stop_in};

/// The parts of something that is laid flat, in order, as they show.
pub(crate) struct Laid {
    tree: Weak<Prepared>,
    /// The number of what is in the area and of which texts the view ends in: another one, and the
    /// parts may be others, or others as high, or Tab stops in others.
    pub(crate) contents: u64,
    /// The number of these parts among those that what scrolls had: another one, and they are others.
    pub(crate) revision: u64,
    parts: Vec<Part>,
    /// The parts in which Tab stops, by their places in `parts`, in order.
    stops: Vec<usize>,
    /// The open tabs that parts are in, each after what it is in itself.
    tabs: Vec<Open>,
    /// The written texts whose blocks are parts, in order; and how they were ([`texts_as_they_are`]).
    texts: Vec<Flowing>,
    were: u64,
    /// How often the library asked how high a part is.
    #[cfg(test)]
    pub(crate) asked: std::cell::Cell<usize>,
}

/// A written text whose blocks are parts. It holds nothing of what was read: that may be much to let go
/// of ([`crate::kept::Text::read`]).
struct Flowing {
    drawn: RichText,
    /// How often it was replaced ([`crate::kept::Text::others`]).
    others: u32,
    /// The first of its parts.
    first: usize,
}

/// A part.
#[derive(Clone, Copy, PartialEq)]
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
    /// The number that it has after that of its node, for a block of a written text; and that text, by
    /// its place in [`Laid::texts`].
    number: u32,
    text: Option<u32>,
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
                revision: 0,
                parts: Vec::new(),
                stops: Vec::new(),
                tabs: Vec::new(),
                texts: Vec::new(),
                were: 0,
                #[cfg(test)]
                asked: std::cell::Cell::default(),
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
        laid.were = texts_as_they_are(&laid.texts);
        laid
    }

    /// Whether the person opened a code in it, or closed one, since: it has other parts now.
    pub(crate) fn is_old(&self) -> bool {
        self.were != texts_as_they_are(&self.texts)
    }

    /// Whether these are the parts of `before`, each as high, but for the blocks of written texts: one
    /// in which its text went on is higher now. The library goes by what it knew of it until it is drawn,
    /// or until there are other parts, and that is one block of each text at the most.
    pub(crate) fn is_like(&self, before: &Laid) -> bool {
        let mut texts = zip(&self.texts, &before.texts);
        let mut parts = zip(&self.parts, &before.parts);
        (self.parts.len(), self.texts.len(), self.were)
            == (before.parts.len(), before.texts.len(), before.were)
            && texts.all(|(own, had)| own.others == had.others)
            && parts.all(|(own, had)| own.is_like(had))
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

    /// Which part of a written text part `index` is, when it is a block of one.
    pub(crate) fn block(&self, index: usize) -> Option<usize> {
        let text = self.parts[index].text?;
        Some(index - self.texts.get(text as usize)?.first)
    }

    /// The written texts whose blocks are parts, the same way.
    pub(crate) fn written(&self) -> impl Iterator<Item = Arc<Piece>> {
        let firsts = self.texts.iter().map(|text| self.parts.get(text.first));
        firsts.filter_map(|part| self.node(part?))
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
    /// and itself. Of a written text it is the first one.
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
        // A text knows its own stops, and most have none: each that is among them is asked.
        let begins = |index: usize| self.texts.partition_point(|text| text.first < index);
        let texts = begins(among.start + 1).saturating_sub(1)..begins(among.end);
        let mut texts = self.texts.get(texts)?.iter();
        let in_a_text = |text: &Flowing| {
            let own = among.start.saturating_sub(text.first)..among.end - text.first;
            Some(text.first + text.drawn.stop(own, way)?)
        };
        match way {
            TabWay::Forward => {
                let of_texts = texts.find_map(in_a_text);
                own.first().copied().into_iter().chain(of_texts).min()
            }
            TabWay::Backward => own.last().copied().max(texts.rev().find_map(in_a_text)),
        }
    }
}

/// A number that is another one once a text has other parts.
fn texts_as_they_are(texts: &[Flowing]) -> u64 {
    texts.iter().map(|text| text.drawn.revision()).sum()
}

impl Part {
    fn is_like(&self, before: &Part) -> bool {
        let height = match self.text {
            Some(_) => before.height,
            None => self.height,
        };
        Part { height, ..*self } == *before
    }

    pub(crate) fn key(&self) -> PartKey {
        self.space + u64::from(self.number)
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
                What::Written { .. } => self.text(child, own),
                _ => {
                    let (height, _) = about::room_of(child, self.now);
                    self.part(child, height, own);
                }
            }
        }
        self.above += own.padding;
    }

    fn part(&mut self, piece: &Piece, height: Height, own: Column) {
        if stops(piece, self.now) {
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
            number: 0,
            text: None,
        });
    }

    fn text(&mut self, piece: &Piece, own: Column) {
        let Some(text) = (self.now.text)(piece) else {
            return;
        };
        let (first, at) = (self.laid.parts.len(), self.laid.texts.len() as u32);
        for row in text.rows.iter() {
            self.laid.parts.push(Part {
                node: piece.place(),
                space: piece.space(),
                above: std::mem::take(&mut self.above),
                below: 0.0,
                side: own.side,
                align: own.align,
                height: row.height,
                tab: own.tab,
                empty: None,
                number: row.number,
                text: Some(at),
            });
        }
        self.laid.texts.push(Flowing {
            drawn: text.drawn,
            others: text.others,
            first,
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
