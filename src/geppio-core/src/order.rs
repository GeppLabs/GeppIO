//! The order of names in the lists a person reads (the Explorer's folders, Quick Open's
//! results). It is the same in every language and on every machine, and it does not change
//! between versions of the application:
//!
//! 1. names compared character by character after each character is replaced by its
//!    lowercase form, when that form is a single character (`A` and `a` tie, `Ä` and `ä` tie;
//!    a character whose lowercase form has several characters is kept as it is);
//! 2. then, for names that tie, the names themselves, character by character.
//!
//! Characters compare by their Unicode code point. No locale's collation is involved: `Z`
//! sorts before `a` only in step 2, and an accented letter sorts after every unaccented one.

use std::borrow::Cow;
use std::cmp::Ordering;

/// A character's lowercase form when it is one character, else the character itself.
pub fn fold_char(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => c,
    }
}

/// A name with every character folded by [`fold_char`]: the first key of the order. The name
/// itself when nothing in it folds, with no copy. `str` compares by UTF-8 bytes, which is code
/// point order.
pub fn folded(name: &str) -> Cow<'_, str> {
    if name.chars().all(|c| fold_char(c) == c) {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(name.chars().map(fold_char).collect())
    }
}

/// Compares two names in the order of user-visible lists.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    a.chars()
        .map(fold_char)
        .cmp(b.chars().map(fold_char))
        .then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_ties_first_then_code_points() {
        let mut names = vec![
            "b",
            "B",
            "a",
            "Á",
            "á",
            "Z",
            "\u{1F600}",
            "\u{FF5A}",
            "a1",
            "A",
        ];
        names.sort_by(|a, b| compare_names(a, b));
        assert_eq!(
            names,
            [
                "A",
                "a",
                "a1",
                "B",
                "b",
                "Z",
                "Á",
                "á",
                "\u{FF5A}",
                "\u{1F600}"
            ]
        );
        // The folded name, then the name, order like the comparator.
        let mut keyed = names.clone();
        keyed.reverse();
        keyed.sort_by_key(|name| (folded(name), *name));
        assert_eq!(keyed, names);
    }

    #[test]
    fn a_name_that_folds_to_itself_is_not_copied() {
        for name in ["notes.txt", "", "\u{130}", "ação", "1-2_3"] {
            assert!(matches!(folded(name), Cow::Borrowed(same) if same == name));
        }
        assert_eq!(folded("Ação.TXT"), "ação.txt");
    }

    #[test]
    fn a_character_with_a_longer_lowercase_form_is_kept() {
        // U+0130 lowercases to two characters; it stays itself and sorts by its code point.
        assert_eq!(fold_char('\u{130}'), '\u{130}');
        assert_eq!(fold_char('Ä'), 'ä');
        assert_eq!(compare_names("\u{130}", "j"), Ordering::Greater);
        assert_eq!(compare_names("I", "i"), Ordering::Less);
    }
}
