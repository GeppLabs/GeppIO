//! What a frame of an area may cost, and how a view that is more than that is there after some
//! frames.
//!
//! **A frame.** What the one before drew is drawn again. What is new has what that leaves of
//! [`DRAW_COST`], [`NEW_COST`] at the least, from the top down, and what has nothing left is an empty
//! place until its turn comes in a later frame. The view itself ends at [`VIEW_COST`], counted for
//! what is there already and for what is still to come: the ellipsis stands there, and does not move
//! while the view fills.
//!
//! **The worst frame.** The first new thing may take a whole [`DRAW_COST`] besides what is drawn
//! again, so a frame costs that and [`VIEW_COST`] at the most, and [`TAKE_COST`] for each node where
//! it takes another tree or other values.
//!
//! **It ends.** In one fill all that is known in view is drawn again, and each frame adds to it: the
//! first new thing has a whole draw where it would go no further with what is left, and a text that goes
//! no further with that, and has no sign in it that was not drawn, is done. A frame that left nothing
//! asks for no other. Whatever a plugin made, [`FRAMES`] of them without a change are the most.
//!
//! **An area that comes back** on screen begins again: the lines of its texts were held for as long as
//! each frame had them, and are gone. The signs that it drew are not.
//!
//! **Past the edges** of the view, where assistive technology reads on, something new comes only
//! when nothing in view waits, and as much in a frame as that has for it.

use std::sync::Arc;

use gpui::{App, Pixels, SharedString, Window};

use super::known::Known;
use super::order::{Order, Within};
use crate::look::Look;
use crate::prepared::{Piece, Prepared};
use crate::values::Values;

/// The most that a frame costs, but for one that a single thing takes whole: about 6 milliseconds on
/// the computer that the numbers were measured on. The measure has the middle and the longest draw of
/// trees of each kind (Issue #47).
pub(crate) const DRAW_COST: usize = 28_000;
/// The most that what is in view costs to draw again.
pub(crate) const VIEW_COST: usize = 24_000;
/// What a frame has for what is new at least.
pub(crate) const NEW_COST: usize = 4_000;
/// What another tree, or other values, cost for each node of the tree.
pub(crate) const TAKE_COST: usize = 2;

/// The most frames, one after the other, that go on without a change.
pub(crate) const FRAMES: u16 = 400;
/// The most frames that the next tree waits while the one that is there fills the view.
pub(crate) const PATIENCE: u16 = 30;

/// What the letters of an area go by: in another one all of them are new.
#[derive(Clone, PartialEq)]
pub(crate) struct Looks {
    /// How large a CSS pixel is, and how many pixels of the screen one of the window is.
    css: Pixels,
    scale: f32,
    fonts: [SharedString; 2],
}

impl Looks {
    pub(crate) fn of(look: &Look, window: &Window, cx: &App) -> Looks {
        Looks {
            css: look.metrics.px(1.0),
            scale: window.scale_factor(),
            fonts: [geppui::fonts(cx).ui.name.clone(), look.mono.name.clone()],
        }
    }
}

/// Why another tree, or other values, are there from a frame on.
#[derive(Clone, Copy)]
pub(crate) enum Taken<'a> {
    /// None are.
    No,
    /// The one before was there whole, or nobody was to wait for it.
    Now(&'a Prepared, &'a Values),
    /// They waited long enough: the fill goes on where it was.
    AtLast(&'a Prepared, &'a Values),
}

/// What an area has for the frame under way, and what the ones before left for it.
#[derive(Default)]
pub(crate) struct Fill {
    pub(super) known: Known,
    looks: Option<Looks>,
    /// So many frames before it, one after the other, left something, and nothing changed since.
    frames: u16,
    /// So many frames since another tree or other values were taken.
    since: u16,
    frame: Frame,
}

#[derive(Default)]
struct Frame {
    /// What the view may still cost to draw again.
    view: usize,
    /// What the frame has for what the last one drew, and did not draw again yet.
    known: usize,
    /// What is left for what is new.
    new: usize,
    /// Whether something new was drawn.
    began: bool,
    /// Something new was more than was left: what comes after it waits too.
    shut: bool,
    /// What asked for what is drawn now.
    within: Within,
    /// From where on something new has its turn; none once the frame came to that.
    from: Option<Order>,
    /// The last frame went from somewhere on too.
    went_from: bool,
    /// The first node after that which waits, and whether one before it does.
    waits: Option<(Arc<str>, Order)>,
    waits_before: bool,
    past: Past,
    #[cfg(test)]
    told: Told,
}

/// What a frame did, for a test.
#[cfg(test)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Told {
    /// What it spent on what is new, and on what is drawn again.
    pub(crate) new: usize,
    pub(crate) again: usize,
    /// The nodes that it left an empty place for, and the texts that it drew the beginning of.
    pub(crate) empty: Vec<String>,
    pub(crate) begun: Vec<String>,
}

