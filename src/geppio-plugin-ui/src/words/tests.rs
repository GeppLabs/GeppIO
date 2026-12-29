use geppui::editor::words::{blank, unseen};

use super::*;

fn data(text: &str, lines: Lines) -> Words {
    Words::data(&Data::new(text).unwrap(), lines)
}

/// As far as `most` pays for a text that is laid out so, when only the signs in `known` were drawn;
/// and the signs that are new then.
fn paid(text: &str, laying: Laying, most: usize, known: &str) -> (Far, Vec<char>) {
    let mut signs = HashSet::new();
    let words = data(text, Lines::Many);
    let far = words.far(laying, most, |sign| known.contains(sign), &mut signs);
    let mut signs: Vec<char> = signs.into_iter().collect();
    signs.sort();
    (far, signs)
}

/// What all of a text costs that is laid out so, when none of its signs was drawn.
fn price(text: &str, laying: Laying) -> usize {
    let (far, _) = paid(text, laying, usize::MAX, "");
    assert_eq!(far.end, text.len());
    far.cost
}

#[test]
fn a_text_is_the_one_that_the_contract_draws() {
    let raw = "a\tb\u{202e}\nc";
    assert_eq!(&**data(raw, Lines::Many).text(), "a b\u{fffd}\nc");
    assert_eq!(&**data(raw, Lines::One).text(), "a b\u{fffd} c");
    let args = [Data::new("3").unwrap()];
    let filled = Words::filled("{0} left", &args, Lines::One);
    assert_eq!(&**filled.text(), "\u{2068}3\u{2069}\u{200e} left");
    // Of what the contract adds, only what is around the argument counts.
    assert_eq!(filled.size(), LINE_SIZE + "3 left".len() + 2);
    let mut signs = HashSet::new();
    let all = filled.far(Laying::Once, usize::MAX, |_| false, &mut signs);
    assert_eq!(all.cost, LINE_COST + "3 left".len() + 2);
    // A placeholder without an argument stays as it was written.
    assert_eq!(
        &**Words::filled("{0} left", &[], Lines::One).text(),
        "{0} left"
    );
}

/// Nothing that moves, covers or hides what is beside it in a line gets to the screen from a text
/// of a plugin: the contract's table has all that GeppUI knows of. The marks around an argument are
/// the contract's own.
#[test]
fn what_nobody_sees_is_never_drawn() {
    let all = (0..=u32::from(char::MAX)).filter_map(char::from_u32);
    let found: Vec<char> = all.filter(|own| unseen(*own) || blank(*own)).collect();
    assert!(found.len() > 80, "{found:?}");
    for own in found {
        assert!(invisible(own), "U+{:04X}", u32::from(own));
        let drawn = data(&format!("a{own}b"), Lines::Many);
        let kept = drawn.text().contains(own);
        assert_eq!(kept, own == '\n', "U+{:04X}", u32::from(own));
    }
}

#[test]
fn a_text_counts_its_units_and_so_much_for_each_line() {
    let size = |text: &str, lines: Lines| data(text, lines).size();
    assert_eq!(Words::default().size(), LINE_SIZE);
    assert_eq!(size("abc", Lines::Many), LINE_SIZE + 3);
    assert_eq!(size("\u{4e00}\u{1f600}", Lines::Many), LINE_SIZE + 3);
    assert_eq!(size("a\nb\n", Lines::Many), 3 * LINE_SIZE + 2);
    assert_eq!(size("a\nb\n", Lines::One), LINE_SIZE + 4);
}

/// What a letter costs goes by its script: a line of Latin letters is cheap for each of them, and a
/// line of signs or emoji is not.
#[test]
fn a_text_costs_by_its_lines_and_by_its_letters() {
    let of = |text: &str| {
        let price = price(text, Laying::Once);
        assert_eq!(cost_of(text), price);
        price
    };
    assert_eq!(of(""), LINE_COST);
    assert_eq!(of("a\nb\n"), 3 * LINE_COST + 2);
    for plain in [
        "\u{e9}", "\u{301}", "\u{2019}", "\u{3b1}", "\u{44f}", "\u{1ec7}",
    ] {
        assert_eq!(of(plain), LINE_COST + 1, "{plain:?}");
    }
    for letter in ["\u{5d0}", "\u{628}"] {
        assert_eq!(of(letter), LINE_COST + LETTER_COST, "{letter:?}");
    }
    for letter in ["\u{915}", "\u{e01}"] {
        assert_eq!(of(letter), LINE_COST + CLUSTER_COST, "{letter:?}");
    }
    for sign in ["\u{2192}", "\u{3042}", "\u{4e00}", "\u{ac00}"] {
        assert_eq!(of(sign), LINE_COST + SIGN_COST, "{sign:?}");
    }
    assert_eq!(of("\u{1f600}"), LINE_COST + EMOJI_COST);
}

