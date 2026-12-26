//! The text of a line in Git's comparison ([`super`]): what changed in it has a background of its
//! own, and a character that nobody sees is a box with its number.
use std::ops::Range;

use geppio_core::git::diff::{self, Piece};
use geppui::Metrics;
use geppui::editor::words::{blank, turns};
use gpui::{Div, Hsla, ParentElement, SharedString, Styled, div, prelude::FluentBuilder};

use super::reach::Reach;

/// Expands tabs to 4-column stops from `column`; returns the text and the column
/// after it.
pub(super) fn expand_tabs(text: &str, column: usize) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut col = column;
    for c in text.chars() {
        if c == '\t' {
            let next = (col / 4 + 1) * 4;
            out.extend(std::iter::repeat_n(' ', next - col));
            col = next;
        } else {
            out.push(c);
            col += 1;
        }
    }
    (out, col)
}

/// `line`, scrolled `offset` CSS px sideways. What `changed` names of it, as ranges of its bytes
/// from the first to the last, is on `background`; `border` is around the boxes. `reach` is told
/// how wide it was drawn.
pub(super) fn line_text(
    line: &str,
    changed: &[Range<usize>],
    offset: f32,
    background: Hsla,
    border: Hsla,
    m: Metrics,
    reach: &Reach,
) -> Div {
    let mut column = 0;
    let mut text = div()
        .flex()
        .flex_none()
        .h_full()
        .whitespace_nowrap()
        .ml(m.px(-offset));
    for (piece, highlighted) in parts(line, changed) {
        let el = match piece {
            Piece::Text(run) => {
                let (shown, next) = expand_tabs(run, column);
                column = next;
                div().child(SharedString::from(shown))
            }
            Piece::Escape(c) => {
                column += 1;
                div().flex().items_center().h_full().child(
                    div()
                        .px(m.px(2.0))
                        .rounded(m.px(2.0))
                        .border(m.border(1.0))
                        .border_color(border)
                        .text_size(m.px(10.0))
                        .line_height(m.px(13.0))
                        .child(SharedString::from(Piece::label(c))),
                )
            }
        };
        text = text.child(
            el.flex_none()
                .whitespace_nowrap()
                .when(highlighted, |el| el.bg(background)),
        );
    }
    let reach = reach.clone();
    text.on_children_prepainted(move |parts, window, _| {
        if let (Some(first), Some(last)) = (parts.first(), parts.last())
            && reach.drawn((last.right() - first.left()) / m.px(1.0))
        {
            window.request_animation_frame();
        }
    })
}

/// The parts that `line` is drawn in, and whether each is marked as changed. The framework lays
/// each out by itself, and a right-to-left letter decides where the numbers and the signs around
/// it stand: cut in two, `X - 12` with such a letter for X would be shown as `1 - X2`. So a text
/// with one is a single part, marked as a whole when anything in it changed. In a line with one, a
/// [`blank`] letter is a box too: it moves what is beside it, and nobody sees it.
fn parts<'a>(line: &'a str, mut changed: &[Range<usize>]) -> Vec<(Piece<'a>, bool)> {
    let mut parts = Vec::new();
    let mut start = 0;
    let turned = line.contains(turns);
    for piece in diff::pieces(line, |c| turned && blank(c)) {
        let (len, whole) = match piece {
            Piece::Text(text) => (text.len(), turned && text.contains(turns)),
            Piece::Escape(c) => (c.len_utf8(), true),
        };
        let end = start + len;
        while let Some((first, rest)) = changed.split_first()
            && first.end <= start
        {
            changed = rest;
        }
        let mut here = changed.iter().take_while(|range| range.start < end);
        if whole {
            parts.push((piece, here.next().is_some()));
        } else {
            let mut at = start;
            for range in here {
                let (from, to) = (range.start.max(start), range.end.min(end));
                if from > at {
                    parts.push((Piece::Text(&line[at..from]), false));
                }
                parts.push((Piece::Text(&line[from..to]), true));
                at = to;
            }
            if at < end {
                parts.push((Piece::Text(&line[at..end]), false));
            }
        }
        start = end;
    }
    parts
}

