use alloc::format;
use alloc::vec::Vec;

use super::*;
use crate::text::{INVISIBLE, units};

const MAX: usize = limits::TEXT_DATA_UNITS;

/// `text` of a table with these arguments, in a place of many lines.
fn fill(text: &str, args: &[&str]) -> String {
    let args: Vec<Data> = args.iter().map(|arg| Data::new(arg).unwrap()).collect();
    filled(text, &args, Lines::Many)
}

/// `arg` as [`filled`] puts it in its place, in a text that goes to the right.
fn own(arg: &str) -> String {
    format!("\u{2068}{arg}\u{2069}\u{200e}")
}

#[test]
fn what_is_drawn_holds_nothing_invisible_but_its_lines_and_joiners() {
    for same in [
        "",
        "main.rs",
        "two\nlines",
        "\u{201c}quoted\u{201d}",
        "\u{1f469}\u{200d}\u{1f680} \u{2764}\u{fe0f}",
    ] {
        assert_eq!(drawable(same, Lines::Many), same);
    }
    for (written, drawn) in [
        ("a\tb", "a b"),
        ("a\r\nb", "a\nb"),
        ("a\rb", "a\u{fffd}b"),
        ("a\r", "a\u{fffd}"),
        ("\u{202e}gpj.exe", "\u{fffd}gpj.exe"),
        ("\u{2068}a\u{2069}", "\u{fffd}a\u{fffd}"),
        ("\u{1b}[2J", "\u{fffd}[2J"),
        ("a\u{0}b\u{200b}c", "a\u{fffd}b\u{fffd}c"),
        ("\u{e000}\u{2028}", "\u{fffd}\u{fffd}"),
    ] {
        assert_eq!(drawable(written, Lines::Many), drawn, "{written:?}");
    }
    // Each end of each range of invisible characters, and its neighbours.
    for (first, last) in INVISIBLE.iter().copied() {
        for code in [first.saturating_sub(1), first, last, last + 1] {
            let Some(character) = char::from_u32(code) else {
                continue;
            };
            let drawn = drawable(&String::from(character), Lines::Many);
            let visible = |c: char| c == '\n' || c == '\u{fffd}' || joiner(c) || !invisible(c);
            assert!(drawn.chars().all(visible), "U+{code:04X}: {drawn:?}");
            assert_eq!(drawn.chars().count(), 1, "U+{code:04X}");
        }
    }
}

#[test]
fn a_place_of_one_line_draws_a_line_feed_as_a_space() {
    for (written, one, many) in [
        ("a\nb", "a b", "a\nb"),
        ("a\r\nb\n", "a b ", "a\nb\n"),
        ("\n\n", "  ", "\n\n"),
    ] {
        assert_eq!(drawable(written, Lines::One), one, "{written:?}");
        assert_eq!(drawable(written, Lines::Many), many, "{written:?}");
    }
    let args = [Data::new("a\nb").unwrap()];
    assert_eq!(
        filled("{0}\nc", &args, Lines::One),
        format!("{} c", own("a b"))
    );
}

#[test]
fn a_row_of_marks_ends_at_four() {
    let mark = '\u{301}';
    let row = |marks: usize| format!("e{}", String::from(mark).repeat(marks));
    assert_eq!(drawable(&row(4), Lines::Many), row(4));
    let drawn = drawable(&row(MAX - 1), Lines::Many);
    assert_eq!(
        drawn,
        format!("{}{}", row(4), "\u{fffd}".repeat(MAX - 5)),
        "each one past the fourth"
    );
    // A joiner is kept and does not end the row; another character does.
    for between in ['\u{200c}', '\u{200d}', '\u{fe0f}'] {
        assert_eq!(
            drawable(&format!("{}{between}{mark}", row(4)), Lines::Many),
            format!("{}{between}\u{fffd}", row(4)),
            "{between:?}"
        );
    }
    let two = format!("{}{}", row(4), row(4));
    assert_eq!(drawable(&two, Lines::Many), two);
    // Nor does the start or the end of an argument.
    let past = "\u{fffd}";
    assert_eq!(
        fill(&format!("{}{{0}}", row(4)), &[&format!("{mark}a")]),
        format!("{}{}", row(4), own(&format!("{past}a")))
    );
    assert_eq!(
        fill(&format!("{{0}}{mark}"), &[&row(4)]),
        format!("{}{past}", own(&row(4)))
    );
}

#[test]
fn an_argument_takes_the_place_of_its_placeholder_once() {
    for (text, args, drawn) in [
        ("None", &["a"][..], String::from("None")),
        (
            "{0} of {1}",
            &["3", "7"],
            format!("{} of {}", own("3"), own("7")),
        ),
        ("{1}{0}{1}", &["a", "b"], own("b") + &own("a") + &own("b")),
        // An argument is not read again.
        ("{0}", &["{0}{1}", "x"], own("{0}{1}")),
        // Without one, and what opens none, as it was written.
        ("{0} {1} {8}", &["a"], format!("{} {{1}} {{8}}", own("a"))),
        (
            "{01} {+0} { 0} {{0}}",
            &["a"],
            format!("{{01}} {{+0}} {{ 0}} {{{}}}", own("a")),
        ),
        ("{0", &["a"], String::from("{0")),
        // Written from right to left, it stays in its place.
        (
            "{0}: 3",
            &["\u{5d0}\u{5d1}"],
            format!("{}: 3", own("\u{5d0}\u{5d1}")),
        ),
    ] {
        assert_eq!(fill(text, args), drawn, "{text:?}");
    }
}

