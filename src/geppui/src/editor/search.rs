//! Literal search over the document text: case-sensitive or not, and whole words by the
//! word separators. Used by the multi-cursor commands (Ctrl+D, Ctrl+Shift+L).
use std::ops::Range;

use super::words::{CharClass, class};

/// Whether `range` of `text` is a whole word: each side touches a separator, a space, a line
/// break or the text's end, or the match itself starts (ends) with a separator.
pub fn is_whole_word(text: &str, range: Range<usize>) -> bool {
    let regular = |c: Option<char>| {
        c.is_some_and(|c| c != '\n' && c != '\r' && class(c) == CharClass::Regular)
    };
    let inside = &text[range.clone()];
    let left = !regular(text[..range.start].chars().next_back())
        || (!inside.is_empty() && !regular(inside.chars().next()));
    let right = !regular(text[range.end..].chars().next())
        || (!inside.is_empty() && !regular(inside.chars().next_back()));
    left && right
}

/// The first match of `needle` starting at or after `from`.
fn find_from(text: &str, needle: &str, from: usize, match_case: bool) -> Option<Range<usize>> {
    if needle.is_empty() || from > text.len() {
        return None;
    }
    if match_case {
        return text[from..]
            .find(needle)
            .map(|at| from + at..from + at + needle.len());
    }
    if needle.is_ascii() {
        let (hay, pattern) = (text.as_bytes(), needle.as_bytes());
        let first = pattern[0].to_ascii_lowercase();
        let mut i = from;
        while i + pattern.len() <= hay.len() {
            if hay[i].to_ascii_lowercase() == first
                && hay[i..i + pattern.len()].eq_ignore_ascii_case(pattern)
            {
                return Some(i..i + pattern.len());
            }
            i += 1;
        }
        return None;
    }
    // Character by character, comparing lowercase forms.
    let folded: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    for (at, _) in text[from..].char_indices() {
        let start = from + at;
        let mut want = folded.iter();
        let mut end = start;
        let mut matched = true;
        'outer: for (k, c) in text[start..].char_indices() {
            for lower in c.to_lowercase() {
                match want.next() {
                    Some(&w) if w == lower => {}
                    Some(_) => {
                        matched = false;
                        break 'outer;
                    }
                    None => {
                        matched = false;
                        break 'outer;
                    }
                }
            }
            end = start + k + c.len_utf8();
            if want.len() == 0 {
                break;
            }
        }
        if matched && want.len() == 0 && end > start {
            return Some(start..end);
        }
    }
    None
}

/// The next match of `needle` at or after `from`, wrapping to the text's start.
pub fn find_next(
    text: &str,
    needle: &str,
    from: usize,
    match_case: bool,
    whole_word: bool,
) -> Option<Range<usize>> {
    let valid = |r: &Range<usize>| !whole_word || is_whole_word(text, r.clone());
    let mut at = from.min(text.len());
    while let Some(r) = find_from(text, needle, at, match_case) {
        if valid(&r) {
            return Some(r);
        }
        at = r.start + text[r.start..].chars().next().map_or(1, char::len_utf8);
    }
    let mut at = 0;
    while let Some(r) = find_from(text, needle, at, match_case) {
        if r.start >= from {
            break;
        }
        if valid(&r) {
            return Some(r);
        }
        at = r.start + text[r.start..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// Every non-overlapping match, at most `limit`.
pub fn find_all(
    text: &str,
    needle: &str,
    match_case: bool,
    whole_word: bool,
    limit: usize,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    while out.len() < limit
        && let Some(r) = find_from(text, needle, at, match_case)
    {
        if !whole_word || is_whole_word(text, r.clone()) {
            at = r.end;
            out.push(r);
        } else {
            at = r.start + text[r.start..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_search_with_case_and_words() {
        let text = "foo Foo food foo.bar";
        assert_eq!(
            find_next(text, "foo", 1, true, false),
            Some(8..11),
            "inside food"
        );
        assert_eq!(find_next(text, "foo", 1, false, false), Some(4..7));
        assert_eq!(
            find_next(text, "foo", 5, false, true),
            Some(13..16),
            "food is not a word"
        );
        assert_eq!(find_next(text, "foo", 14, true, false), Some(0..3), "wraps");
        assert_eq!(
            find_all(text, "FOO", false, true, 10),
            vec![0..3, 4..7, 13..16]
        );
        assert_eq!(find_all(text, "o", true, false, 2).len(), 2);
        assert_eq!(find_next("xÁGUA água", "água", 0, false, false), Some(1..6));
        assert!(
            is_whole_word("a.b", 1..2),
            "a separator match is its own word"
        );
        assert!(is_whole_word("x\nab\n", 2..4));
    }
}
