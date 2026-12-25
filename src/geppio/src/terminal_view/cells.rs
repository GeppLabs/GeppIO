//! What the cells of the terminal draw.
use std::sync::Arc;

use alacritty_terminal::term::cell::{Cell, Flags};
use geppio_core::workspace::format_control;
use geppui::editor::words::turns;
use gpui::{App, DecorationRun, LineLayout, Pixels, Point, TextAlign, TextRun, Window};

/// The text of `cell`, and whether it is drawn by itself. A wide character is, so that the next
/// cells keep their columns. So is one of a script that goes from the right to the left: beside
/// others it would stand in their order and not in its own column, where the cursor and the
/// selection have it. A control character draws nothing, and one that only turns, joins or parts
/// the text around it does nothing here.
pub(super) fn drawn(cell: &Cell) -> (String, bool) {
    let hidden = cell.flags.contains(Flags::HIDDEN);
    let blank = hidden || cell.c.is_control();
    let c = if blank { ' ' } else { cell.c };
    let marks = cell.zerowidth().filter(|_| !hidden).unwrap_or_default();
    let marks = marks.iter().copied().filter(|c| !format_control(*c));
    let text = std::iter::once(c).chain(marks).collect();
    (text, cell.flags.contains(Flags::WIDE_CHAR) || turns(c))
}

/// Cells laid out together: where they stand, and how each part of them is drawn. A screen of wide
/// or right-to-left characters has one for each, so it is small: the framework's own line has room
/// for the looks of a line of code.
pub(super) struct Shaped {
    origin: Point<Pixels>,
    layout: Arc<LineLayout>,
    looks: Vec<DecorationRun>,
}

impl Shaped {
    /// `layout` at `origin`, laid out from `runs`.
    pub(super) fn new(origin: Point<Pixels>, layout: Arc<LineLayout>, runs: &[TextRun]) -> Self {
        let looks = runs.iter().map(|run| DecorationRun {
            len: run.len as u32,
            color: run.color,
            background_color: run.background_color,
            underline: run.underline,
            strikethrough: run.strikethrough,
        });
        let looks = looks.collect();
        Self {
            origin,
            layout,
            looks,
        }
    }

    pub(super) fn paint(&self, height: Pixels, window: &mut Window, cx: &mut App) {
        let (left, looks) = (TextAlign::Left, &self.looks);
        let _ = self
            .layout
            .paint(self.origin, height, left, None, looks, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui::{StrikethroughStyle, UnderlineStyle, black, font, white};

    use super::*;

    fn cell(c: char, marks: &[char], flags: Flags) -> Cell {
        let mut cell = Cell {
            c,
            flags,
            ..Cell::default()
        };
        marks.iter().for_each(|mark| cell.push_zerowidth(*mark));
        cell
    }

    #[test]
    fn a_character_has_its_marks_and_nothing_that_turns_the_text() {
        let none = Flags::empty();
        assert_eq!(drawn(&cell('a', &[], none)), ("a".to_owned(), false));
        let marked = cell('e', &['\u{301}'], none);
        assert_eq!(drawn(&marked), ("e\u{301}".to_owned(), false));
        // An override, a mark and an isolate: each would show the cells after it in another order.
        let turned = cell('a', &['\u{202e}', '\u{301}', '\u{200f}', '\u{2067}'], none);
        assert_eq!(drawn(&turned), ("a\u{301}".to_owned(), false));
        for c in ['\t', '\0', '\u{85}'] {
            assert_eq!(drawn(&cell(c, &[], none)), (" ".to_owned(), false));
        }
        let hidden = cell('\u{5d0}', &['\u{5b8}'], Flags::HIDDEN);
        assert_eq!(drawn(&hidden), (" ".to_owned(), false));
    }

    #[test]
    fn a_line_has_the_looks_of_its_cells_and_is_small() {
        let (under, through) = (UnderlineStyle::default(), StrikethroughStyle::default());
        let run = |len, color, underline, strikethrough| TextRun {
            len,
            font: font("any"),
            color,
            background_color: None,
            underline,
            strikethrough,
        };
        let runs = [
            run(2, black(), None, None),
            run(3, white(), Some(under), None),
            run(1, white(), None, Some(through)),
        ];
        let line = Shaped::new(Point::default(), Arc::default(), &runs);
        let looks = line.looks.iter();
        let looks = looks.map(|look| (look.len, look.color, look.underline, look.strikethrough));
        let expected = [
            (2, black(), None, None),
            (3, white(), Some(under), None),
            (1, white(), None, Some(through)),
        ];
        assert_eq!(looks.collect::<Vec<_>>(), expected);
        // A screen can have one for each cell, and each frame makes them again.
        assert!(size_of::<Shaped>() <= 64);
    }

    #[test]
    fn what_keeps_its_own_column_is_drawn_by_itself() {
        let wide = cell('\u{4e2d}', &[], Flags::WIDE_CHAR);
        assert_eq!(drawn(&wide), ("\u{4e2d}".to_owned(), true));
        // A Hebrew letter with its point, and an Arabic one.
        let hebrew = cell('\u{5d0}', &['\u{5b8}'], Flags::empty());
        assert_eq!(drawn(&hebrew), ("\u{5d0}\u{5b8}".to_owned(), true));
        let arabic = cell('\u{628}', &[], Flags::BOLD);
        assert_eq!(drawn(&arabic), ("\u{628}".to_owned(), true));
    }
}