/// A place of one line shows the beginning of a long text. That was cut when the text was worked
/// out, so no draw cuts it, and it is all that such a place pays for.
#[test]
fn a_place_of_one_line_shows_the_beginning() {
    let short = data(&"x".repeat(IN_A_LINE), Lines::One);
    assert_eq!(short.in_a_line(), &short);
    let long = data(&"x".repeat(4_000), Lines::One);
    let line = long.in_a_line();
    assert_eq!(line.size(), LINE_SIZE + IN_A_LINE);
    assert!(line.text().ends_with("x\u{2026}"));
    assert!(Arc::ptr_eq(line.text(), long.clone().in_a_line().text()));
    assert_eq!(line.in_a_line(), line);
}

/// The same for one that shows less than a line.
#[test]
fn a_short_place_has_what_it_shows() {
    let within = |text: &str| data(text, Lines::One).within(3).text().to_string();
    assert_eq!(within("abc"), "abc");
    assert_eq!(within("abcd"), "ab\u{2026}");
    let signs = "\u{4e00}".repeat(IN_A_LINE + 9);
    assert_eq!(within(&signs), "\u{4e00}\u{4e00}\u{2026}");
}

/// A place of one line lays out each line once: what does not fit is cut in what is there. One with a
/// letter from the right is cut by laying it out again: what fits of it, which is no more than a line
/// shows.
#[test]
fn a_cut_costs_each_line_once_more_where_it_is_laid_out_again() {
    assert_eq!(data("abc", Lines::Many).on_a_line(), Laying::Once);
    assert_eq!(data("ab\u{5d0}", Lines::Many).on_a_line(), Laying::Cut);
    let of = |text: &str| price(text, Laying::Cut) - price(text, Laying::Once);
    assert_eq!(of("abc"), LINE_COST + 3);
    assert_eq!(of("ab\nc"), 2 * LINE_COST + 3);
    assert_eq!(of(&"x".repeat(4_000)), LINE_COST + IN_A_LINE);
    assert_eq!(of("\u{5d0}"), LINE_COST + LETTER_COST);
    assert_eq!(of("\u{4e00}"), LINE_COST + AGAIN_COST);
}

/// A text that goes on in other lines is tried at several widths. One that is written from the right
/// is laid out line by line there, at each of them; of any other one the line is only cut.
#[test]
fn a_text_on_many_lines_pays_for_the_widths_it_is_tried_at() {
    let of = |text: &str| price(text, Laying::Wraps) - price(text, Laying::Once);
    assert_eq!(of("abcd"), WRAP + 2);
    assert_eq!(of("abc\n\u{4e00}"), WRAP + 2);
    // One letter is enough.
    let again = LINE_COST + 3 + LETTER_COST;
    assert_eq!(of("abc\u{5d0}"), WRAP + 2 + WIDTHS * again);
    let again = 2 * LINE_COST + LETTER_COST + AGAIN_COST;
    assert_eq!(of("\u{628}\n\u{4e00}"), WRAP + 1 + WIDTHS * again);
}

/// A sign costs once what it takes to draw it, and next to nothing at every other place of the text
/// and in whatever comes later.
#[test]
fn a_sign_is_new_once() {
    let text = "\u{4e00}a\u{4e00}\u{1f600}\u{4e01}";
    let (all, signs) = paid(text, Laying::Once, usize::MAX, "");
    assert_eq!(signs, ['\u{4e00}', '\u{4e01}', '\u{1f600}']);
    let again = LINE_COST + 1 + 4 * AGAIN_COST;
    let of_signs = 2 * (SIGN_COST - AGAIN_COST) + EMOJI_COST - AGAIN_COST;
    assert_eq!((all.cost, all.of_signs), (again + of_signs, of_signs));
    let (all, signs) = paid(text, Laying::Once, usize::MAX, "\u{4e00}\u{1f600}");
    assert_eq!(signs, ['\u{4e01}']);
    let of_signs = SIGN_COST - AGAIN_COST;
    assert_eq!((all.cost, all.of_signs), (again + of_signs, of_signs));
    let (all, signs) = paid(text, Laying::Once, usize::MAX, text);
    assert_eq!((all.cost, all.of_signs, signs), (again, 0, vec![]));
}

