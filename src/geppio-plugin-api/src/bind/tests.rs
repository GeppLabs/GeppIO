use alloc::format;
use alloc::string::ToString;

use super::*;

#[test]
fn a_binding_splits_at_the_last_dot() {
    for (text, source, field) in [
        ("status.text", "status", "text"),
        ("a.b.c.d.e", "a.b.c.d", "e"),
        ("chat-1.last-line", "chat-1", "last-line"),
    ] {
        let binding = Binding::parse(text).unwrap();
        assert_eq!(binding.source().as_str(), source, "{text}");
        assert_eq!(binding.field().as_str(), field, "{text}");
        assert_eq!(binding.to_string(), text);
    }
    for refused in [
        "",
        "status",
        ".text",
        "status.",
        "status..text",
        "Status.text",
        "status.Text",
        "status.last_line",
        "status.text ",
        "a.b.c.d.e.f",
    ] {
        assert_eq!(
            Binding::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
}

#[test]
fn a_source_is_never_the_hosts() {
    for reserved in ["geppio.theme", "geppio.theme.name"] {
        assert_eq!(
            Binding::parse(reserved),
            Err(GrammarProblem::Reserved),
            "{reserved}"
        );
    }
    // Only the whole first segment of the source.
    for own in ["geppios.theme", "status.geppio", "own.geppio.name"] {
        assert!(Binding::parse(own).is_ok(), "{own}");
    }
}

#[test]
fn the_longest_binding_is_the_longest_name_and_the_longest_field() {
    let source = format!("{}.{}", "a".repeat(32), "b".repeat(31));
    let field = "c".repeat(32);
    assert!(Binding::parse(&format!("{source}.{field}")).is_ok());
    assert!(Binding::parse(&format!("{source}b.{field}")).is_err());
    assert!(Binding::parse(&format!("{source}.{field}c")).is_err());
}
