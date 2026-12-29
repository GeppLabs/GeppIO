//! What stands where a node is to be until its turn comes: an empty place, as large as the node is
//! taken to be.

use std::collections::HashSet;

use geppio_plugin_api::view::NodeKey;
use geppio_plugin_api::view::kind::Kind;
use gpui::{Axis, Div, FontWeight, ParentElement, Pixels, SharedString, Styled, div};

use super::fill::DRAW_COST;
use super::known::Face;
use super::width::{self, Breadth};
use super::{Drawn, Pen, cost, placed, stack};
use crate::flat::{Now, room_of};
use crate::prepared::{Piece, Same, What};
use crate::words::{Laying, far};

/// The place of `own` in a stack that goes `along`.
pub(super) fn empty(own: &Piece, along: Axis, pen: &Pen<'_>) -> Drawn {
    let room = Room::of(own, pen);
    room.drawn(room.element(own, along))
}

/// The same with letters in it, for a node whose texts have more signs that were not drawn yet than a
/// whole draw pays for: as many of them as it does. The next frame has the node, or more of them.
pub(super) fn letters(own: &Piece, along: Axis, pen: &mut Pen<'_>) -> Drawn {
    let face = Face::On(own.kind());
    let (mut left, mut signs, mut said) = (DRAW_COST, HashSet::new(), Vec::new());
    let (_, texts) = cost::with_texts(own, pen);
    for (text, _) in &texts {
        let (text, knows) = (text.text(), |sign| pen.fill.known.knows(face, sign));
        let paid = far(text, (Laying::Once, false), left, knows, &mut signs);
        if paid.of_signs > 0 {
            left = left.saturating_sub(paid.cost);
            said.push(SharedString::from(text[..paid.end].to_owned()));
        }
    }
    drop(texts);
    pen.fill.draws(DRAW_COST);
    pen.fill.known.learns(face, signs);
    let room = Room::of(own, pen);
    let weight = if own.kind() == Kind::Button {
        FontWeight::MEDIUM
    } else {
        FontWeight::NORMAL
    };
    let element = room.element(own, along).overflow_hidden();
    room.drawn(element.font_weight(weight).children(said))
}

/// The room that a node is taken to need.
pub(super) struct Room {
    pub(super) height: Pixels,
    pub(super) width: Pixels,
    /// Whether it gives way, as something in it scrolls, and down to which height.
    yields: bool,
    least: Pixels,
    /// It stands beside others as the node will.
    breadth: Breadth,
}

impl Room {
    pub(super) fn of(own: &Piece, pen: &Pen<'_>) -> Room {
        let chosen = |same: &Same| -> Option<NodeKey> { pen.kept.chosen(same).cloned() };
        let now = Now {
            values: pen.values,
            chosen: &chosen,
        };
        let (height, width) = room_of(own, now);
        let css = pen.look.metrics.px(1.0);
        let height = css * height.at(pen.width());
        let yields = scrolls(own, pen);
        let least = if yields {
            stack::least_of(height, pen)
        } else {
            height
        };
        Room {
            height,
            width: css * width,
            yields,
            least,
            breadth: width::of(own, pen),
        }
    }

    fn element(&self, own: &Piece, along: Axis) -> Div {
        let grows = matches!(own.what(), What::Column(own) | What::Row(own) if own.grow);
        let element = placed(div(), along, self.yields.then_some(self.least), grows);
        let element = self.breadth.holds(element, along);
        element.h(self.height).w(self.width)
    }

    fn drawn(&self, element: Div) -> Drawn {
        Drawn {
            yields: self.yields,
            ..Drawn::whole(element, self.least).beside(self.breadth)
        }
    }
}

/// Whether something in `own`, or itself, scrolls and shows.
fn scrolls(own: &Piece, pen: &Pen<'_>) -> bool {
    let own_kind = matches!(own.kind(), Kind::Scroll | Kind::List);
    own.is_shown(pen.values) && (own_kind || own.children().iter().any(|own| scrolls(own, pen)))
}