#[test]
fn a_text_that_nobody_would_see_says_so() {
    for seen in ["a", " .", "\u{2068}x\u{2069}", "\u{1f600}"] {
        assert!(data(seen, Lines::One).seen(), "{seen:?}");
    }
    // Spaces, what the contract replaces, what joins and marks without a letter.
    for unseen in ["", " \u{3000}", "\u{202e}\u{200b}", "\u{200d}", "\u{301}"] {
        assert!(!data(unseen, Lines::One).seen(), "{unseen:?}");
    }
    let nothing = Words::filled("{0}", &[Data::default()], Lines::One);
    assert!(!nothing.seen(), "{nothing:?}");
}

/// A text goes as far as is paid for, by whole letters and whole signs.
#[test]
fn a_text_goes_as_far_as_it_is_paid_for() {
    let end = |text: &str, most: usize| {
        let (far, _) = paid(text, Laying::Once, most, "");
        assert!(far.cost <= most.max(LINE_COST), "{text:?}");
        far.end
    };
    assert_eq!(end("abcd", LINE_COST + 4), 4);
    assert_eq!(end("abcd", LINE_COST + 3), 3);
    assert_eq!(end("a\u{1f600}b", LINE_COST + EMOJI_COST + 1), 5);
    assert_eq!(end("a\u{1f600}b", LINE_COST + EMOJI_COST), 1);
    // Another line is begun when there is room for what one costs.
    assert_eq!(end("a\nbc", 2 * LINE_COST + 1), 2);
    assert_eq!(end("a\nbc", 2 * LINE_COST), 1);
    // For less than a line there is nothing of it, and it says what one costs.
    let (none, _) = paid("abcd", Laying::Once, LINE_COST - 1, "");
    assert_eq!((none.end, none.cost), (0, LINE_COST));
}

/// The beginning of a text has the sign that there is more only where nothing more is to come, and a
/// cut inside an argument ends its direction.
#[test]
fn the_beginning_of_a_text_ends_as_it_should() {
    let begins = |words: &Words, end: usize| {
        [true, false].map(|sign| words.beginning(end, sign).text().to_string())
    };
    assert_eq!(begins(&data("abcd", Lines::One), 2), ["ab\u{2026}", "ab"]);
    assert_eq!(begins(&data("abcd", Lines::One), 0), ["\u{2026}", ""]);
    let args = [Data::new("abcd").unwrap()];
    let words = Words::filled("{0} of 9", &args, Lines::One);
    let mark = "\u{2068}".len();
    assert_eq!(
        begins(&words, mark + 3),
        ["\u{2068}abc\u{2026}\u{2069}", "\u{2068}abc\u{2069}"]
    );
    let after = "\u{2068}abcd\u{2069}\u{200e} ";
    let whole = [format!("{after}\u{2026}"), after.to_owned()];
    assert_eq!(begins(&words, after.len()), whole);
}

/// Two texts with the same letters are the same one, wherever they came from.
#[test]
fn a_text_is_known_by_its_letters() {
    let said = data("3 left", Lines::One);
    let other = data("3 left", Lines::Many);
    assert_eq!(said.letters(), other.letters());
    assert!(!Arc::ptr_eq(said.text(), other.text()));
    let known = HashSet::from([said.letters().clone()]);
    assert!(known.contains(other.letters()));
    assert!(!known.contains(data("4 left", Lines::One).letters()));
}

/// What a tree holds of a text is cut by its units, never inside a character.
#[test]
fn a_text_is_held_by_its_units() {
    let held = |text: &str, most: usize| {
        let words = data(text, Lines::Many).held_to(LINE_SIZE + most);
        (words.text().to_string(), words.size() - LINE_SIZE)
    };
    assert_eq!(
        held("a\u{4e00}\u{4e00}", 3),
        ("a\u{4e00}\u{4e00}".into(), 3)
    );
    assert_eq!(
        held("a\u{4e00}\u{4e00}b", 3),
        ("a\u{4e00}\u{2026}".into(), 3)
    );
    // The second one takes two units and has one.
    assert_eq!(held("a\u{1f600}b", 3), ("a\u{2026}".into(), 2));
}
