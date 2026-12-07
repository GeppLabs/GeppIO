use serde::{Deserialize, Serialize};
use serde_json::json;

use super::*;

/// The JSON escape of the UTF-16 unit `hex` (four hexadecimal digits): a backslash, `u` and
/// the digits.
fn escape(hex: &str) -> String {
    format!("{}u{hex}", '\\')
}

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
        reason(&format!(
            r#"{{"kind":"geppio-sample","version":1,"names":[{{"a":1,"{}":2}}],"size":1}}"#,
            escape("0061")
        )),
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

#[test]
fn the_steps_of_a_read_can_be_taken_one_by_one() {
    let text = r#"{"kind":"geppio-sample","version":1,"names":["a"],"size":2}"#;
    let value = read_value(text, &SAMPLE).unwrap();
    assert_eq!(value["names"], json!(["a"]));
    let record: Sample = read_record(&value).unwrap();
    assert_eq!(record, read::<Sample>(text, &SAMPLE).unwrap());
    // The envelope is checked without the record; the record step alone checks the fields.
    let extra = r#"{"kind":"geppio-sample","version":1,"other":0}"#;
    assert!(read_value(extra, &SAMPLE).is_ok());
    let value = read_value(extra, &SAMPLE).unwrap();
    assert!(matches!(
        read_record::<Sample>(&value),
        Err(FormatError::Malformed(_))
    ));
    assert_eq!(
        read_value(r#"{"kind":"geppio-sample","version":1.0}"#, &SAMPLE),
        Err(FormatError::UnsupportedVersion)
    );
    assert_eq!(
        read_value(r#"{"kind":null,"version":1}"#, &SAMPLE),
        Err(FormatError::WrongKind)
    );
}

/// The limits a protocol frame is read with, small enough to test both edges.
const FRAME: ShapeLimits = ShapeLimits {
    depth: 3,
    values: 6,
};

#[test]
fn the_values_of_a_document_are_counted() {
    // Every scalar, array and object counts, the document itself included; keys do not.
    assert_eq!(
        parse_with(r#"{"a":[1,2],"b":{"c":null}}"#, FRAME),
        Ok(json!({"a": [1, 2], "b": {"c": null}}))
    );
    assert_eq!(
        check_shape_with(r#"{"a":[1,2],"b":{"c":null},"d":true}"#, FRAME),
        Err(FormatError::TooManyValues)
    );
    assert_eq!(check_shape_with("[1,2,3,4,5]", FRAME), Ok(()));
    assert_eq!(
        check_shape_with("[1,2,3,4,5,6]", FRAME),
        Err(FormatError::TooManyValues)
    );
    // A stored file counts no values.
    let many = format!("[{}0]", "0,".repeat(10_000));
    assert_eq!(check_shape(&many), Ok(()));
}

#[test]
fn the_depth_of_a_document_is_its_own_limit() {
    let deep = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    assert_eq!(check_shape_with(&deep(3), FRAME), Ok(()));
    assert_eq!(check_shape_with(&deep(4), FRAME), Err(FormatError::TooDeep));
    // A scalar at the deepest level is no deeper.
    assert_eq!(check_shape_with(r#"{"a":{"b":[1]}}"#, FRAME), Ok(()));
    assert_eq!(
        check_shape_with(r#"{"a":{"b":[[]]}}"#, FRAME),
        Err(FormatError::TooDeep)
    );
}

#[test]
fn the_value_read_is_the_text_checked() {
    let text = format!(
        r#"{{"s":"a\"b{}","n":-1,"u":18446744073709551615,"f":0.5,"z":-0,"t":[true,false,null]}}"#,
        escape("00e9")
    );
    let value = parse_with(&text, ShapeLimits::STORED).unwrap();
    assert_eq!(value["s"], json!("a\"bé"));
    assert_eq!(value["n"], json!(-1));
    assert_eq!(value["u"], json!(u64::MAX));
    assert_eq!(value["f"], json!(0.5));
    assert_eq!(value["t"], json!([true, false, null]));
    // `-0` is a number like any other, read as the float it is.
    assert!(value["z"].is_f64());
    for refused in [
        "1e400",
        "-1e400",
        r#""\ud800""#,
        r#""\udc00x""#,
        "NaN",
        "Infinity",
        "01",
        "[1,]",
        r#"{"a":1,}"#,
        "\u{feff}{}",
        "{} {}",
        "'a'",
    ] {
        assert!(
            matches!(
                parse_with(refused, ShapeLimits::STORED),
                Err(FormatError::Malformed(_))
            ),
            "{refused}"
        );
    }
}

/// The JSON library's private marker for a raw value: in that library's own value type, an
/// object whose first key is this one stands for the JSON text in its string.
const RAW_VALUE_KEY: &str = "$serde_json::private::RawValue";

#[test]
fn the_raw_value_marker_is_an_ordinary_key() {
    // Whatever features the JSON library was built with, the walk reads the marker as a key
    // and its string as a string: the value is exactly the text checked.
    let spelled = format!("$serde_json::private::RawValu{}", escape("0065"));
    for key in [RAW_VALUE_KEY, spelled.as_str()] {
        let text = format!(r#"{{"{key}":"[1,2]"}}"#);
        assert_eq!(
            parse_with(&text, ShapeLimits::STORED),
            Ok(json!({RAW_VALUE_KEY: "[1,2]"})),
            "{text}"
        );
    }
    // In a file it is a field the record does not know: refused by the typed record.
    let forged = format!(
        r#"{{"kind":"geppio-sample","version":1,"names":[],"size":1,"{RAW_VALUE_KEY}":"{{}}"}}"#
    );
    assert!(matches!(
        read::<Sample>(&forged, &SAMPLE),
        Err(FormatError::Malformed(_))
    ));
    // A whole file hidden in the marker's string is not read as that file.
    let hidden = format!(
        r#"{{"{RAW_VALUE_KEY}":"{{\"kind\":\"geppio-sample\",\"version\":1,\"names\":[],\"size\":1}}"}}"#
    );
    assert_eq!(
        read::<Sample>(&hidden, &SAMPLE),
        Err(FormatError::WrongKind)
    );
    // Nor is an envelope field hidden in one.
    let kind = format!(
        r#"{{"kind":{{"{RAW_VALUE_KEY}":"\"geppio-sample\""}},"version":1,"names":[],"size":1}}"#
    );
    assert_eq!(read::<Sample>(&kind, &SAMPLE), Err(FormatError::WrongKind));
    // Repeated keys and nesting inside the marker's string are text, never parsed.
    let repeated = format!(r#"{{"{RAW_VALUE_KEY}":"{{\"a\":1,\"a\":2}}"}}"#);
    assert_eq!(
        parse_with(&repeated, ShapeLimits::STORED),
        Ok(json!({RAW_VALUE_KEY: r#"{"a":1,"a":2}"#}))
    );
    let nested = format!(
        r#"{{"{RAW_VALUE_KEY}":"{}{}"}}"#,
        "[".repeat(100_000),
        "]".repeat(100_000)
    );
    assert_eq!(check_shape_with(&nested, FRAME), Ok(()));
}

#[test]
fn deep_nesting_is_refused_by_the_walk_before_it_recurses() {
    // Far deeper than any stack could hold if each level were descended: the walk refuses at
    // the first level past its limit, as its own `TooDeep`, not the parser's recursion limit.
    let arrays = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(check_shape(&arrays), Err(FormatError::TooDeep));
    assert_eq!(check_shape_with(&arrays, FRAME), Err(FormatError::TooDeep));
    let objects = format!("{}1{}", r#"{"a":"#.repeat(100_000), "}".repeat(100_000));
    assert_eq!(check_shape(&objects), Err(FormatError::TooDeep));
    // Unclosed: refused at the limit, never read to the end.
    assert_eq!(check_shape(&"[".repeat(100_000)), Err(FormatError::TooDeep));
    // Nesting through the marker's objects is ordinary nesting.
    let markers = format!(
        "{}1{}",
        format!(r#"{{"{RAW_VALUE_KEY}":"#).repeat(MAX_DEPTH + 1),
        "}".repeat(MAX_DEPTH + 1)
    );
    assert_eq!(check_shape(&markers), Err(FormatError::TooDeep));
}

#[test]
fn every_error_has_a_fixed_message() {
    for (error, message) in [
        (FormatError::TooLarge, "File too large"),
        (FormatError::DuplicateKey, "Duplicate key"),
        (FormatError::TooDeep, "Nested too deeply"),
        (FormatError::TooManyValues, "Too many values"),
        (FormatError::WrongKind, "Another kind of file"),
        (FormatError::UnsupportedVersion, "Unsupported version"),
        (FormatError::Malformed("x".to_owned()), "Malformed file"),
    ] {
        assert_eq!(error.message(), message);
    }
    assert_eq!(
        FormatError::Malformed("x".to_owned()).to_string(),
        "Malformed file: x"
    );
}
