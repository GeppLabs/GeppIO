use alloc::string::String;
use alloc::vec::Vec;

use serde_json::json;

use super::*;
use crate::error::GrammarProblem;

fn plain(value: Value) -> Plain {
    Plain::from_host_value(value).unwrap()
}

fn scope(kind: ScopeKind, value: Value) -> Scope {
    Scope::parse(kind, &plain(value)).unwrap()
}

fn problem_of(kind: ScopeKind, value: Value) -> (String, ManifestProblem) {
    match Scope::parse(kind, &plain(value)) {
        Err(ApiError::Manifest { path, problem }) => (path.as_str().into(), problem),
        other => panic!("expected a problem, got {other:?}"),
    }
}

#[test]
fn a_budget_scope_is_one_integer_in_its_range() {
    assert_eq!(
        scope(ScopeKind::Memory, json!({"memoryMiB": 33})).view(),
        ScopeView::Memory(33)
    );
    assert_eq!(
        scope(ScopeKind::Memory, json!({"memoryMiB": 128})).view(),
        ScopeView::Memory(128)
    );
    assert_eq!(
        scope(ScopeKind::Time, json!({"eventMs": 2001})).view(),
        ScopeView::Time(2001)
    );
    assert_eq!(
        scope(ScopeKind::Time, json!({"eventMs": 10000})).view(),
        ScopeView::Time(10000)
    );
    assert_eq!(
        scope(ScopeKind::Storage, json!({"storageMiB": 64})).view(),
        ScopeView::Storage(64)
    );
    let range = ManifestProblem::Range;
    let malformed = ManifestProblem::Malformed;
    for (kind, value, expected) in [
        (
            ScopeKind::Memory,
            json!({"memoryMiB": 32}),
            ("/memoryMiB", range),
        ),
        (
            ScopeKind::Memory,
            json!({"memoryMiB": 129}),
            ("/memoryMiB", range),
        ),
        (
            ScopeKind::Memory,
            json!({"memoryMiB": -1}),
            ("/memoryMiB", range),
        ),
        (
            ScopeKind::Memory,
            json!({"memoryMiB": 64.0}),
            ("/memoryMiB", malformed),
        ),
        (
            ScopeKind::Memory,
            json!({"memoryMiB": "64"}),
            ("/memoryMiB", malformed),
        ),
        (
            ScopeKind::Memory,
            json!({"memoryMiB": 64, "x": 1}),
            ("", malformed),
        ),
        (ScopeKind::Memory, json!({"eventMs": 3000}), ("", malformed)),
        (ScopeKind::Memory, json!({}), ("", malformed)),
        (ScopeKind::Memory, json!(null), ("", malformed)),
        (ScopeKind::Memory, json!([64]), ("", malformed)),
        (
            ScopeKind::Time,
            json!({"eventMs": 2000}),
            ("/eventMs", range),
        ),
        (
            ScopeKind::Time,
            json!({"eventMs": 10001}),
            ("/eventMs", range),
        ),
        (
            ScopeKind::Storage,
            json!({"storageMiB": 1}),
            ("/storageMiB", range),
        ),
        (
            ScopeKind::Storage,
            json!({"storageMiB": 65}),
            ("/storageMiB", range),
        ),
        (
            ScopeKind::None,
            json!({}),
            ("", ManifestProblem::ScopeNotAllowed),
        ),
        (
            ScopeKind::Access,
            json!({"access": "execute"}),
            ("/access", ManifestProblem::Unknown),
        ),
        (
            ScopeKind::Access,
            json!({"access": 1}),
            ("/access", malformed),
        ),
    ] {
        assert_eq!(
            problem_of(kind, value.clone()),
            (expected.0.into(), expected.1),
            "{value}"
        );
    }
}

#[test]
fn scopes_of_different_kinds_are_never_within() {
    let all = [
        scope(ScopeKind::Memory, json!({"memoryMiB": 64})),
        scope(ScopeKind::Time, json!({"eventMs": 3000})),
        scope(ScopeKind::Storage, json!({"storageMiB": 4})),
        scope(
            ScopeKind::Origins,
            json!({"origins": ["https://a.example.com"]}),
        ),
        scope(ScopeKind::Prefixes, json!({"paths": ["."]})),
        scope(ScopeKind::Access, json!({"access": "write"})),
    ];
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate() {
            assert_eq!(a.within(b), i == j, "{a:?} within {b:?}");
        }
        assert_eq!(Scope::parse(a.kind(), &plain(a.to_json())).as_ref(), Ok(a));
    }
}

