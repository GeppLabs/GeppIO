//! What it costs to draw a block of a written text, in the unit of [`crate::draw::cost`]. It is worked
//! out as the block is read, off the interface's thread, so that a frame looks at no letter for it.

use std::collections::HashSet;

use geppui::editor::words::turns;
use geppui::rich_text::{Block, BlockKind, Look};

use crate::draw::cost::{self, again_of};
use crate::draw::{Face, Size};
use crate::words::{Laying, dear, far, wide};

/// What a block costs, and about how large it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Worth {
    /// When the frame before drew it.
    pub(crate) again: usize,
    /// When none did, but for its signs that were not drawn yet either: each costs [`dear`] more.
    pub(crate) fresh: usize,
    /// Those of its signs that may cost that, each once for each face that it has here.
    pub(crate) signs: Box<[(Face, char)]>,
    /// The lines that it was written in, and how wide they are together, in hundredths of the size of
    /// its letters.
    pub(crate) lines: usize,
    pub(crate) wide: u32,
}

impl Worth {
    pub(crate) fn of(block: &Block) -> Worth {
        let text = &*block.text;
        let lines = 1 + text.bytes().filter(|own| *own == b'\n').count();
        let mut around = cost::PART + block.inside.len() * cost::LEVEL;
        let laying = match block.kind {
            BlockKind::Rule => {
                let again = around + cost::DIVIDER;
                return Worth {
                    again,
                    fresh: again,
                    signs: Box::default(),
                    lines,
                    wide: 0,
                };
            }
            BlockKind::Code(_) | BlockKind::Table => Laying::Once,
            BlockKind::Paragraph | BlockKind::Heading(_) => Laying::Wraps,
        };
        if matches!(block.kind, BlockKind::Code(_)) && block.goes_on.is_none() {
            around += cost::OF_CODE;
        }
        let laying = (laying, text.contains(turns));
        let new = far(text, laying, usize::MAX, |_| true, &mut HashSet::new());
        let units = text.encode_utf16().count() + 1 - lines;
        Worth {
            again: around + again_of(lines, units),
            fresh: around + cost::TEXT + new.cost,
            signs: signs_of(block),
            lines,
            wide: text.chars().map(wide).sum(),
        }
    }
}

/// The dear signs of `block`, each once for each face, in the order in which they come.
fn signs_of(block: &Block) -> Box<[(Face, char)]> {
    let mut spans = block.spans.iter().peekable();
    let (mut known, mut signs) = (HashSet::new(), Vec::new());
    for (at, sign) in block.text.char_indices() {
        while spans.next_if(|own| own.range.end <= at).is_some() {}
        if dear(sign).is_some() {
            let look = spans.peek().filter(|own| own.range.start <= at);
            let look = look.map_or_else(Look::default, |own| own.look);
            let own = (face(&block.kind, look), sign);
            signs.extend(known.insert(own).then_some(own));
        }
    }
    signs.into()
}

/// The face of the letters of a block of this kind where they look so.
fn face(kind: &BlockKind, look: Look) -> Face {
    let (size, heading, code) = match kind {
        BlockKind::Heading(level @ (1 | 2)) => (Size::Heading(*level), true, false),
        BlockKind::Heading(_) => (Size::Text, true, false),
        BlockKind::Code(_) | BlockKind::Table => (Size::Code, false, true),
        BlockKind::Paragraph | BlockKind::Rule => (Size::Text, false, false),
    };
    Face::Written {
        size,
        strong: look.strong || heading,
        slant: look.emphasis,
        mono: look.code || code,
    }
}

#[cfg(test)]
mod tests;
