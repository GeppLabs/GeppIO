//! What a node draws of a text, whatever gave it: a table, with arguments in their places, or a
//! person or a program. One pass goes over all of it, so no rule starts again where an argument
//! does. A text is never refused here, since one odd file name would blank a whole screen: what
//! could move, hide or cover something beside it becomes U+FFFD, and what is past the limit is
//! cut, which the text says.

use alloc::string::String;

use super::value::Data;
use crate::limits;
use crate::text::{MAX_MARKS, combining, invisible, joiner, placeholder};

/// The last character of a text that was cut.
const CUT: char = '\u{2026}';
/// What is around each line of an argument, so that its direction is its own.
const OPEN: char = '\u{2068}';
const CLOSE: char = '\u{2069}';
/// What follows an argument in a text that goes to the right: a letter that goes there too and that
/// nobody sees. Not every system heeds the two marks above. Without this one, an argument that goes
/// to the left takes the numbers and the signs after it along.
const AFTER: &str = "\u{200e}";

/// How many lines a text has where it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lines {
    /// One: a line feed is a space.
    One,
    /// Another one after each line feed.
    Many,
}

/// `text` as it is drawn, in at most [`limits::TEXT_DATA_UNITS`] UTF-16 units: what does not fit
/// is cut, never inside a character, and U+2026 is then the last one. A tab is a space and a
/// carriage return before a line feed is dropped. Every other [`invisible`] character that is no
/// line feed and no [`joiner`] is U+FFFD, and so is a combining mark past [`MAX_MARKS`] in a row,
/// which would cover the lines around; a joiner does not end the row.
pub fn drawable(text: &str, lines: Lines) -> String {
    let mut drawn = Drawn::new(lines);
    drawn.add(text);
    drawn.out
}

/// `text` as a field draws it while it holds it: by the rules of [`drawable`] for one line, but
/// one character for each, in its place, since the caret and the selection go by them. So nothing
/// is cut, and a carriage return is a space too.
pub fn drawable_in_place(text: &str) -> String {
    let mut drawn = Drawn::new(Lines::One);
    let one = |character| match character {
        '\r' => drawn.safe(' '),
        _ => drawn.safe(character),
    };
    text.chars().map(one).collect()
}

/// The text of a table as it is drawn, with `args` in the places of its placeholders, once and
/// from left to right, by the rules of [`drawable`] over the whole of it. A placeholder without
/// an argument stays as it was written. Each line of an argument is between U+2068 and U+2069,
/// which keep its direction its own, and then U+200E, for the systems that do not heed the first
/// two. So an argument reorders nothing around it. These are the host's and do not count. A line of
/// `text` whose first letter is of a script written from right to left has no U+200E: what is after
/// an argument goes on to the left there, and that letter would part the sentence.
pub fn filled(text: &str, args: &[Data], lines: Lines) -> String {
    let mut drawn = Drawn::new(lines);
    match lines {
        Lines::One => drawn.fill(text, args),
        // Each line is laid out by itself.
        Lines::Many => text
            .split_inclusive('\n')
            .for_each(|line| drawn.fill(line, args)),
    }
    drawn.out
}

/// What follows an argument of `text`, which goes the way that its first letter does.
fn after(text: &str) -> &'static str {
    match text.chars().find(|character| character.is_alphabetic()) {
        Some(
            '\u{590}'..='\u{8ff}'
            | '\u{fb1d}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefc}'
            | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}',
        ) => "",
        _ => AFTER,
    }
}

/// A text while it is drawn.
struct Drawn {
    lines: Lines,
    out: String,
    /// The UTF-16 units it still takes; none once it was cut, so that nothing follows a cut.
    room: Option<usize>,
    /// Whether an argument is being drawn.
    inside: bool,
    /// What follows one ([`after`]).
    after: &'static str,
    /// Where [`CUT`] goes if the next character does not fit: a length that `out` had, and
    /// whether that is inside an argument.
    end: (usize, bool),
    /// The combining marks since the last character that is neither one nor a joiner.
    marks: usize,
}

impl Drawn {
    fn new(lines: Lines) -> Drawn {
        Drawn {
            lines,
            out: String::new(),
            room: Some(limits::TEXT_DATA_UNITS),
            inside: false,
            after: AFTER,
            end: (0, false),
            marks: 0,
        }
    }

    /// Adds `text`, which is one line where it is drawn, with `args` in it.
    fn fill(&mut self, text: &str, args: &[Data]) {
        self.after = after(text);
        let mut rest = text;
        while let Some((before, index, after)) = placeholder(rest, args.len()) {
            self.add(before);
            if let Some(arg) = args.get(index) {
                self.isolated(arg);
            }
            rest = after;
        }
        self.add(rest);
    }

    fn add(&mut self, text: &str) {
        let mut characters = text.chars().peekable();
        while let Some(character) = characters.next() {
            if character == '\r' && characters.peek() == Some(&'\n') {
                continue;
            }
            let Some(room) = self.room else { return };
            let character = self.safe(character);
            self.room = room.checked_sub(character.len_utf16());
            if self.room.is_none() {
                self.cut();
                return;
            }
            if self.inside && character == '\n' {
                // What keeps a direction apart ends with its line.
                self.close();
                self.out.extend([character, OPEN]);
            } else {
                self.out.push(character);
            }
            self.keep();
        }
    }

    fn isolated(&mut self, arg: &Data) {
        if self.room.is_none() {
            return;
        }
        self.out.push(OPEN);
        self.inside = true;
        self.add(arg.raw());
        self.inside = false;
        if self.room.is_some() {
            self.close();
            self.keep();
        }
    }

    /// Ends a line of an argument.
    fn close(&mut self) {
        self.out.push(CLOSE);
        self.out.push_str(self.after);
    }

    /// Keeps this place for [`CUT`], if there is still room for it.
    fn keep(&mut self) {
        if self.room.is_some_and(|room| room >= CUT.len_utf16()) {
            self.end = (self.out.len(), self.inside);
        }
    }

    /// Ends the text at the last place that has room for [`CUT`].
    fn cut(&mut self) {
        let (end, inside) = self.end;
        self.out.truncate(end);
        self.out.push(CUT);
        if inside {
            self.close();
        }
    }

    /// What is drawn for the next character.
    fn safe(&mut self, character: char) -> char {
        let mark = combining(character);
        if mark {
            self.marks += 1;
        } else if !joiner(character) {
            self.marks = 0;
        }
        match character {
            '\n' if self.lines == Lines::Many => '\n',
            '\n' | '\t' => ' ',
            _ if mark && self.marks > MAX_MARKS => '\u{fffd}',
            _ if joiner(character) || !invisible(character) => character,
            _ => '\u{fffd}',
        }
    }
}

#[cfg(test)]
mod tests;