/// What is out of view.
#[derive(Clone, Copy, Default)]
struct Past {
    /// Whether it is what is drawn now.
    is_drawn: bool,
    /// What it may cost to draw again: what the view left of its own in the last frame, for the rows of
    /// lists are drawn after it.
    left: usize,
    /// What it did cost.
    spent: usize,
    /// Whether something new may come.
    is_open: bool,
    /// Something new came, so what found too little after it may come in the next frame.
    got_on: bool,
    /// Something did not come only because it may not yet.
    waits: bool,
}

/// What something new has.
#[derive(Clone, Copy)]
pub(super) struct Has {
    pub(super) left: usize,
    /// Whether it may have a whole draw instead: nothing new was drawn before it.
    pub(super) or_a_draw: bool,
}

impl Has {
    /// Whether it may cost so much.
    pub(super) fn pays(self, cost: usize) -> bool {
        cost <= self.left || self.or_a_draw && cost <= DRAW_COST
    }
}

impl Fill {
    /// Another frame begins, with letters of these `looks`, and with another tree or other values or
    /// not.
    pub(crate) fn begin(&mut self, looks: Looks, taken: Taken<'_>) {
        let last = std::mem::take(&mut self.frame);
        self.known.begin();
        let same = self.looks.as_ref() == Some(&looks);
        if !same {
            self.looks = Some(looks);
            self.known.forget();
        }
        let tree = match taken {
            Taken::No => None,
            Taken::Now(tree, values) | Taken::AtLast(tree, values) => Some((tree, values)),
        };
        self.frames = match (same && tree.is_none(), last.asks()) {
            (false, _) => 0,
            (true, true) => self.frames.saturating_add(1),
            // Past the most of them it stays so until something changes.
            (true, false) if self.frames < FRAMES => 0,
            (true, false) => self.frames,
        };
        // A frame that did not come to where it was to go from had no turn for anything.
        let had_turns = u16::from(last.from.is_none());
        self.since = tree.map_or(self.since.saturating_add(had_turns), |_| 0);
        let (known, taking) = match tree {
            Some((tree, values)) => {
                let known = self.known.still(tree, values, VIEW_COST);
                (known, TAKE_COST * tree.nodes().len())
            }
            None => (self.known.all(), 0),
        };
        let goes_on = match taken {
            Taken::No => last.went_from,
            Taken::Now(..) => false,
            Taken::AtLast(..) => true,
        };
        // A tree that does not have that node goes from its top.
        let from = last.waits.as_ref().filter(|_| goes_on);
        let from = from.and_then(|(id, at)| match tree {
            Some((tree, _)) => {
                let own = tree.nodes().find(|own| own.id() == id)?;
                Some(at.moved_to(Order::of(tree, own)))
            }
            None => Some(*at),
        });
        self.frame = Frame {
            view: VIEW_COST,
            known,
            new: DRAW_COST.saturating_sub(known + taking).max(NEW_COST),
            went_from: from.is_some(),
            from,
            past: Past {
                left: last.view,
                is_open: !last.in_view_waits() && tree.is_none(),
                ..Past::default()
            },
            ..Frame::default()
        };
    }

    /// The area was not in the last frame, and all of it waits for its turn.
    pub(crate) fn comes_back(&mut self) {
        self.known.is_gone();
        (self.frames, self.since) = (0, 0);
        self.frame = Frame {
            waits_before: true,
            ..Frame::default()
        };
    }

    /// What is in view changed: its place, or where it is scrolled to. It fills from the top.
    pub(crate) fn moved(&mut self) {
        self.frames = 0;
        self.frame.past.is_open = false;
        (self.frame.from, self.frame.went_from) = (None, false);
    }

    /// What is drawn from here on was asked for by what this is within.
    pub(crate) fn goes_into(&mut self, within: Within) {
        self.frame.within = within;
    }

    /// The frame comes to `own`, new or not: from the node that it goes from on, or from the first one
    /// after it where that one does not show any more, something new has its turn.
    pub(super) fn comes_to(&mut self, own: &Piece) {
        self.comes_to_block(own, 0);
    }

    /// The same of the block of this number in the written text `own`.
    pub(super) fn comes_to_block(&mut self, own: &Piece, number: u64) {
        let frame = &mut self.frame;
        if !frame.past.is_drawn {
            let at = Order::at(frame.within, own).block(number);
            frame.from.take_if(|from| at >= *from);
        }
    }

    /// So many blocks of written texts were given to the library in this frame: that is taken from what
    /// is new, but for what a frame has for it at least.
    pub(super) fn takes(&mut self, blocks: usize) {
        let left = self.frame.new.saturating_sub(TAKE_COST * blocks);
        self.frame.new = left.max(NEW_COST.min(self.frame.new));
    }

