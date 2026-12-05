use serde::{Deserialize, Serialize};

use super::*;

const SAMPLE: Format = Format {
    kind: "geppio-sample",
    version: 1,
    max_bytes: 256,
};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    kind: String,
    version: u32,
    names: Vec<String>,
    size: f64,
}

#[test]
fn a_record_round_trips_to_the_same_bytes() {
    let text =
        r#"{"kind":"geppio-sample","version":1,"names":["a","é"],"size":0.30000000000000004}"#;
    let record: Sample = read(text, &SAMPLE).unwrap();
    assert_eq!(record.size, 0.1 + 0.2);
    assert_eq!(write(&record).unwrap(), text);
}

#[test]
fn every_refusal_has_its_reason() {
    let read = |text: &str| read::<Sample>(text, &SAMPLE);
    let reason = |text: &str| read(text).unwrap_err();
    assert_eq!(reason(&" ".repeat(257)), FormatError::TooLarge);
    assert_eq!(
        reason(r#"{"kind":"geppio-sample","version":1,"version":1,"names":[],"size":1}"#),
        FormatError::DuplicateKey
    );
    // Keys are compared after decoding escapes, in nested objects too.
    assert_eq!(
        reason(r#"{"kind":"geppio-sample","version":1,"names":[{"a":1,"a":2}],"size":1}"#),
        FormatError::DuplicateKey
    );
    assert_eq!(
        reason(r#"{"kind":"other","version":1,"names":[],"size":1}"#),
        FormatError::WrongKind
    );
    assert_eq!(reason(r#"{"version":1}"#), FormatError::WrongKind);
    assert_eq!(
        reason(r#"{"kind":"geppio-sample","version":2,"names":[],"size":1}"#),
        FormatError::UnsupportedVersion
    );
    assert_eq!(
        reason(r#"{"kind":"geppio-sample","schemaVersion":1}"#),
        FormatError::UnsupportedVersion
    );
    assert_eq!(
        reason(r#"{"kind":"geppio-sample","version":"1","names":[],"size":1}"#),
        FormatError::UnsupportedVersion
    );
    for malformed in [
        "",
        "{",
        "[]",
        r#"{"kind":"geppio-sample","version":1,"names":[],"size":1} x"#,
        r#"{"kind":"geppio-sample","version":1,"names":[]}"#,
        r#"{"kind":"geppio-sample","version":1,"names":[],"size":1,"extra":0}"#,
        r#"{"kind":"geppio-sample","version":1,"names":[1],"size":1}"#,
        r#"{"kind":"geppio-sample","version":1,"names":[],"size":1e400}"#,
    ] {
        assert!(
            matches!(read(malformed), Err(FormatError::Malformed(_))),
            "{malformed}"
        );
    }
}

#[test]
fn nesting_is_bounded() {
    let deep = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    assert_eq!(check_shape(&deep(MAX_DEPTH)), Ok(()));
    assert_eq!(check_shape(&deep(MAX_DEPTH + 1)), Err(FormatError::TooDeep));
    let objects = |n: usize| format!("{}1{}", r#"{"a":"#.repeat(n), "}".repeat(n));
    assert_eq!(check_shape(&objects(MAX_DEPTH)), Ok(()));
    assert_eq!(
        check_shape(&objects(MAX_DEPTH + 1)),
        Err(FormatError::TooDeep)
    );
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Left,
    Right,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shaped {
    kind: String,
    version: u32,
    side: Side,
    at: Point,
}

#[test]
fn a_value_is_read_only_in_the_form_it_is_written() {
    let shaped = |side: &str, at: &str| {
        format!(r#"{{"kind":"geppio-sample","version":1,"side":{side},"at":{at}}}"#)
    };
    let read = |text: &str| read::<Shaped>(text, &SAMPLE);
    assert!(read(&shaped(r#""left""#, r#"{"x":1,"y":2.5}"#)).is_ok());
    // A record given as an array, a name given as an object: refused.
    for text in [
        shaped(r#""left""#, "[1,2.5]"),
        shaped(r#"{"left":null}"#, r#"{"x":1,"y":2.5}"#),
    ] {
        assert!(
            matches!(read(&text), Err(FormatError::Malformed(_))),
            "{text}"
        );
    }
    // The envelope's fields may come in any order; the writer puts them first.
    let moved = r#"{"side":"right","at":{"y":0,"x":0},"version":1,"kind":"geppio-sample"}"#;
    let record = read(moved).unwrap();
    assert_eq!(
        write(&record).unwrap(),
        r#"{"kind":"geppio-sample","version":1,"side":"right","at":{"x":0.0,"y":0.0}}"#
    );
}

#[test]
fn a_lenient_read_takes_what_it_knows() {
    #[derive(Debug, Default, PartialEq, Deserialize)]
    #[serde(default)]
    struct Loose {
        names: Vec<String>,
    }
    let text = r#"{"kind":"geppio-sample","version":1,"other":true}"#;
    assert_eq!(read_lenient::<Loose>(text, &SAMPLE), Ok(Loose::default()));
    assert_eq!(
        read_lenient::<Loose>(r#"{"kind":"geppio-sample","version":2}"#, &SAMPLE),
        Err(FormatError::UnsupportedVersion)
    );
}
