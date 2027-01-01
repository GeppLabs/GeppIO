//! `richText` and `codeBlock`. The library draws their blocks: each is a part of what is laid flat
//! ([`super::flow`]), or all of them stand one under the other.
//!
//! **Each block is paid for by itself,** by what was worked out as it was read ([`crate::worth`]), and
//! is there whole or not at all: it waits for its turn as a control does. One that has more signs that
//! were not drawn yet than a whole draw pays for shows those first.

use std::sync::Arc;

use geppui::RichText;
use gpui::{
    App, Axis, Div, FontWeight, IntoElement, ParentElement, RenderOnce, Styled, Window, div,
    prelude::FluentBuilder, px,
};

use super::content::sees;
use super::fill::DRAW_COST;
use super::known::{Face, Size};
use super::turn::Turn;
use super::{Drawn, Pen, Shows, cost, ends, wide, width};
use crate::kept::Text;
use crate::prepared::{Piece, Same, What};
use crate::words::{AGAIN_COST, dear};

/// All of the text `own`, one block under the other.
pub(super) fn whole(own: &Arc<Piece>, along: Axis, pen: &mut Pen<'_>) -> Option<Drawn> {
    let text = pen.kept.text_of(own, pen.values)?;
    pen.fill.takes(pen.kept.blocks_given());
    // Past the end of the view only the part is drawn where the keyboard is.
    let held = pen.is_in(own);
    let css = pen.look.metrics.px(1.0);
    let mut blocks = Vec::new();
    for part in 0..text.drawn.count() {
        match block(own, (&text, part), pen) {
            Shows::This(drawn) => blocks.push(drawn.element),
            Shows::Waits => {
                let height = css * text.drawn.height(part, pen.width());
                blocks.push(div().flex_none().h(height).into_any_element());
            }
            Shows::Nothing if held.is_none_or(|held| held <= part) => break,
            Shows::Nothing => {}
        }
    }
    pen.text_ends(own, pen.over);
    let height = pen.beside.then(|| pen.kept.height(own.id(), px(0.0)));
    let least = height.as_ref().map_or(px(0.0), |height| height.get());
    let breadth = width::of(own, pen);
    let element = breadth
        .holds(wide(div(), along, None), along)
        .when_some(height, |el, height| el.on_children_prepainted(sees(height)))
        .child(div().w_full().flex().flex_col().children(blocks));
    Some(Drawn::whole(element, least).beside(breadth))
}

/// The view ends before `own`, and with that before every text in it.
pub(super) fn ends_before(own: &Piece, pen: &mut Pen<'_>) {
    if matches!(own.what(), What::Written { .. }) {
        pen.text_ends(own, true);
    }
    for child in own.children() {
        ends_before(child, pen);
    }
}

/// What is drawn of `part` of a text of the node `own`: whatever is left where the person is in it.
pub(super) fn block(own: &Piece, (text, part): (&Text, usize), pen: &mut Pen<'_>) -> Shows {
    match pen.turn_of(own, (text, part)) {
        Turn::Drawn | Turn::Bare => {
            text.drawn.set_tab_stop(!pen.aside);
            let block = Block(text.drawn.clone(), part);
            Shows::This(Drawn::whole(block, px(0.0)))
        }
        Turn::Letters => Shows::This(letters(text, part, pen)),
        Turn::Waits => Shows::Waits,
        Turn::Over => ends(pen),
    }
}

/// A block as the library draws it, once its place in the window is known.
#[derive(IntoElement)]
struct Block(RichText, usize);

impl RenderOnce for Block {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.0.render(self.1, window, cx)
    }
}

/// What a part of a text costs.
pub(super) struct Price {
    /// When it was drawn before.
    again: usize,
    /// Of what is for what is new, now, and so much of that for signs that were not drawn yet.
    new: usize,
    of_signs: usize,
}

impl Price {
    pub(super) fn both(&self) -> (usize, usize) {
        (self.again, self.new)
    }
}

/// What `part` of a text of the node `own` costs. The line that says that the text goes on is the same
/// one wherever it is, and no more than another drawn again.
pub(super) fn price(own: &Piece, (text, part): (&Text, usize), pen: &Pen<'_>) -> Price {
    let mut price = Price {
        again: cost::PART + cost::TEXT,
        new: 0,
        of_signs: 0,
    };
    let Some(passage) = text.passage(part) else {
        return price;
    };
    let (known, worth) = (&pen.fill.known, &passage.worth);
    price.again = worth.again;
    if !known.has_block(own, (text.nth, text.number(part)), passage) {
        let new = not_drawn(text, part, pen);
        price.of_signs = new.filter_map(|(_, sign)| dear(sign)).sum();
        price.new = worth.fresh + price.of_signs;
    }
    price
}

