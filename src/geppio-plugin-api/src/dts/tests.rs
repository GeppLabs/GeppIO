use alloc::string::String;
use alloc::vec::Vec;

use super::*;

/// The members of the union `name` in `text`.
fn union_members(text: &str, name: &str) -> Vec<String> {
    let start = alloc::format!("    type {name} = ");
    let line = text
        .lines()
        .find(|line| line.starts_with(&start))
        .unwrap_or_else(|| panic!("no union {name}"));
    line[start.len()..]
        .trim_end_matches(';')
        .split(" | ")
        .map(|member| member.trim_matches('"').into())
        .collect()
}

fn names<T: Copy>(all: &[T], name: fn(T) -> &'static str) -> Vec<String> {
    all.iter().map(|item| String::from(name(*item))).collect()
}

#[test]
fn every_union_is_its_enum() {
    let text = render();
    let expected = [
        ("Locale", names(Locale::ALL, Locale::name)),
        ("ErrorCode", names(ErrorCode::ALL, ErrorCode::name)),
        ("DenyReason", names(DenyReason::ALL, DenyReason::name)),
        (
            "InvalidReason",
            names(InvalidReason::ALL, InvalidReason::name),
        ),
        ("Budget", names(Budget::ALL, Budget::name)),
        ("Failure", names(HostFailure::ALL, HostFailure::name)),
        ("CallKind", names(CallKind::ALL, |k| k.kind().name())),
        ("StartReason", names(StartReason::ALL, StartReason::name)),
    ];
    assert_eq!(unions().len(), expected.len());
    for (name, members) in &expected {
        assert_eq!(&union_members(&text, name), members, "{name}");
    }
    // Outside the namespace `Ui`, every `type` line but `Json` is one of the tables'.
    let written = text
        .lines()
        .filter(|line| line.starts_with("    type ") && !line.starts_with("    type Json "))
        .count();
    assert_eq!(written, expected.len());
}

#[test]
fn no_member_of_a_union_is_typed_by_hand() {
    let text = render();
    let typed: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with("    type ") && !line.trim_start().starts_with("/**"))
        .collect();
    for (name, members) in unions() {
        for member in members {
            let quoted = alloc::format!("\"{member}\"");
            assert!(
                !typed.iter().any(|line| line.contains(&quoted)),
                "{name}: {member} typed by hand"
            );
        }
    }
}

#[test]
fn every_method_and_level_appears_once() {
    let text = render();
    for spec in METHODS {
        assert_eq!(text.matches(spec.declaration).count(), 1, "{}", spec.name);
    }
    for (name, _) in budget::DEFAULTS.members() {
        assert_eq!(
            text.matches(&alloc::format!("readonly {name}: number;"))
                .count(),
            1
        );
    }
    for level in LogLevel::ALL {
        let member = alloc::format!(" {}(message: string): void;", level.name());
        assert_eq!(text.matches(&member).count(), 1, "{}", level.name());
    }
}

#[test]
fn every_kind_and_field_of_a_tree_is_declared() {
    use crate::view::kind::{KeyRule, Kind, RESERVED_FIELDS, RESERVED_KINDS};
    let text = render();
    let interface = |word: &str| {
        let start = alloc::format!("Node {{ kind: \"{word}\"; ");
        text.lines().find(|line| line.contains(&start))
    };
    for kind in Kind::ALL {
        let spec = kind.spec();
        let line = interface(kind.word()).unwrap_or_else(|| panic!("{}", kind.word()));
        let key = if spec.key == KeyRule::Optional {
            " key?: string; "
        } else {
            " key: string; "
        };
        assert!(line.contains(key), "{line}");
        for field in spec.fields {
            let mark = if field.required { "" } else { "?" };
            let member = alloc::format!(" {}{mark}: ", field.name);
            assert_eq!(line.matches(&member).count(), 1, "{line}: {}", field.name);
        }
        assert_eq!(
            line.contains(" children"),
            spec.children.is_some(),
            "{line}"
        );
        // A kept name is there only once a minor defined it.
        for reserved in RESERVED_FIELDS {
            let defined = spec.fields.iter().any(|field| field.name == *reserved);
            assert_eq!(
                line.contains(&alloc::format!(" {reserved}")),
                defined,
                "{line}"
            );
        }
    }
    for reserved in RESERVED_KINDS {
        let defined = Kind::parse(reserved).is_some();
        assert_eq!(interface(reserved).is_some(), defined, "{reserved}");
    }
}

#[test]
fn a_field_of_a_later_minor_says_since_when() {
    use crate::view::kind::{Field, Shape};
    let field = |name, since, required| Field {
        name,
        since,
        required,
        shape: Shape::Bool,
    };
    assert_eq!(
        view::fields(&[field("first", 1, true), field("later", 2, false)]),
        "first: boolean; /** @since 1.2 */ later?: boolean;"
    );
}

#[test]
fn the_file_is_deterministic_text() {
    let text = render();
    assert_eq!(text, render());
    assert!(text.starts_with("// geppio-plugin.d.ts: API 1.1. Generated by geppio-plugin-api"));
    assert!(text.ends_with("}\n") && !text.ends_with("\n\n"));
    assert!(!text.contains('\r') && !text.contains('\t'));
    assert!(text.is_ascii());
    let key = alloc::format!(
        "/** Key: 1 to 128 bytes of UTF-8, without control characters, \" or {}. */",
        '\\'
    );
    assert!(text.contains(&key));
    assert!(text.contains(
        "/** Value: not null; at most 65,536 bytes in the host's JSON encoding (enforced by the \
         host). */"
    ));
    assert!(text.contains(
        "/** afterMs and everyMs: 1,000 to 86,400,000. Replaces a timer of the same name \
         (enforced by the host). */"
    ));
    assert!(text.contains(
        "/** Input and result: at most 253,952 bytes each in the host's JSON encoding. */"
    ));
}

/// What a comment states is what the crate enforces, or marked as the host's.
#[test]
fn comments_state_enforced_limits() {
    use crate::id::StorageKey;
    // The key rule the comment states.
    assert!(StorageKey::parse("a").is_ok());
    assert!(StorageKey::parse(&"k".repeat(128)).is_ok());
    assert!(StorageKey::parse("").is_err());
    assert!(StorageKey::parse(&"k".repeat(129)).is_err());
    for refused in ["a\"b", "a\u{1}b", "a\u{7f}b", "a\u{85}b"] {
        assert!(StorageKey::parse(refused).is_err(), "{refused:?}");
    }
    let backslash = alloc::format!("a{}b", '\\');
    assert!(StorageKey::parse(&backslash).is_err());
    // Every comment that states a limit the crate does not enforce says so.
    let text = render();
    for line in text
        .lines()
        .filter(|line| line.trim_start().starts_with("/**"))
    {
        let hosted = line.contains("(enforced by the host)");
        let crate_rule = line.contains("Key: ")
            || line.contains("Input and result")
            || line.contains("Payload: ")
            || line.contains("@since");
        assert!(hosted || crate_rule, "unmarked: {line}");
    }
}