#[test]
fn within_follows_each_grammar() {
    let memory = |n: u64| scope(ScopeKind::Memory, json!({ "memoryMiB": n }));
    assert!(memory(64).within(&memory(64)));
    assert!(memory(64).within(&memory(65)));
    assert!(!memory(65).within(&memory(64)));
    let read = scope(ScopeKind::Access, json!({"access": "read"}));
    let write = scope(ScopeKind::Access, json!({"access": "write"}));
    assert!(read.within(&write) && read.within(&read) && write.within(&write));
    assert!(!write.within(&read));
    let paths = |p: &[&str]| scope(ScopeKind::Prefixes, json!({ "paths": p }));
    assert!(paths(&["src/a"]).within(&paths(&["src"])));
    assert!(paths(&["src/a", "docs"]).within(&paths(&["src", "docs"])));
    assert!(paths(&["src"]).within(&paths(&["."])));
    assert!(!paths(&["."]).within(&paths(&["src"])));
    assert!(!paths(&["Src/a"]).within(&paths(&["src"])));
    assert!(!paths(&["srcx"]).within(&paths(&["src"])));
    assert!(!paths(&["src"]).within(&paths(&["src/a"])));
}

#[test]
fn an_origin_has_one_spelling() {
    for valid in [
        "https://example.com",
        "https://api.example.com",
        "https://a.b.c.example.org:8443",
        "https://xn--bcher-kva.example",
        "https://example.xn--p1ai",
        "https://1-2.example.com",
        "https://example.com:1",
        "https://example.com:65535",
    ] {
        assert!(Origin::parse(valid).is_ok(), "{valid}");
    }
    for refused in [
        "http://example.com",
        "HTTPS://example.com",
        "https://Example.com",
        "https://example.com/",
        "https://example.com/a",
        "https://example.com?x",
        "https://example.com#x",
        "https://user@example.com",
        "https://example.com.",
        "https://example.com:443",
        "https://example.com:0",
        "https://example.com:080",
        "https://example.com:65536",
        "https://example.com:",
        "https://example",
        "https://1.2.3.4",
        "https://[::1]",
        "https://-a.example.com",
        "https://a-.example.com",
        "https://a..example.com",
        "https://ab--c.example.com",
        "https://bücher.example",
        "https://example.c",
        "https://example.c0m",
        "https://xn--.example",
        "https://example.com:8443:1",
        " https://example.com",
    ] {
        assert_eq!(
            Origin::parse(refused),
            Err(GrammarProblem::Form),
            "{refused}"
        );
    }
    for special in [
        "https://foo.localhost",
        "https://printer.local",
        "https://a.internal",
        "https://a.alt",
        "https://in-addr.arpa",
        "https://a.test",
        "https://a.invalid",
        "https://abc.onion",
    ] {
        assert_eq!(
            Origin::parse(special),
            Err(GrammarProblem::Reserved),
            "{special}"
        );
    }
    let label = "a".repeat(63);
    assert!(Origin::parse(&format!("https://{label}.com")).is_ok());
    assert!(Origin::parse(&format!("https://a{label}.com")).is_err());
    // A host of 253 bytes, then 254.
    let host = |last: usize| format!("{label}.{label}.{label}.{}.com", "a".repeat(last));
    assert_eq!(host(57).len(), 253);
    assert!(Origin::parse(&format!("https://{}", host(57))).is_ok());
    assert_eq!(
        Origin::parse(&format!("https://{}", host(58))),
        Err(GrammarProblem::Form)
    );
}

