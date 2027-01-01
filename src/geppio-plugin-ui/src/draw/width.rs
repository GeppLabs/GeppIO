//! What gets narrower in a row that has no room for all that is in it, and how far.
//!
//! A text gives way first, and so does what takes the room that the rest leaves: the beginning of a
//! text still says something, and the half of a button does not. What keeps its width gives way once
//! nothing else can. Each does so only down to its least, so nothing is drawn over what stands beside
//! it: what has no room even for that is cut where the area ends. What scrolls and an `empty` cut what
//! is in them at their own edge, so they have no least.

use geppio_plugin_api::view::Stack;
use gpui::{Axis, Pixels, Styled, px};

use super::controls::{BOX, TRACK};
use super::{Pen, placed};
use crate::flat::{Now, room_of};
use crate::look::{BADGE, CONTROL, FIELD_WIDTH, ICON, WIDEST, WRITTEN_WIDTH};
use crate::prepared::{Piece, What};

/// How much of the room that is missing a node takes on itself, for each pixel that it is wide, when
/// it gives way first; one that keeps its width takes 1. It is so much more that what keeps its width
/// loses less than a length can tell, and no letter of a label for it.
pub(super) const FIRST: f32 = 1e9;

/// What the space at the sides of a `select` and its arrow take.
const SELECT: f32 = 44.0;

/// How a node stands beside others in a row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Breadth {
    /// It gets narrower only when nothing else can.
    keeps: bool,
    /// It never gets narrower than this.
    least: Pixels,
}

impl Breadth {
    /// `element`, in a stack that goes `along`, as one that does not grow.
    pub(super) fn placed<E: Styled>(self, element: E, along: Axis) -> E {
        self.holds(placed(element, along, None, false), along)
    }

    /// `element`, which has its place in a stack that goes `along`, held to this.
    pub(super) fn holds<E: Styled>(self, element: E, along: Axis) -> E {
        match along {
            Axis::Vertical => element,
            Axis::Horizontal if self.keeps => element.min_w(self.least).flex_shrink(1.0),
            Axis::Horizontal => element.min_w(self.least),
        }
    }
}

/// Those of the nodes in a stack, one after the other.
#[derive(Clone, Copy)]
pub(super) struct Together {
    keep: bool,
    count: usize,
    /// Side by side, without what is between them, and the widest.
    sum: Pixels,
    most: Pixels,
}

impl Together {
    pub(super) const NONE: Together = Together {
        keep: true,
        count: 0,
        sum: px(0.0),
        most: px(0.0),
    };

    pub(super) fn and(self, own: Breadth) -> Together {
        Together {
            keep: self.keep && own.keeps,
            count: self.count + 1,
            sum: self.sum + own.least,
            most: self.most.max(own.least),
        }
    }

    /// That of `tabs`, whose open one has them under each other. It takes the room that the rest of its
    /// row leaves, but no less than they have: nothing cuts them where the `tabs` end.
    pub(super) fn in_tabs(self) -> Breadth {
        Breadth {
            keeps: false,
            least: self.most,
        }
    }

    /// That of a stack of them that goes `direction`: it keeps its width when all that is in it does.
    pub(super) fn stack(self, style: &Stack, direction: Axis, css: Pixels) -> Breadth {
        let gaps = css * style.gap.pixels() as f32 * self.count.saturating_sub(1) as f32;
        let inside = match direction {
            Axis::Horizontal if !style.wrap => self.sum + gaps,
            _ => self.most,
        };
        Breadth {
            keeps: self.keep,
            least: inside + css * style.padding.pixels() as f32 * 2.0,
        }
    }
}

/// That of `own`, which shows. Of a stack that is drawn, what is drawn in it says so
/// ([`super::stack::Children`]).
pub(super) fn of(own: &Piece, pen: &Pen<'_>) -> Breadth {
    let (keeps, least) = match own.what() {
        What::Column(style) => return of_stack(own, style, Axis::Vertical, pen),
        What::Row(style) => return of_stack(own, style, Axis::Horizontal, pen),
        What::Button { icon: None, .. }
        | What::Button {
            icon_only: true, ..
        }
        | What::Copy { .. } => (true, CONTROL),
        What::Button { .. } => (true, CONTROL + ICON + 6.0),
        What::Select(_) => (true, SELECT),
        What::Badge { .. } => (true, BADGE),
        What::Icon { .. } => (true, ICON),
        What::Divider => (true, 1.0),
        What::Toggle(_) => (is_short(own, pen), TRACK),
        What::Checkbox(_) => (is_short(own, pen), BOX),
        What::Segmented(_) => (is_short(own, pen), CONTROL),
        What::Tabs { .. } => return of_tabs(own, pen),
        What::TextField { .. } => (false, FIELD_WIDTH),
        What::Written { .. } => (false, WRITTEN_WIDTH),
        What::Text { .. }
        | What::Empty { .. }
        | What::Scroll
        | What::List { .. }
        | What::ListItem { .. }
        | What::Tab { .. } => (false, 0.0),
    };
    let least = pen.look.metrics.px(least);
    Breadth { keeps, least }
}

fn of_stack(own: &Piece, style: &Stack, direction: Axis, pen: &Pen<'_>) -> Breadth {
    inside(own, pen).stack(style, direction, pen.look.metrics.px(1.0))
}

fn of_tabs(own: &Piece, pen: &Pen<'_>) -> Breadth {
    let chosen = own.same().and_then(|same| pen.kept.chosen(same));
    let mut tabs = own.children().iter();
    let open = tabs.find(|tab| tab.key() == chosen && tab.is_shown(pen.values));
    open.map_or(Together::NONE, |tab| inside(tab, pen))
        .in_tabs()
}

/// Those of what is in `own` and there.
fn inside(own: &Piece, pen: &Pen<'_>) -> Together {
    let there = own.children().iter();
    let there = there.filter(|own| own.is_there(pen.values));
    there.fold(Together::NONE, |all, own| all.and(of(own, pen)))
}

/// Whether a switch, a checkbox or a `segmented` is taken to be no wider than a button can be. Its
/// texts have no such end by themselves: a longer one gives way as a text does.
fn is_short(own: &Piece, pen: &Pen<'_>) -> bool {
    // Which tab is open says nothing of these, and no text is in them.
    let now = Now {
        values: pen.values,
        chosen: &|_| None,
        text: &|_| None,
        copies: &|_| false,
    };
    room_of(own, now).1 <= WIDEST
}
