//! A text as an area draws and announces it, worked out once: what draws it reads it no more. It is
//! counted twice: by how much there is of it, which is what a tree and its fields hold, and by what
//! it costs to draw.

use std::sync::Arc;

use geppio_plugin_api::text::{combining, invisible};
use geppio_plugin_api::view::{Data, Lines, drawable, filled};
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
/// that the window never drew. One that it did costs a fifteenth of it, but nothing says which
/// those are. The letters of an alphabet are few, so they are counted as drawn.
pub(crate) const SIGN_COST: usize = 600;
/// The same of an emoji, which has colors.
pub(crate) const EMOJI_COST: usize = 900;
/// What it costs at most to shape a letter again that this draw has shaped already.
pub(crate) const AGAIN_COST: usize = 40;

/// At how many widths a stack tries a text that goes on in other lines.
pub(crate) const WIDTHS: usize = 2;

/// The most that a place of one line shows of a text, in UTF-16 units: the option of a menu, a
/// title, a tooltip. Nobody sees more of it.
pub(crate) const IN_A_LINE: usize = 256;

/// The last character of a text that was cut, as the contract cuts one.
const CUT: char = '\u{2026}';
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
    text: Arc<str>,
    size: usize,
    cost: usize,
    lines: u32,
    /// How wide its lines are together, about, in hundredths of the size of the letters.
    wide: u32,
    seen: bool,
    /// What it costs besides where it goes on in other lines.
    its_lines: usize,
    /// What a place of one line shows of it, when that is less than all: cut once, by the thread
    /// that worked the text out, however many draws show it.
    line: Option<Arc<Words>>,
}

impl Words {
    /// What a person or a program wrote.
    pub(crate) fn data(data: &Data, lines: Lines) -> Words {
        Words::of(data.drawn(lines))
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
            let line = own.part(LINE_SIZE + IN_A_LINE, LINE_SIZE, size);
            own.line = Some(Arc::new(Words::of_one_draw(line, seen)));
        }
        own
    }

    /// The same, for a text that no place shows a part of.
    fn of_one_draw(text: String, seen: bool) -> Words {
        Words {
            size: size_of(&text),
            cost: cost_of(&text),
            lines: 1 + text.chars().filter(|own| *own == '\n').count() as u32,
            wide: text.chars().map(wide).sum(),
            seen,
            its_lines: if text.contains(turns) {
                WIDTHS * cost_again(&text, usize::MAX)
            } else {
                0
            },
            text: text.into(),
            line: None,
        }
    }

    /// The text.
    pub(crate) fn text(&self) -> &Arc<str> {
        &self.text
    }

    /// How much there is of it: its UTF-16 units, and [`LINE_SIZE`] for each of its lines.
    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// What it costs to draw, all of it.
    pub(crate) fn cost(&self) -> usize {
        self.cost
    }

    /// How many lines it has where none goes on in another.
    pub(crate) fn lines(&self) -> f32 {
        self.lines as f32
    }

    /// How wide its lines are together, about, in letters of this size: what is drawn tells.
    pub(crate) fn wide(&self, size: f32) -> f32 {
        self.wide as f32 * size / 100.0
    }

    /// What a place of one line shows of it ([`IN_A_LINE`]).
    pub(crate) fn in_a_line(&self) -> &Words {
        self.line.as_deref().unwrap_or(self)
    }

    /// What it costs besides when its place is narrower than its lines: what fits of each is shaped
    /// once more, with the ellipsis.
    pub(crate) fn cost_of_a_cut(&self) -> usize {
        cost_again(&self.text, IN_A_LINE)
    }

    /// What it costs besides where it goes on in other lines: nothing, for the line that was shaped
    /// is only cut. One that is written from the right is cut first and shaped line by line then,
    /// at each of the [`WIDTHS`] that the stacks it is in try it at.
    pub(crate) fn cost_of_its_lines(&self) -> usize {
        self.its_lines
    }

    /// Whether it has anything to see. A name that has nothing is not one: what it would name is
    /// announced by its kind.
    pub(crate) fn seen(&self) -> bool {
        self.seen
    }

    /// These, if `left` pays for drawing them; if not, as much of them as it pays for, cut as every
    /// text that is too long. A cut always shows: with nothing left, it is all there is.
    pub(crate) fn cut_to(self, left: usize) -> Words {
        if self.cost <= left {
            return self;
        }
        Words::of_one_draw(self.part(left, LINE_COST, cost), self.seen)
    }

    /// These, if they are no more than `most` ([`Words::size`]); if not, that much of them, cut the
    /// same way.
    pub(crate) fn held_to(self, most: usize) -> Words {
        if self.size <= most {
            return self;
        }
        Words::counted(self.part(most, LINE_SIZE, size), self.seen)
    }

    /// These in a place that shows no more than `units` of them, fewer than [`IN_A_LINE`].
    pub(crate) fn within(&self, units: usize) -> Words {
        self.in_a_line().clone().held_to(LINE_SIZE + units)
    }

    /// As much of them as `most` has room for, when a line counts as `line` and a character as
    /// `each` says.
    fn part(&self, most: usize, line: usize, each: fn(char) -> usize) -> String {
        let (mut spent, mut end, mut inside) = (line + each(CUT), 0, false);
        for (at, character) in self.text.char_indices() {
            let next = spent + each(character);
            if next > most {
                break;
            }
            (spent, end) = (next, at + character.len_utf8());
            inside = match character {
                OPEN => true,
                CLOSE => false,
                _ => inside,
            };
        }
        let mut text = String::with_capacity(end + CUT.len_utf8() + CLOSE.len_utf8());
        text.push_str(&self.text[..end]);
        text.push(CUT);
        if inside {
            text.push(CLOSE);
        }
        text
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

/// What `text` costs to draw, whatever it holds ([`Words::cost`]).
pub(crate) fn cost_of(text: &str) -> usize {
    LINE_COST + text.chars().map(cost).sum::<usize>()
}

/// What it costs to shape `most` letters of each line of `text` once more.
fn cost_again(text: &str, most: usize) -> usize {
    let line = |line: &str| {
        let letters = line.chars().take(most);
        LINE_COST + letters.map(|own| cost(own).min(AGAIN_COST)).sum::<usize>()
    };
    text.split('\n').map(line).sum()
}

/// What a character counts for; a line feed starts another line.
fn size(character: char) -> usize {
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
fn wide(character: char) -> u32 {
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
