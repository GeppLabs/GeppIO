use geppio_plugin_api::view::Lines::{Many, One};

use super::*;
use crate::testkit::{a_flag, a_text, bind, set};

fn read(values: &Values, field: &str, lines: Lines) -> Option<String> {
    let words = values.text(&bind(field), lines)?;
    Some(words.text().to_string())
}

#[test]
fn a_value_is_read_by_the_place_that_shows_it() {
    let values = set(
        &Values::default(),
        &[("busy", a_flag(true)), ("text", a_text("a\nb"))],
    );
    assert!(values.flag(&bind("status.busy")));
    assert_eq!(read(&values, "status.text", One).as_deref(), Some("a b"));
    assert_eq!(read(&values, "status.text", Many).as_deref(), Some("a\nb"));
}

#[test]
fn a_value_that_is_not_set_or_is_of_the_other_type_is_none() {
    let values = set(
        &Values::default(),
        &[
            ("busy", a_text("true")),
            ("text", a_flag(true)),
            ("off", a_flag(false)),
        ],
    );
    for flag in ["status.busy", "status.off", "status.none", "other.busy"] {
        assert!(!values.flag(&bind(flag)), "{flag}");
    }
    for text in ["status.text", "status.none", "other.text"] {
        assert_eq!(read(&values, text, One), None, "{text}");
    }
}

#[test]
fn a_change_sets_and_removes_fields_and_leaves_the_others() {
    let before = set(
        &Values::default(),
        &[("a", a_text("1")), ("b", a_text("2"))],
    );
    let after = set(&before, &[("a", None), ("c", a_text("3"))]);
    let all =
        |values: &Values| ["status.a", "status.b", "status.c"].map(|own| read(values, own, One));
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(all(&after), [None, some("2"), some("3")]);
    assert_eq!(
        all(&before),
        [some("1"), some("2"), None],
        "what was handed over stays"
    );
    let empty = set(&after, &[("b", None), ("c", None)]);
    assert_eq!(empty, Values::default(), "a source without fields is none");
}

/// What a plugin set of many sources at once is taken as it would be one source after another.
#[test]
fn a_change_of_several_sources_sets_each() {
    let before = set(&Values::default(), &[("a", a_text("1"))]);
    let source = |name: &str| Name::parse_endpoint(name).unwrap();
    let field = |name: &str| FieldName::parse(name).unwrap();
    let changes = BTreeMap::from([
        (source("other"), UiValues::from([(field("a"), a_text("2"))])),
        (source("status"), UiValues::from([(field("a"), None)])),
    ]);
    let after = before.with(&changes);
    assert_eq!(read(&after, "other.a", One).as_deref(), Some("2"));
    assert_eq!(read(&after, "status.a", One), None);
}

#[test]
fn only_a_value_that_is_read_makes_a_difference() {
    let before = set(
        &Values::default(),
        &[("a", a_text("1")), ("b", a_text("2"))],
    );
    let after = set(&before, &[("a", a_text("9"))]);
    assert!(before.differs(&after, &[bind("status.b"), bind("status.a")]));
    assert!(!before.differs(&after, &[bind("status.b")]));
    assert!(!before.differs(&after, &[]));
    // Fields are looked at only where a source is another one, but there each of them is.
    let far = [bind("other.b"), bind("status.c"), bind("status.a")];
    assert!(before.differs(&after, &far));
    assert!(!before.differs(&after, &far[..2]));
    let same = set(&before, &[("a", a_text("1"))]);
    assert!(!before.differs(&same, &[bind("status.a")]));
}
