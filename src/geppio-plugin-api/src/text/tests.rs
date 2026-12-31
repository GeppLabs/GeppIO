use alloc::format;
use alloc::string::String;

use super::*;

fn from(code: u32) -> char {
    char::from_u32(code).unwrap()
}

fn listed(code: u32) -> bool {
    INVISIBLE
        .iter()
        .chain(QUOTES)
        .any(|(a, b)| (*a..=*b).contains(&code))
}

/// They are looked up by halves.
#[test]
fn the_ranges_of_every_table_are_in_order_and_apart() {
    for table in [INVISIBLE, QUOTES] {
        assert!(table.iter().all(|(first, last)| first <= last));
        assert!(table.windows(2).all(|two| two[0].1 < two[1].0));
    }
    let edges: alloc::vec::Vec<(u32, u32)> = COMBINING
        .chunks(2)
        .map(|range| (range[0], range[1]))
        .collect();
    assert_eq!(edges.len(), 354);
    assert!(edges.iter().all(|(first, last)| first <= last));
    assert!(edges.windows(2).all(|two| two[0].1 < two[1].0));
}

#[test]
fn a_text_is_counted_in_utf16_units() {
    assert_eq!(check("", 40), Err(TextProblem::Empty));
    assert_eq!(check(&"a".repeat(40), 40), Ok(()));
    assert_eq!(check(&"a".repeat(41), 40), Err(TextProblem::TooLong));
    // An astral character counts two units.
    let face = '\u{1f600}';
    assert_eq!(check(&String::from_iter([face; 20]), 40), Ok(()));
    assert_eq!(
        check(&format!("a{}", String::from_iter([face; 20])), 40),
        Err(TextProblem::TooLong)
    );
    assert_eq!(check(&"é".repeat(120), 120), Ok(()));
    assert_eq!(units("a\u{1f600}é"), 4);
}

#[test]
fn every_refused_range_is_refused_from_its_first_to_its_last_point() {
    for (first, last) in INVISIBLE.iter().chain(QUOTES).copied() {
        for code in [first, last] {
            let Some(character) = char::from_u32(code) else {
                continue;
            };
            assert!(refused(character), "U+{code:04X}");
            assert_eq!(
                check(&format!("a{character}b"), 40),
                Err(TextProblem::Character)
            );
        }
        // The points around a range are allowed when no other rule refuses them.
        for code in [first.wrapping_sub(1), last + 1] {
            if let Some(character) = char::from_u32(code)
                && !listed(code)
                && code & 0xfffe != 0xfffe
                && code != 0x20
            {
                assert!(!refused(character), "U+{code:04X}");
            }
        }
    }
    // Only the invisible ones are escaped in a free text; quotation marks are visible.
    for (first, last) in QUOTES.iter().copied() {
        assert!(!invisible(from(first)) && !invisible(from(last)));
    }
    // Every noncharacter of every plane.
    for plane in 0..=0x10u32 {
        for low in [0xfffe, 0xffff] {
            assert!(refused(from(plane << 16 | low)));
        }
    }
    // Ordinary text of several scripts passes.
    for text in [
        "Notes",
        "Notas do dia",
        "Résumé",
        "日本語",
        "Ελληνικά",
        "a-b_c (d) ✓",
        "\"Notes\" 'x'",
    ] {
        assert_eq!(check(text, 40), Ok(()), "{text}");
    }
}

#[test]
fn no_control_separator_override_or_invisible_passes() {
    for code in [
        0x0a, 0x0d, 0x09, 0x00, 0x7f, 0x85, 0xad, 0x200b, 0x200d, 0x200e, 0x200f, 0x2028, 0x2029,
        0x202a, 0x202e, 0x2066, 0x2069, 0x2060, 0xfeff, 0xfffd, 0xfffc, 0xe000, 0xf8ff, 0x115f,
        0x3164, 0x2800, 0xfe0f, 0xe0001, 0xe007f, 0x1d159, 0x1d173, 0xf0000, 0x10fffd,
    ] {
        assert_eq!(
            check(&format!("Notes{}x", from(code)), 120),
            Err(TextProblem::Character),
            "U+{code:04X}"
        );
    }
}

#[test]
fn no_format_character_passes() {
    for code in [
        0x0600, 0x0601, 0x0602, 0x0603, 0x0604, 0x0605, 0x06dd, 0x070f, 0x0890, 0x0891, 0x08e2,
        0x110bd, 0x110cd, 0x13430, 0x13438, 0x1343f,
    ] {
        assert_eq!(
            check(&format!("Notes{}x", from(code)), 40),
            Err(TextProblem::Character),
            "U+{code:04X}"
        );
        assert!(invisible(from(code)), "U+{code:04X}");
    }
}

#[test]
fn no_quotation_mark_of_the_hosts_templates_passes() {
    for code in [
        0x00ab, 0x00bb, 0x201c, 0x201d, 0x201e, 0x201f, 0x2039, 0x203a, 0x300c, 0x300d, 0x300e,
        0x300f, 0x301d, 0x301e, 0x301f, 0xfe41, 0xfe42, 0xfe43, 0xfe44, 0xff02, 0xff62, 0xff63,
    ] {
        assert_eq!(
            check(&format!("Notes{}x", from(code)), 40),
            Err(TextProblem::Character),
            "U+{code:04X}"
        );
    }
    // The single curly quotation marks double as apostrophes and stay allowed.
    assert_eq!(check("Today\u{2019}s notes", 40), Ok(()));
}

