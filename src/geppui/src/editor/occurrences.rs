//! Occurrence highlights (textual matches) and
//! selection highlights: which ranges they mark. The view decides
//! when they show (focus, timing) and draws them.
use std::ops::Range;

use super::buffer::utf16_len;
use super::search;
use super::state::{Document, Selection};

/// Matches found at most.
pub const LIMIT: usize = 999;
/// Longest selection highlighted (`selectionHighlightMaxLength`, UTF-16 units).
pub const SELECTION_MAX: usize = 200;

/// The word whose occurrences show for `selection`: the word at its start, when the
/// selection lies on one line inside or around that one word (`WordHighlighter._run`).
pub fn occurrence_word(doc: &Document, selection: Selection) -> Option<Range<usize>> {
    let b = doc.buffer();
    if b.line_of(selection.start()) != b.line_of(selection.end()) {
        return None;
    }
    let word = doc.word_at(selection.start())?;
    (word.start <= selection.start() && word.end >= selection.end()).then_some(word)
}

/// The textual occurrences of [`occurrence_word`] (whole words, matching case).
pub fn word_occurrences(doc: &Document, selection: Selection) -> Option<Vec<Range<usize>>> {
    let word = occurrence_word(doc, selection)?;
    let text = doc.text();
    Some(search::find_all(text, &text[word], true, true, LIMIT))
}

/// The find widget's search, when it is open: its query and options (selection
/// highlights step aside when they would show the same matches).
#[derive(Clone, Copy, Debug)]
pub struct FindSearch<'a> {
    pub query: &'a str,
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
}

/// The other occurrences of the primary selection's text a non-empty one-line selection of at most
/// [`SELECTION_MAX`] units that is not only spaces, every selection holding the same text.
/// Ranges the selections cover or overlap are left out.
pub fn selection_occurrences(
    doc: &Document,
    sels: &[Selection],
    match_case: bool,
    whole_word: bool,
    find: Option<FindSearch>,
) -> Vec<Range<usize>> {
    let b = doc.buffer();
    let Some(&primary) = sels.first() else {
        return Vec::new();
    };
    if primary.is_empty() || b.line_of(primary.start()) != b.line_of(primary.end()) {
        return Vec::new();
    }
    let text = doc.text();
    let needle = &text[primary.range()];
    let same = |a: &str, z: &str| {
        if match_case {
            a == z
        } else {
            a.to_lowercase() == z.to_lowercase()
        }
    };
    if sels.len() > 1 && !sels.iter().all(|s| same(&text[s.range()], needle)) {
        return Vec::new();
    }
    if needle.bytes().all(|c| c == b' ' || c == b'\t') || utf16_len(needle) > SELECTION_MAX {
        return Vec::new();
    }
    if let Some(find) = find
        && !find.regex
        && find.match_case == match_case
        && find.whole_word == whole_word
        && same(find.query, needle)
    {
        return Vec::new();
    }
    search::find_all(text, needle, match_case, whole_word, LIMIT)
        .into_iter()
        .filter(|m| {
            !sels
                .iter()
                .any(|s| s.range() == *m || (m.start < s.end() && s.start() < m.end))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_occurrences_are_whole_words_with_case() {
        let doc = Document::new("import { valor } from './config'\nvalores valor Valor\nvalor");
        let at = |offset: usize| word_occurrences(&doc, Selection::caret(offset));
        // Inside "valor" on line 1: three whole-word, same-case occurrences.
        assert_eq!(at(11), Some(vec![9..14, 41..46, 53..58]));
        // Touching a word from its end still finds it; between separators finds nothing.
        assert_eq!(at(14).map(|v| v.len()), Some(3));
        assert_eq!(at(16), None, "between a brace and a space");
        // A selection inside the word counts; one spanning two words does not.
        assert_eq!(
            word_occurrences(&doc, Selection::new(9, 14)).map(|v| v.len()),
            Some(3)
        );
        assert_eq!(word_occurrences(&doc, Selection::new(2, 14)), None);
        assert_eq!(
            word_occurrences(&doc, Selection::new(9, 40)),
            None,
            "two lines"
        );
    }

    #[test]
    fn selection_occurrences_match_the_selected_text() {
        let doc = Document::new("ab Ab ab\nxab ab");
        let sel = [Selection::new(0, 2)];
        // Case-insensitive by default (the find options), the selection itself left out.
        assert_eq!(
            selection_occurrences(&doc, &sel, false, false, None),
            vec![3..5, 6..8, 10..12, 13..15]
        );
        assert_eq!(
            selection_occurrences(&doc, &sel, true, true, None),
            vec![6..8, 13..15]
        );
        // Empty, whitespace-only, multi-line and mixed multi-selections highlight nothing.
        let none = |sels: &[Selection]| selection_occurrences(&doc, sels, false, false, None);
        assert!(none(&[Selection::caret(1)]).is_empty());
        assert!(none(&[Selection::new(2, 3)]).is_empty(), "a space");
        assert!(none(&[Selection::new(0, 10)]).is_empty());
        assert!(none(&[Selection::new(0, 2), Selection::new(9, 11)]).is_empty());
        assert_eq!(
            none(&[Selection::new(0, 2), Selection::new(6, 8)]),
            vec![3..5, 10..12, 13..15]
        );
        // The find widget already shows the same matches.
        let find = FindSearch {
            query: "AB",
            match_case: false,
            whole_word: false,
            regex: false,
        };
        assert!(selection_occurrences(&doc, &sel, false, false, Some(find)).is_empty());
    }
}
