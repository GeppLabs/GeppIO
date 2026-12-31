//! A text as an area draws and announces it, worked out once, off the interface's thread. It is
//! counted twice: by how much there is of it, which is what a tree and its fields hold, and by what
//! it costs to draw, which goes by where it is and by the signs that were drawn before.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use geppio_plugin_api::text::{combining, invisible};
use geppio_plugin_api::view::{Data, Lines, LongText, drawable, filled};
use geppui::editor::words::turns;

/// What a line counts for besides its UTF-16 units: a text of line feeds alone would otherwise be
/// next to nothing.
pub(crate) const LINE_SIZE: usize = 16;

/// What it costs to draw a line, and each letter in it but those of the Latin script and its
/// neighbours, which are the unit.
pub(crate) const LINE_COST: usize = 70;
/// A letter of a script that is written from the right.
pub(crate) const LETTER_COST: usize = 4;
/// One of the alphabets of the south of Asia and others whose letters change with those beside
/// them.
pub(crate) const CLUSTER_COST: usize = 28;
/// A sign of the east of Asia or a symbol: there are thousands of them, and this is the cost of one
/// that was not drawn yet. The letters of an alphabet are few, so they are counted as drawn.
pub(crate) const SIGN_COST: usize = 600;
/// The same of an emoji, which has colors.
pub(crate) const EMOJI_COST: usize = 900;
/// What a letter or a sign costs at most once it was drawn, and to shape it once more.
pub(crate) const AGAIN_COST: usize = 40;

/// At how many widths a stack tries a text that goes on in other lines.
pub(crate) const WIDTHS: usize = 2;
/// What a text that goes on in other lines costs besides, and half as much again for each letter:
/// the stacks that it is in try it at several widths.
pub(crate) const WRAP: usize = 40;

/// The most that a place of one line shows of a text, in UTF-16 units: the option of a menu, a
/// title, a tooltip. Nobody sees more of it.
pub(crate) const IN_A_LINE: usize = 256;

/// The last character of a text that was cut, as the contract cuts one.
pub(crate) const CUT: char = '\u{2026}';
/// The same alone: it stands for all that is not shown.
pub(crate) const MORE: &str = "\u{2026}";
/// What the contract puts around each line of an argument, so that its direction is its own.
const OPEN: char = '\u{2068}';
const CLOSE: char = '\u{2069}';
/// What it puts after that: a letter that nobody sees, which counts for nothing.
const AFTER: char = '\u{200e}';

/// A text ready to be drawn: as the contract says it is ([`drawable`], [`filled`]), with how much
/// there is of it, what it costs to draw and whether there is anything to see in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Words {
    letters: Letters,
    size: usize,
    lines: u32,
    /// How many of its units its lines show where each is cut at its end.
    cut: usize,
    /// How wide its lines are together, about, in hundredths of the size of the letters.
    wide: u32,
    seen: bool,
    /// Whether a letter in it is written from the right.
    turns: bool,
    /// What a place of one line shows of it, when that is less than all: cut once, by the thread
    /// that worked the text out, however many draws show it.
    line: Option<Arc<Words>>,
}

/// The letters of a text, to find the same ones by: another text that has them is the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Letters {
    /// Worked out with the text, so that looking for a long one is no more work than for a short one.
    number: u64,
    text: Arc<str>,
}

impl Hash for Letters {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.number);
    }
}

impl From<String> for Letters {
    fn from(text: String) -> Letters {
        let mut number = DefaultHasher::new();
        text.hash(&mut number);
        Letters {
            number: number.finish(),
            text: text.into(),
        }
    }
}

/// How the lines of a text are laid out where it is, for what that costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Laying {
    /// Each once: what is cut of it is cut where it is laid out.
    Once,
    /// What fits of a line that has less room than it needs is shaped once more, with the ellipsis.
    /// Whether it does comes out of the layout, after the price: so it pays for that, also when it
    /// does.
    Cut,
    /// They go on in other lines, and the stacks that it is in try it at several widths.
    Wraps,
}

/// How far a text is paid for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Far {
    /// So many bytes of it.
    pub(crate) end: usize,
    /// What they cost.
    pub(crate) cost: usize,
    /// So much of that is for signs that were not drawn yet: once they are, they cost as much less.
    pub(crate) of_signs: usize,
}

impl Words {
    /// What a person or a program wrote.
    pub(crate) fn data(data: &Data, lines: Lines) -> Words {
        Words::of(data.drawn(lines))
    }

    /// The same of a text that a program set, however long it is.
    pub(crate) fn set(text: &LongText, lines: Lines) -> Words {
        Words::of(text.drawn(lines))
    }

