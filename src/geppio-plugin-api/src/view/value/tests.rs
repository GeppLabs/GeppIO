use alloc::format;

use super::*;
use crate::id::StorageKey;

fn key(text: &str) -> NodeKey {
    NodeKey::parse(text).unwrap()
}

#[test]
fn a_node_key_is_data_with_the_grammar_of_a_storage_key() {
    let longest = "k".repeat(128);
    for valid in ["a", "Conversation 7", "c:/x/\u{e9}", "geppio", &longest] {
        assert_eq!(key(valid).as_str(), valid);
        assert!(StorageKey::parse(valid).is_ok(), "{valid:?}");
    }
    let past = "k".repeat(129);
    for refused in ["", "a\"b", "a\\b", "a\nb", "a\u{7f}", "a\u{85}", &past] {
        assert_eq!(
            NodeKey::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
        assert!(StorageKey::parse(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn data_holds_4096_units_of_any_character() {
    // An astral character is two units.
    let longest = "\u{1f600}".repeat(limits::TEXT_DATA_UNITS / 2);
    assert_eq!(Data::new(&longest).as_ref().map(Data::raw), Some(&*longest));
    assert_eq!(Data::new(&format!("{longest}a")), None);
    assert_eq!(
        Data::new("").as_ref(),
        Some(&Data::default()),
        "nothing is data too"
    );
}

#[test]
fn a_value_holds_262144_units_and_is_drawn_as_far_as_any_text() {
    // One byte and one unit; three bytes and one unit; four bytes and two units.
    for (letter, times) in [
        ("a", limits::UI_TEXT_UNITS),
        ("\u{4e00}", limits::UI_TEXT_UNITS),
        ("\u{1f600}", limits::UI_TEXT_UNITS / 2),
    ] {
        let longest = letter.repeat(times);
        let held = LongText::new(&longest).unwrap();
        assert_eq!(&**held.raw(), longest);
        let drawn = held.drawn(Lines::Many);
        assert_eq!(drawn, drawable(&longest, Lines::Many));
        assert!(drawn.encode_utf16().count() <= limits::TEXT_DATA_UNITS);
        assert_eq!(LongText::new(&format!("{longest}a")), None, "{letter}");
    }
    assert_eq!(limits::UI_TEXT_UNITS, 262_144);
}

#[test]
fn the_word_of_a_language_is_1_to_32_of_a_few_letters() {
    let longest = "a".repeat(32);
    for word in [
        "rust",
        "c++",
        "c#",
        "objective-c",
        "d.ts",
        "0",
        "-",
        &longest,
    ] {
        let read = Language::parse(word);
        assert_eq!(read.as_ref().map(Language::as_str), Ok(word));
    }
    let past = "a".repeat(33);
    for refused in [
        "",
        "Rust",
        "c sharp",
        "a_b",
        "a/b",
        "r\u{fc}st",
        "a\n",
        &past,
    ] {
        assert_eq!(
            Language::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
}

#[test]
fn a_length_goes_from_0_to_4096_pixels() {
    for pixels in [0.0, 0.5, 12.0, 4_096.0] {
        assert_eq!(Length::new(pixels).map(Length::pixels), Some(pixels));
    }
    for refused in [-0.5, 4_096.5, f64::INFINITY, f64::NAN] {
        assert_eq!(Length::new(refused), None, "{refused}");
    }
    // A negative zero is written as zero.
    let zero = Length::new(-0.0).unwrap();
    assert!(zero == Length::ZERO && zero.pixels().is_sign_positive());
}

#[test]
fn a_literal_color_is_six_or_eight_lowercase_digits() {
    let literal = |red, green, blue, opacity| Ok(Color::Literal([red, green, blue, opacity]));
    assert_eq!(Color::literal("0a1b2c"), literal(0x0a, 0x1b, 0x2c, 0xff));
    assert_eq!(Color::literal("0a1b2c80"), literal(0x0a, 0x1b, 0x2c, 0x80));
    for refused in [
        "",
        "abc",
        "0A1B2C",
        "0a1b2",
        "0a1b2c8",
        "+a1b2c",
        "0a1b2c 8",
        "#0a1b2c",
        "\u{e9}\u{e9}\u{e9}",
    ] {
        assert_eq!(
            Color::literal(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
}

#[test]
fn debug_says_only_how_long_data_is() {
    assert_eq!(format!("{:?}", key("secret")), "NodeKey(6 bytes)");
    assert_eq!(format!("{:?}", Data::new("secret")), "Some(Data(6 bytes))");
    let long = LongText::new("secret");
    assert_eq!(format!("{long:?}"), "Some(LongText(6 bytes))");
    let language = Language::parse("secret").unwrap();
    assert_eq!(format!("{language:?}"), "Language(6 bytes)");
    let target = Target::in_row(key("secret"), key("secret"), key("secret"));
    assert!(!format!("{target:?}").contains("secret"));
}