#[test]
fn at_most_four_combining_marks_in_a_row() {
    // Of some that are marks by their category nothing is drawn, so another rule refuses them.
    let edges = COMBINING.iter().map(|code| from(*code));
    for mark in edges.filter(|mark| !invisible(*mark)) {
        let four = format!("a{mark}{mark}{mark}{mark}");
        assert_eq!(check(&four, 40), Ok(()), "{mark:?}");
        assert_eq!(
            check(&format!("{four}{mark}"), 40),
            Err(TextProblem::Marks),
            "{mark:?}"
        );
        // A base character between them starts a new run.
        assert_eq!(
            check(&format!("{four}b{mark}{mark}{mark}{mark}"), 40),
            Ok(())
        );
    }
    // A word of a language that has as many over and under one letter.
    let burmese = "\u{101c}\u{103d}\u{103e}\u{1032}\u{1037}";
    assert!(burmese.chars().skip(1).all(combining));
    assert_eq!(check(burmese, 40), Ok(()));
    // One of each of some scripts, and the letters beside them.
    for mark in [
        '\u{5b4}',
        '\u{651}',
        '\u{93f}',
        '\u{94d}',
        '\u{e34}',
        '\u{1e8d6}',
    ] {
        assert_eq!(combining(mark), mark != '\u{93f}', "{mark:?}");
    }
    for letter in [
        'a', '\u{5d0}', '\u{627}', '\u{915}', '\u{e01}', '\u{4e00}', '\u{200d}', '\u{fe0f}',
    ] {
        assert!(!combining(letter), "{letter:?}");
    }
    // Marks of different blocks count together.
    assert_eq!(
        check("a\u{300}\u{483}\u{1ab0}\u{20d0}\u{fe20}", 40),
        Err(TextProblem::Marks)
    );
    // The checks come in order: characters before marks, marks before edges.
    assert_eq!(
        check("a\u{300}\u{300}\u{300}\u{300}\u{300}\u{202e}", 40),
        Err(TextProblem::Character)
    );
    assert_eq!(
        check(" a\u{300}\u{300}\u{300}\u{300}\u{300}", 40),
        Err(TextProblem::Marks)
    );
}

#[test]
fn a_name_never_names_the_host() {
    for name in [
        "GeppIO Notes",
        "geppio",
        "My GEPPLABS tool",
        "notes-gEpPiO",
        "xgeppiox",
    ] {
        assert!(reserved_name(name), "{name}");
    }
    for name in ["Gepp IO", "Notes", "Gepp", "G\u{435}ppIO"] {
        assert!(!reserved_name(name), "{name}");
    }
}

#[test]
fn a_text_does_not_start_or_end_with_a_space() {
    for space in SPACES {
        assert_eq!(
            check(&format!("{space}Notes"), 40),
            Err(TextProblem::Edge),
            "{space:?}"
        );
        assert_eq!(
            check(&format!("Notes{space}"), 40),
            Err(TextProblem::Edge),
            "{space:?}"
        );
        assert_eq!(check(&format!("No{space}tes"), 40), Ok(()), "{space:?}");
    }
    // The checks come in order: length, characters, edges.
    assert_eq!(check(" \u{202e}", 40), Err(TextProblem::Character));
    assert_eq!(
        check(&format!(" {}", "a".repeat(40)), 40),
        Err(TextProblem::TooLong)
    );
}

#[test]
fn a_surface_text_refuses_only_what_the_display_rules_call_invisible() {
    let allowed = |c: char| check_surface(&format!("a{c}b"), 40) == Ok(());
    for (first, last) in QUOTES.iter().copied() {
        assert!(allowed(from(first)) && allowed(from(last)), "U+{first:04X}");
    }
    for character in ['\n', '\u{200c}', '\u{200d}', '\u{fe00}', '\u{fe0f}'] {
        assert!(allowed(character), "{character:?}");
    }
    // Everything else invisible stays refused, the neighbours of what is allowed included.
    for (first, last) in INVISIBLE.iter().copied() {
        for code in [first, last] {
            if let Some(character) = char::from_u32(code)
                && !matches!(code, 0xfe00 | 0xfe0f)
            {
                assert!(!allowed(character), "U+{code:04X}");
            }
        }
    }
    for character in ['\t', '\r', '\u{200b}', '\u{200e}', '\u{200f}', '\u{feff}'] {
        assert!(!allowed(character), "{character:?}");
    }
    assert_eq!(check_surface(" a ", 3), Ok(()));
    assert_eq!(check_surface("", 3), Err(TextProblem::Empty));
    assert_eq!(check_surface("abcd", 3), Err(TextProblem::TooLong));
}