    /// The text of a table, with `args` in its places.
    pub(crate) fn filled(text: &str, args: &[Data], lines: Lines) -> Words {
        Words::of(if args.is_empty() {
            drawable(text, lines)
        } else {
            filled(text, args, lines)
        })
    }

    fn of(text: String) -> Words {
        let seen = text.chars().any(visible);
        Words::counted(text, seen)
    }

    fn counted(text: String, seen: bool) -> Words {
        let mut own = Words::of_one_draw(text, seen);
        if own.size > LINE_SIZE + IN_A_LINE {
            let line = own.part(LINE_SIZE + IN_A_LINE);
            own.line = Some(Arc::new(Words::of_one_draw(line, seen)));
        }
        own
    }

    /// The same, for a text that no place shows a part of.
    fn of_one_draw(text: String, seen: bool) -> Words {
        Words {
            size: size_of(&text),
            lines: 1 + text.chars().filter(|own| *own == '\n').count() as u32,
            cut: text.split('\n').map(in_a_line).sum(),
            wide: text.chars().map(wide).sum(),
            seen,
            turns: text.contains(turns),
            letters: text.into(),
            line: None,
        }
    }

    /// The text.
    pub(crate) fn text(&self) -> &Arc<str> {
        &self.letters.text
    }

    /// The same, to find it by.
    pub(crate) fn letters(&self) -> &Letters {
        &self.letters
    }

    /// How much there is of it: its UTF-16 units, and [`LINE_SIZE`] for each of its lines.
    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// How many UTF-16 units there are to draw of it: all of them where a line `wraps`, and of each no
    /// more than [`IN_A_LINE`] where it is cut at its end.
    pub(crate) fn drawn(&self, wraps: bool) -> usize {
        if wraps {
            self.size - LINE_SIZE * self.lines()
        } else {
            self.cut
        }
    }

    /// How many lines it has where none goes on in another.
    pub(crate) fn lines(&self) -> usize {
        self.lines as usize
    }

    /// How wide its lines are together, about, in letters of this size: what is drawn tells.
    pub(crate) fn wide(&self, size: f32) -> f32 {
        self.wide as f32 * size / 100.0
    }

    /// What a place of one line shows of it ([`IN_A_LINE`]).
    pub(crate) fn in_a_line(&self) -> &Words {
        self.line.as_deref().unwrap_or(self)
    }

    /// How its lines are laid out in a place of one line each that lays out each once: one that is
    /// written from the right is cut by laying it out again.
    pub(crate) fn on_a_line(&self) -> Laying {
        if self.turns {
            Laying::Cut
        } else {
            Laying::Once
        }
    }

    /// As far as `most` pays for drawing it where it is laid out so ([`far`]).
    pub(crate) fn far(
        &self,
        laying: Laying,
        most: usize,
        known: impl Fn(char) -> bool,
        signs: &mut HashSet<char>,
    ) -> Far {
        far(&self.letters.text, (laying, self.turns), most, known, signs)
    }

    /// Whether it has anything to see. A name that has nothing is not one: what it would name is
    /// announced by its kind.
    pub(crate) fn seen(&self) -> bool {
        self.seen
    }

    /// The first `end` bytes of them, a place between two characters: cut as every text that is too
    /// long, or without a sign of it.
    pub(crate) fn beginning(&self, end: usize, sign: bool) -> Words {
        let text = &self.letters.text[..end];
        let mark = text.chars().rev().find(|own| [OPEN, CLOSE].contains(own));
        let inside = mark == Some(OPEN);
        let mut own = String::with_capacity(end + CUT.len_utf8() + CLOSE.len_utf8());
        own.push_str(text);
        own.extend(sign.then_some(CUT));
        own.extend(inside.then_some(CLOSE));
        Words::of_one_draw(own, self.seen)
    }

    /// These, if they are no more than `most` ([`Words::size`]); if not, that much of them, cut the
    /// same way.
    pub(crate) fn held_to(self, most: usize) -> Words {
        if self.size <= most {
            return self;
        }
        Words::counted(self.part(most), self.seen)
    }

    /// These in a place that shows no more than `units` of them, fewer than [`IN_A_LINE`].
    pub(crate) fn within(&self, units: usize) -> Words {
        self.in_a_line().clone().held_to(LINE_SIZE + units)
    }

