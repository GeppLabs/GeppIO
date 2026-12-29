//! Whose turn it is in a frame: what of a node is drawn for what is left ([`super::fill`]).

use std::collections::HashSet;

use geppio_plugin_api::view::kind::TextVariant;

use super::fill::{DRAW_COST, VIEW_COST};
use super::known::{Drew, Face, Text};
use super::{Pen, cost};
use crate::prepared::Piece;
use crate::words::Words;

/// What becomes of a node in the frame under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    Drawn,
    /// It is past the end of the view and drawn all the same, for the person is in it: with as little
    /// as that takes.
    Bare,
    /// It comes in a later frame.
    Waits,
    /// So does it, and its letters are drawn first: it has more new signs than a whole draw pays for.
    Letters,
    /// It is not drawn, and neither is what comes after it.
    Over,
}

/// The same of a text.
pub(super) enum Says {
    /// These words, and no more of it is to come.
    All(Words),
    /// These, and more of it in a later frame.
    First(Words),
    Waits,
    Over,
}

impl Pen<'_> {
    /// Whether `own`, which shows, is drawn, and takes what it costs. Of a `text` [`Pen::says`] tells.
    pub(super) fn turn(&mut self, own: &Piece) -> Turn {
        self.fill.comes_to(own);
        let price = cost::of(own, self);
        let again = price.again + std::mem::take(&mut self.part);
        if self.over || !self.fill.sees(again) {
            self.over = true;
            return if self.is_on_way(own) {
                Turn::Bare
            } else {
                Turn::Over
            };
        }
        let is_known = self.fill.known.has(own);
        let new = price.of_signs + if is_known { 0 } else { again };
        if new > 0 {
            let has = self.fill.turn();
            if !has.is_some_and(|has| has.pays(new)) && !self.is_on_way(own) {
                // Only its signs can be more than a whole draw has: the view ends before that.
                let is_too_much = has.is_some_and(|has| has.or_a_draw);
                let turn = if is_too_much {
                    Turn::Letters
                } else {
                    Turn::Waits
                };
                return self.leaves(own, price.again, turn);
            }
            self.fill.draws(new);
        }
        if is_known {
            self.fill.again(again);
        }
        self.fill.known.draws_node(own, again);
        let face = Face::On(own.kind());
        self.fill.known.learns(face, price.signs);
        Turn::Drawn
    }

    /// Leaves `own` for a later frame, with what is in it. Of that the view has to have room for as
    /// much as for `own`, which costs so much `again`.
    fn leaves(&mut self, own: &Piece, again: usize, turn: Turn) -> Turn {
        if !self.fill.leaves(own) {
            self.over = true;
            return Turn::Over;
        }
        let all = cost::whole_again(own, VIEW_COST, self);
        self.over |= !self.fill.sees(all.saturating_sub(again));
        turn
    }

    /// How much is drawn of the text `own`, which says these `words`, and takes what that costs.
    pub(super) fn says(
        &mut self,
        own: &Piece,
        mut words: Words,
        (variant, wrap): (TextVariant, bool),
    ) -> Says {
        self.fill.comes_to(own);
        let part = std::mem::take(&mut self.part);
        if self.over {
            return Says::Over;
        }
        let mut again = part + cost::again(&words, wrap);
        if !self.fill.sees(again) {
            // The view ends in it.
            let left = self.fill.ends().saturating_sub(part);
            words = cost::held_to(&words, wrap, left);
            again = part + cost::again(&words, wrap);
            (self.over, self.said_more) = (true, true);
        }
        let text = Text::of(&words, variant, wrap);
        let had = match self.fill.known.drew(&text) {
            Some(drew @ (Drew::Whole | Drew::Cut(_))) => {
                self.fill.again(again);
                self.fill.known.draws(text, drew, again);
                return Says::All(match drew {
                    Drew::Cut(end) => words.beginning(end, true),
                    _ => words,
                });
            }
            Some(Drew::UpTo(end)) => end,
            None => 0,
        };
        let has = self.fill.turn();
        let is_first = has.is_some_and(|has| has.or_a_draw);
        let (laying, face, base) = (text.laying(&words), text.face(), part + cost::TEXT);
        let mut far = None;
        for most in [has.map(|has| has.left), is_first.then_some(DRAW_COST)] {
            let Some(most) = most.and_then(|most| most.checked_sub(base)) else {
                continue;
            };
            let mut signs = HashSet::new();
            let knows = |sign: char| self.fill.known.knows(face, sign);
            let own = words.far(laying, most, knows, &mut signs);
            let is_whole = own.end == words.text().len();
            let gets_on = own.cost <= most && (is_whole || own.end > had || !signs.is_empty());
            far = Some((own, gets_on));
            if gets_on {
                self.fill.known.learns(face, signs);
                break;
            }
        }
        let end = match far {
            Some((far, true)) => {
                self.fill.draws(base + far.cost);
                // It has what was there also when its signs were forgotten since.
                far.end.max(had)
            }
            Some((far, false)) if is_first => {
                // A whole draw takes it no further: it ends there.
                self.fill.draws(base + far.cost);
                let end = far.end.max(had);
                self.fill.known.draws(text, Drew::Cut(end), again);
                return Says::All(words.beginning(end, true));
            }
            _ => had,
        };
        if end == words.text().len() {
            self.fill.known.draws(text, Drew::Whole, again);
            return Says::All(words);
        }
        let goes_on = self.fill.leaves(own);
        if !goes_on {
            // What is not even begun leaves the sign to its place.
            (self.over, self.said_more) = (true, end > 0);
        }
        if end == 0 {
            return if goes_on { Says::Waits } else { Says::Over };
        }
        let first = words.beginning(end, !goes_on);
        let again = part + cost::again(&first, wrap);
        if end == had {
            self.fill.again(again);
        }
        self.fill.known.draws(text, Drew::UpTo(end), again);
        if goes_on {
            #[cfg(test)]
            self.fill.begins();
            Says::First(first)
        } else {
            Says::All(first)
        }
    }
}