#[test]
fn origin_and_prefix_lists_are_bounded_and_distinct() {
    let origins: Vec<String> = (0..17)
        .map(|i| format!("https://h{i}.example.com"))
        .collect();
    assert!(
        Scope::parse(
            ScopeKind::Origins,
            &plain(json!({"origins": &origins[..16]}))
        )
        .is_ok()
    );
    assert_eq!(
        problem_of(ScopeKind::Origins, json!({"origins": origins})),
        ("/origins".into(), ManifestProblem::TooMany { max: 16 })
    );
    assert_eq!(
        problem_of(ScopeKind::Origins, json!({"origins": []})),
        ("/origins".into(), ManifestProblem::Range)
    );
    assert_eq!(
        problem_of(
            ScopeKind::Origins,
            json!({"origins": ["https://a.example.com", "https://a.example.com"]})
        ),
        ("/origins/1".into(), ManifestProblem::Duplicate)
    );
    assert_eq!(
        problem_of(
            ScopeKind::Origins,
            json!({"origins": ["https://a.example.com", 1]})
        ),
        ("/origins/1".into(), ManifestProblem::Malformed)
    );
    assert_eq!(
        problem_of(
            ScopeKind::Origins,
            json!({"origins": ["https://localhost.test"]})
        ),
        ("/origins/0".into(), ManifestProblem::Reserved)
    );
    assert_eq!(
        problem_of(ScopeKind::Prefixes, json!({"paths": ["src", "src/a"]})),
        ("/paths/1".into(), ManifestProblem::Conflict)
    );
    assert_eq!(
        problem_of(ScopeKind::Prefixes, json!({"paths": ["src/a", "."]})),
        ("/paths/1".into(), ManifestProblem::Conflict)
    );
    assert_eq!(
        problem_of(ScopeKind::Prefixes, json!({"paths": ["a", "a"]})),
        ("/paths/1".into(), ManifestProblem::Duplicate)
    );
    assert!(
        Scope::parse(
            ScopeKind::Prefixes,
            &plain(json!({"paths": ["src", "Src"]}))
        )
        .is_ok()
    );
}

#[test]
fn a_prefix_names_folders_below_the_project() {
    for valid in [".", "src", "src/a b", "docs/ünï", "a/.hidden", "a/b..c"] {
        assert!(Prefix::parse(valid).is_ok(), "{valid}");
    }
    for refused in [
        "", "/", "/src", "src/", "src//a", "..", "src/..", "./src", "a/.", "a.", "a ", "a\\b",
        "a:b", "a*", "a?", "a\"b", "a<b", "a>b", "a|b", "a\u{0}b", "a\u{7f}", "a\u{85}",
    ] {
        assert_eq!(
            Prefix::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
    let names: Vec<&str> = core::iter::repeat_n("a", 32).collect();
    assert!(Prefix::parse(&names.join("/")).is_ok());
    let names: Vec<&str> = core::iter::repeat_n("a", 33).collect();
    assert!(Prefix::parse(&names.join("/")).is_err());
    assert!(Prefix::parse(&"a".repeat(1024)).is_ok());
    assert!(Prefix::parse(&"a".repeat(1025)).is_err());
    assert_eq!(Prefix::parse(".").unwrap().text(), ".");
    assert_eq!(Prefix::parse("a/b").unwrap().names(), ["a", "b"]);
}

#[test]
fn a_prefix_name_holds_no_character_a_display_text_refuses() {
    // Invisible, format, direction, private-use and the host's quotation marks: a grant shows
    // exactly what is stored.
    for code in [
        0x200b, 0x202e, 0x2066, 0xfeff, 0xe000, 0x0600, 0x06dd, 0x110bd, 0x13430, 0xad, 0x201c,
        0x201d, 0x00ab, 0x00bb, 0x2039, 0x300c, 0xff02, 0xfffd,
    ] {
        let character = char::from_u32(code).unwrap();
        let text = alloc::format!("src/a{character}b");
        assert_eq!(
            Prefix::parse(&text),
            Err(GrammarProblem::Form),
            "U+{code:04X}"
        );
        assert!(crate::text::refused(character), "U+{code:04X}");
    }
    // Every character a display text refuses is refused in a name, and nothing else is (`/`
    // separates names).
    for code in (0..0x3_0000u32).step_by(7).chain([0x2019, 0x00e9, 0x0300]) {
        let Some(character) = char::from_u32(code) else {
            continue;
        };
        let text = alloc::format!("a{character}b");
        let forbidden = character.is_control() || "\\:*?\"<>|".contains(character);
        assert_eq!(
            Prefix::parse(&text).is_err(),
            forbidden || crate::text::refused(character),
            "U+{code:04X}"
        );
    }
}

#[test]
fn a_scope_is_written_as_it_was_read() {
    let origins = scope(
        ScopeKind::Origins,
        json!({"origins": ["https://b.example.com", "https://a.example.com"]}),
    );
    assert_eq!(
        serde_json::to_string(&origins).unwrap(),
        r#"{"origins":["https://b.example.com","https://a.example.com"]}"#
    );
    assert_eq!(origins.kind(), ScopeKind::Origins);
    let ScopeView::Origins(list) = origins.view() else {
        panic!("origins");
    };
    assert_eq!(list.len(), 2);
}
