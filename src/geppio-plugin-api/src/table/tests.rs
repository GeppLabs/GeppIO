use alloc::format;
use alloc::string::String;

use super::*;
use crate::error::TextProblem;

/// A table with these members of `texts`.
fn table(members: &str) -> String {
    format!(r#"{{"kind":"geppio-plugin-texts","version":1,"texts":{{{members}}}}}"#)
}

fn parse(en: &str, pt_br: Option<&str>) -> Result<Texts, ApiError> {
    Texts::parse(en.as_bytes(), pt_br.map(str::as_bytes))
}

/// The language, the pointer and the problem of tables that are refused.
fn problem(en: &str, pt_br: Option<&str>) -> (Locale, String, ManifestProblem) {
    match parse(en, pt_br) {
        Err(ApiError::Texts {
            locale,
            path,
            problem,
        }) => (locale, path.as_str().into(), problem),
        other => panic!("expected a problem, got {other:?}"),
    }
}

fn key(text: &str) -> TextKey {
    TextKey::parse(text).unwrap()
}

#[test]
fn a_text_key_is_lowercase_ascii_of_at_most_64_bytes() {
    for valid in ["a", "agents.title", "a1_b.c", "a_", "a.1._", "a.geppio"] {
        assert_eq!(key(valid).as_str(), valid);
    }
    for refused in [
        "",
        "Agents",
        "agents title",
        "agents-title",
        "1a",
        "_a",
        ".a",
        "a..b",
        "a.",
        "a/b",
        "a~b",
        "a\u{e9}",
        "a\n",
        "a\"",
        "a\u{202e}",
    ] {
        assert_eq!(
            TextKey::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
    assert!(TextKey::parse(&"a".repeat(64)).is_ok());
    assert!(TextKey::parse(&"a".repeat(65)).is_err());
}

#[test]
fn a_text_key_under_the_hosts_name_is_reserved() {
    for reserved in ["geppio", "geppio.close", "geppio.dialog.close"] {
        assert_eq!(
            TextKey::parse(reserved),
            Err(GrammarProblem::Reserved),
            "{reserved}"
        );
        // Within the form of a key, so the table's error names it.
        assert_eq!(
            problem(&table(&format!(r#""{reserved}":"Close""#)), None),
            (
                Locale::En,
                format!("/texts/{reserved}"),
                ManifestProblem::Reserved
            )
        );
    }
    // The whole first part, not how it starts.
    for valid in ["geppio_x.a", "geppiox"] {
        assert!(TextKey::parse(valid).is_ok(), "{valid}");
    }
}

#[test]
fn a_text_shows_in_its_language_or_in_english() {
    let en = table(r#""a":"One","b":"Two""#);
    let pt_br = table(r#""b":"Dois","a":"Um""#);
    let both = parse(&en, Some(&pt_br)).unwrap();
    assert_eq!(both.get(&key("a"), Locale::PtBr), Some("Um"));
    assert_eq!(both.get(&key("a"), Locale::En), Some("One"));
    assert_eq!(both.get(&key("c"), Locale::En), None);
    let read: alloc::vec::Vec<(&str, &str)> = both
        .table(Locale::PtBr)
        .unwrap()
        .iter()
        .map(|(key, text)| (key.as_str(), text))
        .collect();
    assert_eq!(read, [("a", "Um"), ("b", "Dois")]);
    let english = parse(&en, None).unwrap();
    assert_eq!(english.get(&key("b"), Locale::PtBr), Some("Two"));
    assert_eq!(english.table(Locale::PtBr), None);
    // A table may be empty: nothing names a text of it yet.
    assert!(parse(&table(""), Some(&table(""))).is_ok());
}

#[test]
fn a_text_key_missing_in_one_language_is_named() {
    let en = table(r#""a":"One","b":"Two","c":"Three""#);
    assert_eq!(
        problem(&en, Some(&table(r#""a":"Um","c":"Tres""#))),
        (
            Locale::PtBr,
            "/texts/b".into(),
            ManifestProblem::TextMissing
        )
    );
}

#[test]
fn an_extra_key_in_one_language_is_named() {
    let en = table(r#""b":"Two""#);
    // The language that lacks it is the one the problem names.
    assert_eq!(
        problem(&en, Some(&table(r#""b":"Dois","agents.title":"Agentes""#))),
        (
            Locale::En,
            "/texts/agents.title".into(),
            ManifestProblem::TextMissing
        )
    );
    // Both lack one: the first key in the bytes' order, whichever language lacks it.
    let first = |en: &str, pt_br: &str| problem(&table(en), Some(&table(pt_br)));
    let (locale, path, _) = first(r#""a":"One""#, r#""b":"Dois""#);
    assert_eq!((locale, path.as_str()), (Locale::PtBr, "/texts/a"));
    let (locale, path, _) = first(r#""b":"Two""#, r#""a":"Um""#);
    assert_eq!((locale, path.as_str()), (Locale::En, "/texts/a"));
}

#[test]
fn a_placeholder_one_language_lacks_is_named() {
    let both = |en: &str, pt_br: &str| {
        let table = |text: &str| table(&format!(r#""a":"One","b":"{text}""#));
        parse(&table(en), Some(&table(pt_br)))
    };
    let missing = |locale: Locale| {
        Err(ApiError::Texts {
            locale,
            path: key("b").pointer(),
            problem: ManifestProblem::PlaceholderMissing,
        })
    };
    // Each sentence has its own order, and may say a value twice.
    for (en, pt_br) in [
        ("{0} of {1}", "{1}: {0}"),
        ("{0}", "{0} ({0})"),
        ("{x} {8}", "None"),
    ] {
        assert!(both(en, pt_br).is_ok(), "{en} {pt_br}");
    }
    assert_eq!(both("{0} files", "Arquivos"), missing(Locale::PtBr));
    assert_eq!(both("Files", "{0} arquivos"), missing(Locale::En));
    // Both lack one: the lowest number decides.
    assert_eq!(both("{0} {2}", "{0} {1}"), missing(Locale::En));
    assert_eq!(both("{1}", "{2}"), missing(Locale::PtBr));
    // The keys are compared before the texts.
    let en = table(r#""a":"{0}","b":"Two""#);
    let pt_br = table(r#""a":"Um""#);
    assert_eq!(problem(&en, Some(&pt_br)).2, ManifestProblem::TextMissing);
    // One language alone lacks nothing.
    assert!(parse(&en, None).is_ok());
}

#[test]
fn a_text_holds_16_placeholders() {
    let max = limits::TEXT_PLACEHOLDERS;
    assert_eq!(max, 16);
    // Each repetition counts; what only looks like one does not.
    let text = |n: usize| format!("{}{{8}}{{0", "{0}{7}".repeat(n / 2) + &"{3}".repeat(n % 2));
    let both = |en: usize, pt_br: usize| {
        let table = |n: usize| table(&format!(r#""a":"One","b":"{}""#, text(n)));
        parse(&table(en), Some(&table(pt_br)))
    };
    assert!(both(max, max).is_ok());
    for (en, pt_br, locale) in [(max + 1, max, Locale::En), (max, max + 1, Locale::PtBr)] {
        assert_eq!(
            both(en, pt_br),
            Err(ApiError::Texts {
                locale,
                path: key("b").pointer(),
                problem: ManifestProblem::TooMany { max },
            })
        );
    }
}

#[test]
fn each_file_is_read_by_the_steps_of_every_file() {
    use ManifestProblem::{
        DuplicateKey, Malformed, TooDeep, TooLarge, UnsupportedVersion, WrongKind,
    };
    let good = table(r#""a":"One""#);
    let deep = format!("{}{}", "[".repeat(70), "]".repeat(70));
    for (text, expected) in [
        (good.replace("-texts", ""), WrongKind),
        (
            good.replace("\"version\":1", "\"version\":2"),
            UnsupportedVersion,
        ),
        (
            good.replace("\"One\"", "\"One\",\"a\":\"Two\""),
            DuplicateKey,
        ),
        (good.replace("\"One\"", &deep), TooDeep),
        (good.replace("\"One\"", "1"), Malformed),
        (good.replace("\"One\"", "null"), Malformed),
        (good.replace("\"One\"", "{\"text\":\"One\"}"), Malformed),
        (
            good.replace("\"version\"", "\"language\":\"en\",\"version\""),
            Malformed,
        ),
        (good.replace(",\"texts\":{\"a\":\"One\"}", ""), Malformed),
        (String::from("[]"), Malformed),
        (String::new(), Malformed),
        (" ".repeat(limits::TEXT_TABLE_BYTES + 1), TooLarge),
    ] {
        let first = text.chars().take(90).collect::<String>();
        assert_eq!(
            problem(&text, None),
            (Locale::En, String::new(), expected),
            "{first}"
        );
        assert_eq!(
            problem(&good, Some(&text)),
            (Locale::PtBr, String::new(), expected),
            "{first}"
        );
        // The English file is read whole before the other one is looked at.
        assert_eq!(problem(&text, Some("")).0, Locale::En, "{first}");
    }
    let marked = format!("\u{feff}{good}");
    assert!(parse(&marked, Some(&marked)).is_ok());
    // One byte-order mark at the start, not two.
    assert_eq!(
        problem(&format!("\u{feff}{marked}"), None),
        (Locale::En, String::new(), Malformed)
    );
    assert!(Texts::parse(&[0xff], None).is_err());
}

#[test]
fn a_table_text_may_hold_quotation_marks_and_joiners() {
    for text in [
        "\u{201c}Quoted\u{201d} and \u{ab}quoted\u{bb}",
        "Two\\nlines",
        " and then ",
        "\u{646}\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}",
        "\u{1f469}\u{200d}\u{1f680} \u{2764}\u{fe0f}",
    ] {
        let en = table(&format!(r#""a":"{text}""#));
        assert!(parse(&en, None).is_ok(), "{text:?}");
    }
    for (text, expected) in [
        ("", TextProblem::Empty),
        (" \\n\u{200d}", TextProblem::Empty),
        ("a\\tb", TextProblem::Character),
        ("a\\rb", TextProblem::Character),
        ("a\u{202e}b", TextProblem::Character),
        ("a\u{e000}b", TextProblem::Character),
        ("e\u{301}\u{301}\u{301}\u{301}\u{301}", TextProblem::Marks),
        // A joiner between marks draws nothing, so it does not end the row.
        (
            "e\u{301}\u{301}\u{200d}\u{301}\u{301}\u{301}",
            TextProblem::Marks,
        ),
    ] {
        let en = table(&format!(r#""a":"{text}""#));
        assert_eq!(
            problem(&en, None),
            (
                Locale::En,
                "/texts/a".into(),
                ManifestProblem::Text(expected)
            ),
            "{text:?}"
        );
    }
}

#[test]
fn a_table_says_how_many_texts_it_has_and_none_of_them() {
    let en = table(r#""a":"\u201cQuoted\u201d\nlines","b":"Two""#);
    assert_eq!(
        format!("{:?}", parse(&en, None).unwrap()),
        "Texts { en: TextTable(2 texts), pt_br: None }"
    );
}

#[test]
fn an_error_never_quotes_a_key_outside_its_grammar() {
    let long = "a".repeat(65);
    for name in [
        &long,
        "Agents",
        "<b>x</b>",
        "a\\nb",
        "a b",
        "a..b",
        "geppio..close",
        "\u{202e}title",
        "../../x",
        "",
    ] {
        let en = table(&format!(r#""{name}":"One""#));
        let error = parse(&en, None).unwrap_err();
        assert_eq!(
            format!("{error}"),
            "texts en: Grammar at \"/texts\"",
            "{name:?}"
        );
    }
    // One that passed is named, and only it: the text is not.
    let en = table(r#""agents.title":"a\tb""#);
    let error = parse(&en, None).unwrap_err();
    assert_eq!(
        format!("{error}"),
        "texts en: Text at \"/texts/agents.title\""
    );
}
