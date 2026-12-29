//! What an area drew in its last frame, which costs less to draw again, and the signs that it drew
//! since its letters look as they do.
//!
//! A text is the same one when its letters are and look the same, whatever its node is called and
//! whatever its color: what lays it out finds it again by that. Any other node is the same one when
//! its id is. What of a text was drawn is held by what draws it for as long as every frame shows it
//! ([`geppui::kept_text()`]), so one frame is all that there is to know, and after one without the area
//! nothing is.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use geppio_plugin_api::view::kind::{Kind, TextVariant};

use crate::prepared::{Piece, Prepared, What};
use crate::values::Values;
use crate::words::{Laying, Letters, Words};

/// The most signs that an area knows: one more, and it forgets them all. They are paid once more then,
/// and a control that has some of them waits for its turn again, with what is in it.
const SIGNS: usize = 16_384;

/// What letters look like: a sign that was drawn in one is new in another. Those of the controls of a
/// kind are one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Face {
    /// Of a `text`.
    Text(TextVariant),
    /// Of what is drawn on a node of this kind.
    On(Kind),
}

/// How a text is known again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Text {
    letters: Letters,
    variant: TextVariant,
    wrap: bool,
}

impl Text {
    pub(super) fn of(words: &Words, variant: TextVariant, wrap: bool) -> Text {
        Text {
            letters: words.letters().clone(),
            variant,
            wrap,
        }
    }

    pub(super) fn face(&self) -> Face {
        Face::Text(self.variant)
    }

    /// How its lines are laid out: what draws it lays out each once.
    pub(super) fn laying(&self, words: &Words) -> Laying {
        if self.wrap {
            Laying::Wraps
        } else {
            words.on_a_line()
        }
    }
}

/// How far a text was drawn, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drew {
    Whole,
    /// It goes on in the next frame.
    UpTo(usize),
    /// A whole draw takes it no further: it is cut there, and done.
    Cut(usize),
}

/// What the last frame, or the one under way, drew.
#[derive(Default)]
struct Frame {
    texts: HashMap<Text, Often>,
    /// The nodes that are no `text`, by their ids, each with what it costs again.
    nodes: HashMap<Arc<str>, (Kind, usize)>,
    /// What it costs to draw all of it again.
    again: usize,
}

/// A text that was drawn, at so many places.
struct Often {
    drew: Drew,
    again: usize,
    times: usize,
}

#[derive(Default)]
pub(crate) struct Known {
    last: Frame,
    now: Frame,
    signs: HashSet<(Face, char)>,
}

impl Known {
    /// Another frame begins.
    pub(super) fn begin(&mut self) {
        std::mem::swap(&mut self.last, &mut self.now);
        self.now.texts.clear();
        self.now.nodes.clear();
        self.now.again = 0;
    }

    /// The last frame did not have the area: nothing holds what it drew any more, but for its signs.
    pub(super) fn is_gone(&mut self) {
        (self.last, self.now) = <(Frame, Frame)>::default();
    }

    /// The letters look otherwise from now on: nothing is known of them.
    pub(super) fn forget(&mut self) {
        *self = Known::default();
    }

    /// What it costs to draw again all that the last frame drew.
    pub(super) fn all(&self) -> usize {
        self.last.again
    }

    /// What it costs to draw again what of that is in `tree` with these `values`, wherever it is. Past
    /// `most` it is not looked for.
    pub(super) fn still(&mut self, tree: &Prepared, values: &Values, most: usize) -> usize {
        let mut all = 0;
        for piece in tree.nodes().filter(|own| own.is_shown(values)) {
            if all >= most {
                break;
            }
            let What::Text {
                text,
                variant,
                wrap,
                ..
            } = piece.what()
            else {
                let own = self.last.nodes.get(piece.id());
                let own = own.filter(|(kind, _)| *kind == piece.kind());
                all += own.map_or(0, |(_, again)| *again);
                continue;
            };
            let Some(words) = text.now(values) else {
                continue;
            };
            let own = Text::of(words, *variant, *wrap);
            // The same text at more places than before is new there as far as this goes.
            if let Some(own) = self.last.texts.get_mut(&own)
                && let Some(left) = own.times.checked_sub(1)
            {
                own.times = left;
                all += own.again;
            }
        }
        all
    }

    /// How far a text was drawn, in the last frame or already in this one.
    pub(super) fn drew(&self, text: &Text) -> Option<Drew> {
        let own = self.now.texts.get(text);
        let own = own.or_else(|| self.last.texts.get(text));
        own.map(|own| own.drew)
    }

    /// The same of any other node.
    pub(super) fn has(&self, own: &Piece) -> bool {
        let of = |frame: &Frame| {
            frame
                .nodes
                .get(own.id())
                .is_some_and(|had| had.0 == own.kind())
        };
        of(&self.last) || of(&self.now)
    }

    /// This frame draws a text so far, which costs so much again.
    pub(super) fn draws(&mut self, text: Text, drew: Drew, again: usize) {
        self.now.again += again;
        let own = self.now.texts.entry(text).or_insert(Often {
            drew,
            again,
            times: 0,
        });
        (own.drew, own.again) = (drew, again);
        own.times += 1;
    }

    /// The same of any other node.
    pub(super) fn draws_node(&mut self, own: &Piece, again: usize) {
        self.now.again += again;
        let nodes = &mut self.now.nodes;
        nodes.insert(own.id().clone(), (own.kind(), again));
    }

    /// Whether a sign was drawn in this face.
    pub(super) fn knows(&self, face: Face, sign: char) -> bool {
        self.signs.contains(&(face, sign))
    }

    /// These signs are drawn in this face.
    pub(super) fn learns(&mut self, face: Face, signs: HashSet<char>) {
        if self.signs.len() + signs.len() > SIGNS {
            self.forgets_its_signs();
        }
        self.signs.extend(signs.into_iter().map(|own| (face, own)));
    }

    pub(super) fn forgets_its_signs(&mut self) {
        self.signs.clear();
    }
}

#[cfg(test)]
mod tests;
