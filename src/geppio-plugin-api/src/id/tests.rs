use alloc::format;
use alloc::string::String;

use super::*;

#[test]
fn a_plugin_id_is_two_to_four_lowercase_segments() {
    for valid in ["a.b", "acme.notes", "a1.b-2.c3.d4", "x9-y.z"] {
        assert!(PluginId::parse(valid).is_ok(), "{valid}");
    }
    for refused in [
        "acme",
        "Acme.Notes",
        "acme..notes",
        "acme.notes-",
        "acme.-notes",
        "acme.no--tes",
        ".acme",
        "acme.",
        "1acme.notes",
        "acme.notes.a.b.c",
        "acme_notes.x",
        "acme.nótes",
        "acme.notes ",
        "аcme.notes",
        "",
    ] {
        assert_eq!(
            PluginId::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
    // 3 to 64 bytes; each segment at most 32.
    let segment = "a".repeat(32);
    assert!(PluginId::parse(&format!("{segment}.{}", "b".repeat(31))).is_ok());
    assert!(PluginId::parse(&format!("{segment}.{}", "b".repeat(32))).is_err());
    assert_eq!(
        PluginId::parse(&format!("{}.b", "a".repeat(33))),
        Err(GrammarProblem::Form)
    );
    let at_limit = format!("{segment}.{}.c", "b".repeat(29));
    assert_eq!(at_limit.len(), 64);
    assert!(PluginId::parse(&at_limit).is_ok());
    let past = format!("{segment}.{}.c", "b".repeat(30));
    assert_eq!(PluginId::parse(&past), Err(GrammarProblem::Form));
}

#[test]
fn the_host_and_official_prefixes_are_reserved() {
    for reserved in [
        "geppio.notes",
        "gepplabs.notes",
        "geppio.a.b",
        "gepplabs.x.y.z",
    ] {
        assert_eq!(
            PluginId::parse(reserved),
            Err(GrammarProblem::Reserved),
            "{reserved}"
        );
    }
    // Only the whole first segment.
    for other in [
        "geppios.notes",
        "acme.geppio",
        "gepplab.notes",
        "geppio-x.notes",
    ] {
        assert!(PluginId::parse(other).is_ok(), "{other}");
    }
}

#[test]
fn a_publisher_is_local_or_a_key_fingerprint() {
    let hex = "0123456789abcdef".repeat(4);
    assert_eq!(Publisher::parse("local"), Ok(Publisher::Local));
    let key = Publisher::parse(&format!("key:{hex}")).unwrap();
    assert_eq!(key.to_string(), format!("key:{hex}"));
    assert_eq!(Publisher::parse("official"), Err(GrammarProblem::Reserved));
    for refused in [
        String::from("Local"),
        String::from("local "),
        String::from("key:"),
        format!("key:{}", hex.to_uppercase()),
        format!("key:{}", &hex[1..]),
        format!("key:{hex}0"),
        format!("KEY:{hex}"),
        format!("key:{}g", &hex[1..]),
        String::from("Official"),
    ] {
        assert_eq!(
            Publisher::parse(&refused),
            Err(GrammarProblem::Form),
            "{refused}"
        );
    }
}

#[test]
fn a_name_is_one_to_four_segments_and_an_endpoint_name_is_not_the_hosts() {
    for valid in ["a", "notes.search", "a.b.c.d", "x-1"] {
        assert!(Name::parse(valid).is_ok(), "{valid}");
        assert!(Name::parse_endpoint(valid).is_ok(), "{valid}");
    }
    for refused in ["", "a.b.c.d.e", "Notes", "a..b", "a.", "a b", "a_b"] {
        assert_eq!(
            Name::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
    let long = format!("{}.{}", "a".repeat(32), "b".repeat(31));
    assert!(Name::parse(&long).is_ok());
    assert!(Name::parse(&format!("{long}.c")).is_err());
    // A timer may be called `geppio.x`; an endpoint may not.
    assert!(Name::parse("geppio.tick").is_ok());
    assert_eq!(
        Name::parse_endpoint("geppio.tick"),
        Err(GrammarProblem::Reserved)
    );
    assert_eq!(
        Name::parse_endpoint("geppio"),
        Err(GrammarProblem::Reserved)
    );
}

#[test]
fn a_storage_key_is_data_without_controls() {
    for valid in [
        "a",
        "notes/2026-12-05",
        "../x",
        "nótula",
        "\u{1f600}",
        "__proto__",
        " ",
    ] {
        assert!(StorageKey::parse(valid).is_ok(), "{valid:?}");
    }
    for refused in [
        "", "a\u{0}b", "a\nb", "\u{1f}", "\u{7f}", "\u{80}", "\u{9f}",
    ] {
        assert_eq!(
            StorageKey::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
    assert!(StorageKey::parse(&"a".repeat(128)).is_ok());
    assert!(StorageKey::parse(&"a".repeat(129)).is_err());
    // Bytes of UTF-8, not characters: 32 four-byte characters are 128 bytes.
    assert!(StorageKey::parse(&"\u{1f600}".repeat(32)).is_ok());
    assert!(StorageKey::parse(&format!("a{}", "\u{1f600}".repeat(32))).is_err());
    // U+00A0 is not a control.
    assert!(StorageKey::parse("\u{a0}").is_ok());
}

#[test]
fn an_entry_path_is_a_plain_relative_script() {
    for valid in [
        "main.js",
        "dist/notes.js",
        "a/b/c/d.js",
        "x.min.js",
        "my_plugin-1.js",
        "0.js",
    ] {
        assert!(EntryPath::parse(valid).is_ok(), "{valid}");
    }
    for refused in [
        "../main.js",
        "dist\\main.js",
        "/main.js",
        "con.js",
        "main.mjs",
        "Main.js",
        "a/b/c/d/e.js",
        "main",
        "main.js/",
        "dist//main.js",
        "./main.js",
        "dist/../main.js",
        "a..b.js",
        "dist./main.js",
        ".main.js",
        "-main.js",
        "main.js ",
        "c:main.js",
        "main.JS",
        "nul/main.js",
        "com1.js",
        "lpt9.x.js",
        "aux/a.js",
        "prn.js",
        "com0.js",
        "lpt0/a.js",
    ] {
        assert_eq!(
            EntryPath::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
    // A device name only before the first dot of a segment; `com10` is not one.
    for valid in ["console.js", "com10.js", "lpt.js", "x.con.js"] {
        assert!(EntryPath::parse(valid).is_ok(), "{valid}");
    }
    let long = format!("{}.js", "a".repeat(125));
    assert!(EntryPath::parse(&long).is_ok());
    assert!(EntryPath::parse(&format!("a{long}")).is_err());
    let entry = EntryPath::parse("a/b.js").unwrap();
    let segments: alloc::vec::Vec<&str> = entry.segments().collect();
    assert_eq!(segments, ["a", "b.js"]);
}

#[test]
fn a_capability_name_is_one_to_three_lowercase_segments() {
    for valid in ["storage", "budget.memory", "net.fetch.unlisted", "a1.b2"] {
        assert!(is_capability_name(valid), "{valid}");
    }
    for refused in [
        "",
        "a.b.c.d",
        "Storage",
        "net-fetch",
        "1a",
        "a..b",
        "a.",
        "ui.surface ",
    ] {
        assert!(!is_capability_name(refused), "{refused:?}");
    }
    assert!(is_capability_name(&"a".repeat(32)));
    assert!(!is_capability_name(&"a".repeat(33)));
}