#[test]
fn each_line_of_an_argument_keeps_its_direction_apart() {
    // A line ends what holds a direction apart, so the next line of an argument has its own.
    for arg in ["a\nb", "a\r\nb"] {
        assert_eq!(
            fill("x {0} y", &[arg]),
            format!("x {}\n{} y", own("a"), own("b")),
            "{arg:?}"
        );
    }
    // A line feed of the table's own text is in no argument.
    assert_eq!(fill("x\n{0}\ny", &["a"]), format!("x\n{}\ny", own("a")));
}

#[test]
fn what_follows_an_argument_goes_as_the_text_around_it() {
    let (right, left) = ("\u{200e}", "");
    for (text, mark) in [
        ("{0} 1 - 2", right),
        ("Delete {0}?", right),
        ("a \u{5d0} {0}", right),
        ("\u{5d0} a {0}", left),
        ("(1) \u{627} {0}", left),
        // A digit and a sign of such a script are no letters.
        ("\u{663} \u{60c} a {0}", right),
        ("\u{fe8d} {0}", left),
        ("\u{1e900} {0}", left),
    ] {
        // Whichever way the argument goes.
        for arg in ["\u{5d0}", "a", ""] {
            let around = format!("\u{2068}{arg}\u{2069}{mark}");
            assert_eq!(fill(text, &[arg]), text.replace("{0}", &around));
        }
    }
    // Each line goes its own way, and a text of one line goes one way.
    let text = "\u{5d0} {0}\r\nDelete {0} 1\n{0} \u{5d0}";
    let args = [Data::new("\u{5d1}").unwrap()];
    let left = "\u{2068}\u{5d1}\u{2069}";
    let many = format!("\u{5d0} {left}\nDelete {left}\u{200e} 1\n{left} \u{5d0}");
    assert_eq!(filled(text, &args, Lines::Many), many);
    let one = format!("\u{5d0} {left} Delete {left} 1 {left} \u{5d0}");
    assert_eq!(filled(text, &args, Lines::One), one);
    // Such a letter in the texts themselves is seen, as before.
    let drawn = fill("a\u{200e}{0}\u{200f}", &["\u{200f}b\u{200e}"]);
    assert_eq!(
        drawn,
        format!("a\u{fffd}{}\u{fffd}", own("\u{fffd}b\u{fffd}"))
    );
}

#[test]
fn what_is_drawn_ends_at_4096_units() {
    let a = |count: usize| "a".repeat(count);
    let cut = |count: usize| format!("{}\u{2026}", a(count));
    // All of it when it fits, and the last character says so when it does not.
    assert_eq!(drawable(&a(MAX), Lines::Many), a(MAX));
    assert_eq!(drawable(&a(MAX + 1), Lines::Many), cut(MAX - 1));
    assert_eq!(fill("{0}", &[&a(MAX)]), own(&a(MAX)));
    // As many placeholders as a text may have, each with the longest argument: nothing follows.
    let most = "{0}".repeat(limits::TEXT_PLACEHOLDERS);
    assert_eq!(fill(&most, &[&a(MAX)]), own(&cut(MAX - 1)));
    // Never half a character: one of two units makes room for the mark.
    let astral = |count: usize| "\u{1f600}".repeat(count);
    let half = astral(MAX / 2);
    let ended = |lead: &str| format!("{lead}{}\u{2026}", astral(MAX / 2 - 1));
    assert_eq!(drawable(&format!("{half}b"), Lines::Many), ended(""));
    assert_eq!(drawable(&format!("a{half}"), Lines::Many), ended("a"));
}

#[test]
fn a_cut_leaves_the_longest_start_and_every_line_whole() {
    for lead in MAX - 4..=MAX + 1 {
        for arg in ["", "b", "b\nc", "\u{1f600}\u{1f600}"] {
            let lead = "a".repeat(lead);
            let whole = format!("{lead}{arg}de");
            let drawn = fill(&format!("{lead}{{0}}de"), &[arg]);
            let plain = drawn.replace(['\u{2068}', '\u{2069}', '\u{200e}'], "");
            if units(&whole) <= MAX {
                assert_eq!(plain, whole);
            } else {
                let start = plain.strip_suffix('\u{2026}').unwrap();
                let next = whole.strip_prefix(start).unwrap().chars().next().unwrap();
                assert!(units(start) < MAX, "{arg:?}");
                assert!(units(start) + next.len_utf16() >= MAX, "{arg:?}");
            }
            for line in drawn.split('\n') {
                let count = |mark: char| line.matches(mark).count();
                assert_eq!(count('\u{2068}'), count('\u{2069}'), "{arg:?}");
                assert_eq!(count('\u{2068}'), count('\u{200e}'), "{arg:?}");
            }
        }
    }
}

/// What a field draws has as many characters as what it holds, each in its place, and shows no
/// more than any other text does.
#[test]
fn a_field_draws_one_character_for_each() {
    for (held, drawn) in [
        ("", ""),
        ("plain \u{e9}", "plain \u{e9}"),
        ("a\r\nb\tc\rd", "a  b c d"),
        ("\u{202e}gpj\u{0}", "\u{fffd}gpj\u{fffd}"),
        ("\u{1f469}\u{200d}\u{1f680}", "\u{1f469}\u{200d}\u{1f680}"),
        (
            "o\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}x\u{301}",
            "o\u{301}\u{301}\u{301}\u{301}\u{fffd}\u{fffd}x\u{301}",
        ),
    ] {
        assert_eq!(drawable_in_place(held), drawn, "{held:?}");
        assert_eq!(held.chars().count(), drawn.chars().count(), "{held:?}");
    }
    let long = "\u{1f600}".repeat(MAX);
    assert_eq!(drawable_in_place(&long), long, "nothing is cut");
}
