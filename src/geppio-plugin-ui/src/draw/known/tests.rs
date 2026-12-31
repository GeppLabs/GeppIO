use std::collections::HashSet;

use geppio_plugin_api::view::kind::{Kind, TextVariant};

use super::{Drew, Face, Known, SIGNS, Text};
use crate::prepared::{Piece, What};
use crate::testkit::{a_flag, button, column, piece, prepared, rich, set, text};
use crate::values::Values;

/// So many signs, no two of which are the same, from the one of the number `first` on.
fn signs(first: usize, count: usize) -> HashSet<char> {
    let own = |at: usize| u32::try_from(0x4e00 + at).ok().and_then(char::from_u32);
    (first..first + count).filter_map(own).collect()
}

/// An area knows so many signs and no more, whatever a plugin shows: one that would be too many
/// makes it forget those that it knew.
#[test]
fn the_signs_that_are_known_have_an_end() {
    let (body, button) = (Face::Text(TextVariant::Body), Face::On(Kind::Button));
    let mut known = Known::default();
    known.learns(body, signs(0, SIGNS - 1));
    known.learns(button, signs(0, 1));
    assert_eq!(known.signs.len(), SIGNS);
    assert!(known.knows(body, '\u{4e01}') && !known.knows(button, '\u{4e01}'));
    known.learns(button, signs(1, 1));
    assert_eq!(known.signs.len(), 1);
    assert!(known.knows(button, '\u{4e01}') && !known.knows(body, '\u{4e01}'));
}

/// What is there already is counted once for each place that it had: at one place more a text is new, and
/// so is what does not show. Past what was asked for it is not looked for.
#[test]
fn what_is_still_there_is_counted_by_its_places() {
    let own = |count: usize, hidden: &str| {
        let texts: Vec<String> = (0..count)
            .map(|n| text(&format!("{hidden}t{n}"), "the same", ""))
            .collect();
        let mut all: Vec<&str> = texts.iter().map(String::as_str).collect();
        let go = button("go", r#""visible":{"bind":"status.on"}"#);
        all.push(&go);
        prepared(&column("", &all))
    };
    let values = |on: bool| set(&Values::default(), &[("on", a_flag(on))]);
    let mut known = Known::default();
    let tree = own(2, "");
    let first = piece(&tree, "area-t0");
    let What::Text {
        text: words,
        variant,
        wrap,
        ..
    } = first.what()
    else {
        panic!("it is a text");
    };
    let words = words.now(&values(true)).expect("it says something").clone();
    let draws = |known: &mut Known| {
        for _ in 0..2 {
            known.draws(Text::of(&words, *variant, *wrap), Drew::Whole, 7);
        }
        known.draws_node(piece(&tree, "area-go"), 100);
        known.begin();
    };
    for (places, on, most, expected) in [
        (1, true, usize::MAX, 107),
        (2, true, usize::MAX, 114),
        (3, true, usize::MAX, 114),
        (3, false, usize::MAX, 14),
        (3, true, 14, 14),
    ] {
        draws(&mut known);
        assert_eq!(known.all(), 114);
        // Whatever the texts are called.
        let next = own(places, "other");
        let still = known.still(&next, &values(on), most);
        assert_eq!(still, expected, "{places}, {on}, {most}");
    }
}

/// The blocks of the node that has the last numbers of all are found like those of any other, and what is
/// known of them holds nothing of the rest of their text. In a text with other ids a code is a new one.
#[test]
fn the_node_with_the_last_numbers_has_its_blocks_too() {
    let one = |n: usize| match n {
        1 => "```\nx\n```".to_owned(),
        _ => format!("p{n}"),
    };
    let said: Vec<String> = (0..200).map(one).collect();
    let own = Piece::at_the_end(prepared(&rich("t", &said.join("\n\n"), "")));
    let What::Written { text, .. } = own.what() else {
        panic!("it is a written text");
    };
    let values = Values::default();
    let read = text.now(&values).expect("it says something");
    let mut known = Known::default();
    let mut again = 0;
    for number in [0, 1, 199] {
        let passage = read.passage(number).expect("it has as many");
        let group = read.group(number).expect("it has as many");
        let block = |nth: u32| (nth, number as u64);
        known.draws_block(&own, block(1), group, passage.worth.again);
        again += passage.worth.again;
        assert!(known.has_block(&own, block(1), passage));
        assert_eq!(known.has_block(&own, block(2), passage), number != 1);
    }
    known.begin();
    assert_eq!(known.last.blocks_in(&own, Some(read)), again);
    assert_eq!(std::sync::Arc::strong_count(read), 1);
}