#[test]
fn a_surface_text_with_nothing_visible_is_empty() {
    for text in [
        "",
        " ",
        "\n",
        " \n ",
        "\u{200d}",
        "\u{fe0f}\u{200c}",
        "\u{a0}\u{3000}",
    ] {
        assert_eq!(check_surface(text, 40), Err(TextProblem::Empty), "{text:?}");
    }
    // Every space character, whatever its width; one visible character is enough.
    for space in SPACES {
        assert_eq!(
            check_surface(&format!("{space}{space}"), 40),
            Err(TextProblem::Empty)
        );
        assert_eq!(check_surface(&format!("{space}."), 40), Ok(()));
    }
    // A refused character is named as such, not as nothing.
    assert_eq!(check_surface(" \t ", 40), Err(TextProblem::Character));
}

#[test]
fn the_placeholders_of_a_text_are_those_the_host_replaces() {
    for (text, expected) in [
        ("", &[][..]),
        ("Three files", &[]),
        ("{0} of {1}", &[0, 1]),
        ("{7}{0}{7}", &[7, 0, 7]),
        ("{8} {9} {10} {99999999999999999999}", &[]),
        // Written in one way only.
        ("{} {x} {-1} {0 } { 0} {01} {+2} {\u{663}} {0", &[]),
        // What opens no placeholder is a character, and what follows it is still read.
        ("{{0}} {a{2}", &[0, 2]),
    ] {
        let found: alloc::vec::Vec<usize> = placeholders(text).collect();
        assert_eq!(found, expected, "{text:?}");
    }
    assert_eq!(crate::limits::TEXT_ARGS, 8);
}

#[test]
fn a_joiner_does_not_end_a_row_of_combining_marks() {
    let mark = '\u{301}';
    let row = |between: &str| format!("e{mark}{mark}{between}{mark}{mark}{mark}");
    for between in ["", "\u{200c}", "\u{200d}", "\u{fe0f}", "\u{200d}\u{fe0f}"] {
        assert_eq!(
            check_surface(&row(between), 40),
            Err(TextProblem::Marks),
            "{between:?}"
        );
    }
    for between in ["e", " ", "\n"] {
        assert_eq!(check_surface(&row(between), 40), Ok(()), "{between:?}");
    }
}

#[test]
fn a_local_text_names_the_locale_that_breaks_the_rules() {
    let ok = LocalText::new("Notes".into(), Some("Notas".into()), 40).unwrap();
    assert_eq!(ok.get(Locale::PtBr), "Notas");
    assert_eq!(ok.get(Locale::En), "Notes");
    assert_eq!(
        ok.texts().collect::<alloc::vec::Vec<_>>(),
        [(Locale::En, "Notes"), (Locale::PtBr, "Notas")]
    );
    let english = LocalText::new("Notes".into(), None, 40).unwrap();
    assert_eq!(english.get(Locale::PtBr), "Notes");
    assert_eq!(
        LocalText::new("Notes\n".into(), None, 40),
        Err((Locale::En, TextProblem::Character))
    );
    assert_eq!(
        LocalText::new("Notes".into(), Some(String::new()), 40),
        Err((Locale::PtBr, TextProblem::Empty))
    );
    assert_eq!(Locale::parse("pt-BR"), Some(Locale::PtBr));
    assert_eq!(Locale::parse("pt-br"), None);
    assert_eq!(Locale::parse("en-US"), None);
}

#[test]
fn a_plugin_text_is_bounded_and_read_raw_or_escaped() {
    assert!(PluginText::new(&"x".repeat(1000), 1000).is_some());
    assert!(PluginText::new(&"x".repeat(1001), 1000).is_none());
    // Never above the longest field, whatever the caller asks.
    assert!(PluginText::new(&"x".repeat(2001), usize::MAX).is_none());
    assert!(PluginText::new(&"\u{1f600}".repeat(1000), 2000).is_some());
    assert!(PluginText::new(&"\u{1f600}".repeat(1001), 2000).is_none());
    let backslash = '\\';
    let text = format!("a{backslash}b\u{1b}[31m\u{202e}\n\u{2028}\u{fffe}\u{201c}é");
    let text = PluginText::new(&text, 100).unwrap();
    assert_eq!(
        text.raw(),
        format!("a{backslash}b\u{1b}[31m\u{202e}\n\u{2028}\u{fffe}\u{201c}é")
    );
    let u = |hex: &str| format!("{backslash}u{{{hex}}}");
    assert_eq!(
        text.escaped(),
        format!(
            "a{backslash}{backslash}b{}[31m{}{}{}{}\u{201c}é",
            u("1b"),
            u("202e"),
            u("a"),
            u("2028"),
            u("fffe")
        )
    );
    // The escaped form holds nothing invisible, and a person cannot tell an escape the plugin
    // wrote from one the host made: the plugin's backslash is doubled.
    assert!(!text.escaped().chars().any(invisible));
    let written = PluginText::new(&u("1b"), 100).unwrap();
    assert_eq!(written.escaped(), format!("{backslash}{}", u("1b")));
    // Debug shows the escaped form.
    assert_eq!(
        format!("{written:?}"),
        format!("PluginText({:?})", written.escaped())
    );
}