#[cfg(test)]
mod tests {
    use geppui::editor::words::unseen;

    use super::*;

    /// `line` in parts: a changed one is between brackets, a character nobody sees is its number.
    #[track_caller]
    fn check(line: &str, changed: &[Range<usize>], expected: &[&str]) {
        let shown = |(piece, changed): (Piece, bool)| {
            let text = match piece {
                Piece::Text(text) => text.to_owned(),
                Piece::Escape(c) => Piece::label(c),
            };
            if changed { format!("[{text}]") } else { text }
        };
        let parts: Vec<String> = parts(line, changed).into_iter().map(shown).collect();
        assert_eq!(parts, expected, "{line:?}");
    }

    fn all(line: &str) -> Vec<Range<usize>> {
        std::iter::once(0..line.len()).collect()
    }

    #[test]
    fn what_changed_is_a_part_of_its_own() {
        check("", &[], &[]);
        check("plain", &[], &["plain"]);
        check("plain", &all("plain"), &["[plain]"]);
        check(
            "a word here",
            &[0..1, 2..6, 10..11],
            &["[a]", " ", "[word]", " her", "[e]"],
        );
        // A character nobody sees is a part too, also in the middle of what changed.
        check("ab\u{200b}cd", &[], &["ab", "U+200B", "cd"]);
        check(
            "ab\u{200b}cd",
            &[1..6, 6..7],
            &["a", "[b]", "[U+200B]", "[c]", "[d]"],
        );
        let hidden = std::slice::from_ref(&(2..5));
        check("ab\u{200b}cd", hidden, &["ab", "[U+200B]", "cd"]);
    }

    #[test]
    fn tabs_expand_to_four_column_stops() {
        assert_eq!(expand_tabs("\tx", 0), ("    x".to_owned(), 5));
        assert_eq!(expand_tabs("ab\tc", 0), ("ab  c".to_owned(), 5));
        assert_eq!(expand_tabs("\t", 6), ("  ".to_owned(), 8));
    }

    /// The comparison has a box where any other text has a mark.
    #[test]
    fn what_is_a_mark_elsewhere_is_a_box_here() {
        for c in ('\0'..=char::MAX).filter(|c| unseen(*c) && *c != '\t') {
            assert!(diff::invisible(c), "{c:?}");
        }
        // A blank letter does nothing where no letter goes from the right to the left.
        for c in ('\0'..=char::MAX).filter(|c| blank(*c)) {
            let label = Piece::label(c);
            let line = format!("\u{5d0}{c}1 - 2");
            check(&line, &[], &["\u{5d0}", &label, "1 - 2"]);
            let line = format!("1 - 2{c}\u{5d0}");
            check(
                &line,
                &all(&line),
                &["[1 - 2]", &format!("[{label}]"), "[\u{5d0}]"],
            );
            let line = format!("\u{1112}{c}1 - 2");
            check(&line, &[], &[&line]);
        }
    }

    #[test]
    fn a_text_with_a_right_to_left_letter_is_never_cut() {
        for word in ["\u{5d0}", "\u{645}\u{631}", "\u{661}"] {
            let line = format!("limit_{word} - 12");
            let last = line.len() - 1..line.len();
            let marked = format!("[{line}]");
            check(&line, std::slice::from_ref(&last), &[marked.as_str()]);
            check(&line, &[0..1, last], &[marked.as_str()]);
            check(&line, &[], &[line.as_str()]);
        }
        // A box parts it for the eye; each side is whole, and is marked for itself.
        let line = "x \u{5d0} 1\u{200f} - 23";
        let last = line.len() - 1..line.len();
        check(
            line,
            std::slice::from_ref(&last),
            &["x \u{5d0} 1", "U+200F", " - 2", "[3]"],
        );
        let line = "\u{5d0} 1\u{200f}\u{5d0} - 23";
        let first = std::slice::from_ref(&(0..1));
        check(line, first, &["[\u{5d0} 1]", "U+200F", "\u{5d0} - 23"]);
    }
}