/// The signs of `part` that were not drawn yet.
fn not_drawn(text: &Text, part: usize, pen: &Pen<'_>) -> impl Iterator<Item = (Face, char)> {
    let signs = text.passage(part).map_or(&[][..], |own| &own.worth.signs);
    let signs = signs.iter().copied();
    signs.filter(|(face, sign)| !pen.fill.known.knows(*face, *sign))
}

impl Pen<'_> {
    /// The view `ends` in the text `own`, or before it, or it is there to its end: a control that
    /// copies all of it goes by that.
    pub(super) fn text_ends(&mut self, own: &Piece, ends: bool) {
        let same = own.same().filter(|_| self.in_view);
        let is_copied = |own: &&Same| self.tree.is_some_and(|tree| tree.is_copied(own));
        if let Some(same) = same.filter(is_copied) {
            self.kept.text_ends(same, ends);
        }
    }

    /// [`Pen::turn`] of a part of a written text.
    fn turn_of(&mut self, own: &Piece, (text, part): (&Text, usize)) -> Turn {
        let (number, holds) = (text.number(part), self.is_in(own) == Some(part));
        self.fill.comes_to_block(own, number);
        let price = price(own, (text, part), self);
        if self.over || !self.fill.sees(price.again) {
            self.over = true;
            return if holds { Turn::Bare } else { Turn::Over };
        }
        if price.new > 0 {
            let has = self.fill.turn();
            let is_first = has.is_some_and(|has| has.or_a_draw);
            let is_paid = has.is_some_and(|has| has.pays(price.new));
            // Without its signs no block is more than a whole draw, or it would never be there.
            if !(is_paid || holds || is_first && price.of_signs == 0) {
                if !self.fill.leaves_block(own, number) {
                    self.over = true;
                    return Turn::Over;
                }
                return if is_first { Turn::Letters } else { Turn::Waits };
            }
            self.fill.draws(price.new);
            let signs: Vec<_> = not_drawn(text, part, self).collect();
            self.fill.known.learns_these(signs);
        } else {
            self.fill.again(price.again);
        }
        if let Some(group) = text.read.group(number as usize) {
            let known = &mut self.fill.known;
            known.draws_block(own, (text.nth, number), group, price.again);
        }
        Turn::Drawn
    }
}

/// The place of `part` with those of its signs that were not drawn yet, as many as a whole draw pays
/// for. The next frame has the block, or more of them.
fn letters(text: &Text, part: usize, pen: &mut Pen<'_>) -> Drawn {
    let mut left = DRAW_COST;
    let new = not_drawn(text, part, pen).take_while(|(_, sign)| {
        let after = left.checked_sub(AGAIN_COST + dear(*sign).unwrap_or_default());
        left = after.unwrap_or(left);
        after.is_some()
    });
    let new: Vec<(Face, char)> = new.collect();
    let mut said: Vec<(Face, String)> = Vec::new();
    for (face, sign) in &new {
        match said.iter_mut().find(|(own, _)| own == face) {
            Some((_, signs)) => signs.push(*sign),
            None => said.push((*face, (*sign).into())),
        }
    }
    pen.fill.draws(DRAW_COST);
    pen.fill.known.learns_these(new);
    let height = text.drawn.height(part, pen.width());
    let said = said.into_iter();
    let said = said.map(|(face, signs)| in_the_face(face, pen).child(signs));
    let place = div().w_full().overflow_hidden();
    let place = place.h(pen.look.metrics.px(height)).children(said);
    Drawn::whole(place, px(0.0))
}

/// The place of letters that look so.
fn in_the_face(face: Face, pen: &Pen<'_>) -> Div {
    let Face::Written {
        size,
        strong,
        slant,
        mono,
    } = face
    else {
        return div();
    };
    let look = pen.look;
    div()
        .text_size(look.metrics.px(size.pixels()))
        .when(strong, |el| el.font_weight(FontWeight::BOLD))
        .when(slant, |el| el.italic())
        .when(mono, |el| el.font_family(look.mono.name.clone()))
}

impl Size {
    fn pixels(self) -> f32 {
        match self {
            Size::Text => 13.0,
            Size::Heading(1) => 17.0,
            Size::Heading(_) => 15.0,
            Size::Code => 12.0,
        }
    }
}
