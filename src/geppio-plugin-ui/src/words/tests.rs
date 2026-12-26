use geppui::editor::words::{blank, unseen};

use super::*;

fn data(text: &str, lines: Lines) -> Words {
    Words::data(&Data::new(text).unwrap(), lines)
}

fn cut(text: &str, left: usize) -> (String, usize) {
    let words = data(text, Lines::Many).cut_to(left);
    (words.text().to_string(), words.cost())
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
    assert_eq!(filled.cost(), LINE_COST + "3 left".len() + 2);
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
    let of = |text: &str| data(text, Lines::Many).cost();
    assert_eq!(Words::default().cost(), LINE_COST);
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
    assert_eq!(line.cost(), LINE_COST + IN_A_LINE);
    assert!(line.text().ends_with("x\u{2026}"));
    assert!(Arc::ptr_eq(line.text(), long.clone().in_a_line().text()));
    assert_eq!(line.in_a_line(), line);
}

/// The same for one that shows less than a line.
#[test]
fn a_short_place_pays_for_what_it_shows() {
    let within = |text: &str, units: usize| {
        let shown = data(text, Lines::One).within(units);
        (shown.text().to_string(), shown.cost())
    };
    assert_eq!(within("abcd", 4), ("abcd".into(), LINE_COST + 4));
    assert_eq!(within("abcd", 3), ("ab\u{2026}".into(), LINE_COST + 3));
    let signs = "\u{4e00}".repeat(IN_A_LINE + 9);
    assert_eq!(within(&signs, 3).1, LINE_COST + 2 * SIGN_COST + 1);
}

/// Where a line has less room than it needs, what fits of it is shaped once more, with the
/// ellipsis: that costs no more than letters that were drawn, and no more of them than a line
/// shows.
#[test]
fn a_cut_costs_each_line_once_more() {
    let of = |text: &str| data(text, Lines::Many).cost_of_a_cut();
    assert_eq!(of("abc"), LINE_COST + 3);
    assert_eq!(of("ab\nc"), 2 * LINE_COST + 3);
    assert_eq!(of(&"x".repeat(4_000)), LINE_COST + IN_A_LINE);
    assert_eq!(of("\u{5d0}"), LINE_COST + LETTER_COST);
    assert_eq!(of("\u{4e00}"), LINE_COST + AGAIN_COST);
}

/// A text that is written from the right is shaped line by line where it goes on in other lines, at
/// each width that its place is tried at. Of any other one the line is only cut.
#[test]
fn a_text_from_the_right_pays_for_its_lines() {
    let of = |text: &str| data(text, Lines::Many).cost_of_its_lines();
    assert_eq!(of("abc\n\u{4e00}"), 0);
    assert_eq!(
        of("abc\u{5d0}"),
        WIDTHS * (LINE_COST + 3 + LETTER_COST),
        "one letter is enough"
    );
    let again = 2 * LINE_COST + LETTER_COST + AGAIN_COST;
    assert_eq!(of("\u{628}\n\u{4e00}"), WIDTHS * again);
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

#[test]
fn a_text_past_what_is_left_is_cut_and_says_so() {
    assert_eq!(cut("abcd", LINE_COST + 4), ("abcd".into(), LINE_COST + 4));
    assert_eq!(
        cut("abcd", LINE_COST + 3),
        ("ab\u{2026}".into(), LINE_COST + 3)
    );
    assert_eq!(
        cut("a\u{1f600}b", LINE_COST + EMOJI_COST + 1),
        ("a\u{2026}".into(), LINE_COST + 2)
    );
    // A line is not started without room for all it costs.
    assert_eq!(
        cut("a\nbc", 2 * LINE_COST + 1),
        ("a\u{2026}".into(), LINE_COST + 2)
    );
    for nothing in [0, 1, LINE_COST] {
        assert_eq!(cut("abcd", nothing), ("\u{2026}".into(), LINE_COST + 1));
    }
}

#[test]
fn a_cut_inside_an_argument_ends_its_direction() {
    let args = [Data::new("abcd").unwrap()];
    let words = Words::filled("{0} of 9", &args, Lines::One);
    let inside = words.clone().cut_to(LINE_COST + 5);
    assert_eq!(&**inside.text(), "\u{2068}abc\u{2026}\u{2069}");
    let after = words.cut_to(LINE_COST + 8);
    assert_eq!(&**after.text(), "\u{2068}abcd\u{2069}\u{200e} \u{2026}");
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