    /// Whether something in view waits for a later frame.
    pub(crate) fn waits(&self) -> bool {
        self.frame.in_view_waits()
    }

    /// Whether another frame is to come.
    pub(crate) fn asks(&self) -> bool {
        self.frame.asks() && self.frames < FRAMES
    }

    /// Whether the next tree waited long enough.
    pub(crate) fn is_long(&self) -> bool {
        self.since >= PATIENCE
    }

    /// Whether something in view that costs so much again has room in it. Past it nothing has.
    pub(super) fn sees(&mut self, again: usize) -> bool {
        if self.frame.past.is_drawn {
            return true;
        }
        let left = self.frame.view.checked_sub(again);
        self.frame.view = left.unwrap_or(self.frame.view);
        left.is_some()
    }

    /// What is left of the view, for the text that it ends in.
    pub(super) fn ends(&mut self) -> usize {
        std::mem::take(&mut self.frame.view)
    }

    /// Something known is drawn again. What was not counted for it before the frame is taken from what
    /// is new.
    pub(super) fn again(&mut self, cost: usize) {
        let own = &mut self.frame;
        #[cfg(test)]
        {
            own.told.again += cost;
        }
        let more = cost.saturating_sub(own.known);
        own.known = own.known.saturating_sub(cost);
        own.new = own.new.saturating_sub(more);
    }

    /// What there is for something new; none when its turn is in a later frame.
    pub(super) fn turn(&self) -> Option<Has> {
        let own = &self.frame;
        if !own.past.is_drawn && (own.from.is_some() || own.shut) {
            return None;
        }
        Some(Has {
            left: own.new,
            or_a_draw: !own.began && !own.past.is_drawn,
        })
    }

    /// Something new is drawn for so much.
    pub(super) fn draws(&mut self, cost: usize) {
        #[cfg(test)]
        {
            self.frame.told.new += cost;
        }
        self.frame.began = true;
        self.frame.new = self.frame.new.saturating_sub(cost);
    }

    /// Leaves something of `node` for a later frame; not after so many frames that nothing is left for
    /// later any more.
    pub(super) fn leaves(&mut self, node: &Piece) -> bool {
        self.leaves_block(node, 0)
    }

    /// The same of the block of this number in the written text `node`.
    pub(super) fn leaves_block(&mut self, node: &Piece, number: u64) -> bool {
        if self.frames >= FRAMES {
            return false;
        }
        let own = &mut self.frame;
        #[cfg(test)]
        own.told.empty.push(node.id().to_string());
        if own.past.is_drawn {
            return true;
        }
        if own.from.is_some() {
            own.waits_before = true;
        } else {
            own.shut = true;
            let at = Order::at(own.within, node).block(number);
            own.waits.get_or_insert_with(|| (node.id().clone(), at));
        }
        true
    }

    /// Whether something out of view is drawn, which costs so much again, and so much of what is for
    /// what is new.
    pub(super) fn is_paid_past(&mut self, again: usize, new: usize) -> bool {
        let past = &mut self.frame.past;
        if new > 0 && !past.is_open {
            past.waits = true;
            return false;
        }
        let (has_room, is_paid) = (again <= past.left, new <= self.frame.new);
        past.waits |= has_room && !is_paid && past.got_on;
        past.got_on |= has_room && is_paid && new > 0;
        has_room && is_paid
    }

    /// What is drawn from here on is out of view, or in it again.
    pub(super) fn goes_past(&mut self, is_past: bool) {
        self.frame.past.is_drawn = is_past;
    }

    /// Something out of view was drawn, which costs so much again.
    pub(super) fn drew_past(&mut self, again: usize) {
        let past = &mut self.frame.past;
        past.left = past.left.saturating_sub(again);
        past.spent += again;
    }

    /// What was left for a later frame last is a text with its beginning there.
    #[cfg(test)]
    pub(super) fn begins(&mut self) {
        let told = &mut self.frame.told;
        told.begun.extend(told.empty.pop());
    }

    /// The signs that it drew are too many.
    #[cfg(test)]
    pub(crate) fn forgets_its_signs(&mut self) {
        self.known.forgets_its_signs();
    }

    /// What the frame did.
    #[cfg(test)]
    pub(crate) fn told(&self) -> &Told {
        &self.frame.told
    }

    /// What of the frame's budget is left for what is new.
    pub(super) fn left(&self) -> usize {
        self.frame.new
    }
}

impl Frame {
    fn in_view_waits(&self) -> bool {
        self.waits.is_some() || self.waits_before
    }

    /// Whether something waits, or what is out of view had more than the view leaves now.
    fn asks(&self) -> bool {
        self.in_view_waits() || self.past.waits || self.past.spent > self.view
    }
}

#[cfg(test)]
mod tests;