    /// As much of them as `most` has room for ([`Words::size`]), with the ellipsis.
    fn part(&self, most: usize) -> String {
        let (mut spent, mut end) = (LINE_SIZE + size(CUT), 0);
        for (at, character) in self.letters.text.char_indices() {
            spent += size(character);
            if spent > most {
                break;
            }
            end = at + character.len_utf8();
        }
        self.beginning(end, true).letters.text.as_ref().to_owned()
    }
}

impl Default for Words {
    /// A text with nothing in it.
    fn default() -> Words {
        Words::of(String::new())
    }
}

/// How much `text` is, whatever it holds ([`Words::size`]).
pub(crate) fn size_of(text: &str) -> usize {
    LINE_SIZE + text.chars().map(size).sum::<usize>()
}

/// How many units a place of one line shows of `line`, which is one.
fn in_a_line(line: &str) -> usize {
    (size_of(line) - LINE_SIZE).min(IN_A_LINE)
}

/// About what `text` costs to draw, whatever it holds, when none of its signs was drawn yet.
pub(crate) fn cost_of(text: &str) -> usize {
    LINE_COST + text.chars().map(cost).sum::<usize>()
}

/// As far as `most` pays for drawing `text` where it is laid out so and a letter in it is written from
/// the right or not. The signs that were not drawn yet, neither by what is `known` nor in `signs`,
/// go into `signs`.
pub(crate) fn far(
    text: &str,
    (laying, turns): (Laying, bool),
    most: usize,
    known: impl Fn(char) -> bool,
    signs: &mut HashSet<char>,
) -> Far {
    // A line that is written from the right is cut first and shaped line by line then, at each of the
    // widths. Of any other one the line that was shaped is only cut.
    let again = match laying {
        Laying::Once => 0,
        Laying::Cut => 1,
        Laying::Wraps => WIDTHS * usize::from(turns),
    };
    let a_line = LINE_COST * (1 + again);
    let mut own = Far {
        cost: a_line + if laying == Laying::Wraps { WRAP } else { 0 },
        ..Far::default()
    };
    let mut in_the_line = 0;
    for (nth, (at, character)) in text.char_indices().enumerate() {
        let full = cost(character);
        let is_new = full >= SIGN_COST && !known(character) && !signs.contains(&character);
        // Every second letter costs one more for those widths.
        let tried = usize::from(laying == Laying::Wraps && nth % 2 == 1);
        let price = if character == '\n' {
            in_the_line = 0;
            a_line
        } else {
            in_the_line += 1;
            let (shaped, is_cut) = (full.min(AGAIN_COST), in_the_line > IN_A_LINE);
            let once_more = if laying == Laying::Cut && is_cut {
                0
            } else {
                again * shaped
            };
            once_more + if is_new { full } else { shaped }
        };
        let next = own.cost + price + tried;
        if next > most {
            break;
        }
        (own.cost, own.end) = (next, at + character.len_utf8());
        if is_new {
            own.of_signs += full - AGAIN_COST;
            signs.insert(character);
        }
    }
    own
}

/// What a sign costs more than it does later when it was not drawn yet, for one of those of which there
/// are thousands; none for any other character.
pub(crate) fn dear(character: char) -> Option<usize> {
    let full = cost(character);
    (full >= SIGN_COST).then(|| full - AGAIN_COST)
}

/// What a character counts for; a line feed starts another line.
pub(crate) fn size(character: char) -> usize {
    match character {
        '\n' => LINE_SIZE,
        AFTER => 0,
        _ => character.len_utf16(),
    }
}

/// What a character costs to draw, by the script that it is of.
fn cost(character: char) -> usize {
    match character {
        '\n' => LINE_COST,
        AFTER => 0,
        // Latin, Greek and Cyrillic, marks and punctuation.
        '\0'..='\u{24f}' | '\u{300}'..='\u{52f}' => 1,
        '\u{1e00}'..='\u{1fff}' | '\u{2000}'..='\u{206f}' => 1,
        '\u{250}'..='\u{8ff}' => LETTER_COST,
        '\u{900}'..='\u{1dff}' => CLUSTER_COST,
        '\u{1f000}'..='\u{1faff}' => EMOJI_COST,
        _ => SIGN_COST,
    }
}

/// How wide a character is, about, in hundredths of its size.
pub(crate) fn wide(character: char) -> u32 {
    match cost(character) {
        _ if character == '\n' => 0,
        1 | LETTER_COST => 52,
        CLUSTER_COST => 60,
        _ => 100,
    }
}

/// Whether there is something to see in `character` by itself. What the contract replaces with
/// U+FFFD says nothing either.
fn visible(character: char) -> bool {
    !character.is_whitespace() && !invisible(character) && !combining(character)
}

#[cfg(test)]
mod tests;
