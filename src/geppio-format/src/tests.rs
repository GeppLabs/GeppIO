use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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

const LOOSE: LenientFormat = LenientFormat {
    kind: "geppio-sample",
    version: 1,
    max_bytes: 256,
};

/// No limit but the depth of a file.
const OPEN: ShapeLimits = ShapeLimits::file(usize::MAX);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    kind: String,
    version: u32,
    names: Vec<String>,
    size: f64,
}

fn parsed(text: &str, limits: ShapeLimits) -> Result<Value, FormatError> {
    parse_with(text, limits).map(|document| document.value().clone())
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
    assert_eq!(check_shape_with(&deep(MAX_DEPTH), OPEN), Ok(()));
    assert_eq!(
        check_shape_with(&deep(MAX_DEPTH + 1), OPEN),
        Err(FormatError::TooDeep)
    );
    let objects = |n: usize| format!("{}1{}", r#"{"a":"#.repeat(n), "}".repeat(n));
    assert_eq!(check_shape_with(&objects(MAX_DEPTH), OPEN), Ok(()));
    assert_eq!(
        check_shape_with(&objects(MAX_DEPTH + 1), OPEN),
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
    assert_eq!(read_lenient::<Loose>(text, &LOOSE), Ok(Loose::default()));
    assert_eq!(
        read_lenient::<Loose>(r#"{"kind":"geppio-sample","version":2}"#, &LOOSE),
        Err(FormatError::UnsupportedVersion)
    );
    assert_eq!(
        read_lenient::<Loose>(&" ".repeat(257), &LOOSE),
        Err(FormatError::TooLarge)
    );
}

#[test]
fn the_steps_of_a_read_can_be_taken_one_by_one() {
    let text = r#"{"kind":"geppio-sample","version":1,"names":["a"],"size":2}"#;
    let file = read_value(text, &SAMPLE).unwrap();
    assert_eq!(file.value()["names"], json!(["a"]));
    assert_eq!(file.format(), &SAMPLE);
    let record: Sample = read_record(&file).unwrap();
    assert_eq!(record, read::<Sample>(text, &SAMPLE).unwrap());
    // The envelope is checked without the record; the record step alone checks the fields.
    let extra = r#"{"kind":"geppio-sample","version":1,"other":0}"#;
    let file = read_value(extra, &SAMPLE).unwrap();
    assert!(matches!(
        read_record::<Sample>(&file),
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

#[test]
fn the_size_is_checked_before_anything_else() {
    let limits = ShapeLimits {
        bytes: 8,
        depth: 1,
        values: 1,
    };
    assert_eq!(parsed(r#""abcdef""#, limits), Ok(json!("abcdef")));
    // One byte past the limit is refused as too large, whatever else is wrong with it.
    assert_eq!(parsed(r#""abcdefg""#, limits), Err(FormatError::TooLarge));
    assert_eq!(parsed("[[[[[[[[[", limits), Err(FormatError::TooLarge));
    assert_eq!(parsed("{\"a\":1,\"a\"", limits), Err(FormatError::TooLarge));
    assert_eq!(parsed("[[]]", limits), Err(FormatError::TooDeep));
    // A file's limit is its format's size.
    assert_eq!(ShapeLimits::file(256).bytes, 256);
    assert_eq!(ShapeLimits::file(256).depth, MAX_DEPTH);
}

/// The limits a protocol frame is read with, small enough to test both edges.
const FRAME: ShapeLimits = ShapeLimits {
    bytes: 1 << 20,
    depth: 3,
    values: 6,
};

#[test]
fn the_values_of_a_document_are_counted() {
    // Every scalar, array and object counts, the document itself included; keys do not.
    assert_eq!(
        parsed(r#"{"a":[1,2],"b":{"c":null}}"#, FRAME),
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
    // A file's own limits count no values.
    let many = format!("[{}0]", "0,".repeat(10_000));
    assert_eq!(check_shape_with(&many, OPEN), Ok(()));
}

#[test]
fn a_file_may_have_a_limit_of_values() {
    // The object, its kind, its version, the list and what the list holds.
    let with = |names: usize| {
        let names = vec![r#""a""#; names].join(",");
        format!(r#"{{"kind":"geppio-sample","version":1,"names":[{names}]}}"#)
    };
    let read = |names, values| read_value_within(&with(names), &SAMPLE, values).map(drop);
    assert_eq!(read(3, 7), Ok(()));
    assert_eq!(read(4, 7), Err(FormatError::TooManyValues));
    assert_eq!(read_value(&with(4), &SAMPLE).map(drop), Ok(()));
    // The size and the envelope are the format's all the same.
    assert_eq!(read(100, usize::MAX), Err(FormatError::TooLarge));
    let other = with(3).replacen("geppio-sample", "geppio-other", 1);
    let read = read_value_within(&other, &SAMPLE, 7).map(drop);
    assert_eq!(read, Err(FormatError::WrongKind));
}

#[test]
fn hexadecimal_digits_are_in_lowercase_and_counted() {
    assert!(lower_hex("0123456789abcdef", 16) && lower_hex("", 0));
    for (text, digits) in [
        ("0a", 1),
        ("0a", 3),
        ("0A", 2),
        ("0g", 2),
        ("\u{e9}", 2),
        ("0 ", 2),
    ] {
        assert!(!lower_hex(text, digits), "{text:?} as {digits}");
    }
}

#[test]
fn a_random_uuid_has_one_spelling() {
    for text in [
        "0f1e2d3c-4b5a-4978-8796-a5b4c3d2e1f0",
        "0f1e2d3c-4b5a-4978-b796-a5b4c3d2e1f0",
    ] {
        assert!(uuid_v4(text), "{text}");
    }
    for text in [
        "",
        "0F1E2D3C-4B5A-4978-8796-A5B4C3D2E1F0",
        "0f1e2d3c-4b5a-3978-8796-a5b4c3d2e1f0",
        "0f1e2d3c-4b5a-4978-c796-a5b4c3d2e1f0",
        "0f1e2d3c-4b5a-4978-8796-a5b4c3d2e1f",
        "0f1e2d3c-4b5a-4978-8796-a5b4c3d2e1f00",
        "0f1e2d3c04b5a-4978-8796-a5b4c3d2e1f0",
        "0f1e2d3c-4b5a-4978-8796-a5b4c3d2e1fg",
    ] {
        assert!(!uuid_v4(text), "{text}");
    }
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
    let value = parsed(&text, OPEN).unwrap();
    assert_eq!(value["s"], json!("a\"bé"));
    assert_eq!(value["n"], json!(-1));
    assert_eq!(value["u"], json!(u64::MAX));
    assert_eq!(value["f"], json!(0.5));
    assert_eq!(value["t"], json!([true, false, null]));
    // `-0` is a number like any other, read as the float it is.
    assert!(value["z"].is_f64());
    let lone = [
        format!(r#""{}""#, escape("d800")),
        format!(r#""{}x""#, escape("dc00")),
    ];
    let others = [
        "1e400",
        "-1e400",
        "NaN",
        "Infinity",
        "01",
        "[1,]",
        r#"{"a":1,}"#,
        "\u{feff}{}",
        "{} {}",
        "'a'",
    ];
    for refused in lone.iter().map(String::as_str).chain(others) {
        assert!(
            matches!(parsed(refused, OPEN), Err(FormatError::Malformed(_))),
            "{refused}"
        );
    }
}

/// The JSON library's private marker for a raw value: in that library's own value type, an
/// object whose first key is this one stands for the JSON text in its string.
const RAW_VALUE_KEY: &str = "$serde_json::private::RawValue";

/// The precondition of every marker test: in this test build (whose dev-dependency turns on
/// the library's `raw_value`), the library's own value type reads an object holding the
/// marker as the JSON in its string. A reader that parsed text into that type, even after
/// checking the text, fails the tests below.
fn library_reads_the_marker() {
    let text = format!(r#"{{"{RAW_VALUE_KEY}":"[1,2]"}}"#);
    let library: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        library,
        json!([1, 2]),
        "precondition: the library's value type reinterprets the marker in this build"
    );
}

/// The JSON library reads a number as a number in this build. With its arbitrary-precision
/// feature (which another crate of a build could turn on) its parser hands a number over as a
/// map holding a private key, and the walk would read numbers as objects: this test fails
/// first, so the change cannot go unnoticed.
#[test]
fn precondition_a_number_is_read_as_a_number() {
    let value = parsed("[1, 2.5, -3, 18446744073709551615, 1e300]", OPEN).unwrap();
    let items = value.as_array().unwrap();
    assert_eq!(items.len(), 5);
    assert!(items.iter().all(Value::is_number), "{value}");
    let library: Value = serde_json::from_str("2.5").unwrap();
    assert!(
        library.is_f64(),
        "the library reads a plain number as a number"
    );
}

#[test]
fn the_raw_value_marker_is_an_ordinary_key() {
    library_reads_the_marker();
    // The walk reads the marker as a key and its string as a string: the value is exactly
    // the text checked.
    let spelled = format!("$serde_json::private::RawValu{}", escape("0065"));
    for key in [RAW_VALUE_KEY, spelled.as_str()] {
        let text = format!(r#"{{"{key}":"[1,2]"}}"#);
        assert_eq!(
            parsed(&text, OPEN),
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
        parsed(&repeated, OPEN),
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
fn a_plain_field_holds_the_marker_as_data() {
    library_reads_the_marker();
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Holder {
        kind: String,
        version: u32,
        data: Plain,
    }
    let marker = format!(r#"{{"{RAW_VALUE_KEY}":"{{\"a\":1,\"a\":2}}"}}"#);
    let text = format!(r#"{{"kind":"geppio-sample","version":1,"data":{marker}}}"#);
    // Strict: the record holds the object as written, and the read-back accepts it.
    let strict: Holder = read(&text, &SAMPLE).unwrap();
    assert_eq!(
        strict.data.value(),
        &json!({RAW_VALUE_KEY: r#"{"a":1,"a":2}"#})
    );
    // Lenient, with no read-back: the same.
    #[derive(Debug, Deserialize)]
    struct Loose {
        data: Plain,
    }
    let loose: Loose = read_lenient(&text, &LOOSE).unwrap();
    assert_eq!(loose.data, strict.data);
    // What a field of the library's own value type would have held instead: the repeated key
    // collapsed by a second parse that no check saw. `xtask check policy` refuses such fields
    // in records.
    #[derive(Debug, Deserialize)]
    struct Hazard {
        data: Value,
    }
    let hazard: Hazard = read_lenient(&text, &LOOSE).unwrap();
    assert_eq!(hazard.data, json!({"a": 2}));
}

#[test]
fn a_plain_value_is_read_by_the_walk() {
    // Keys compared after their escapes are decoded.
    let repeated = format!(r#"{{"a":1,"{}":2}}"#, escape("0061"));
    assert!(serde_json::from_str::<Plain>(&repeated).is_err());
    // At most the depth of a file.
    let deep = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    assert!(serde_json::from_str::<Plain>(&deep(MAX_DEPTH)).is_ok());
    assert!(serde_json::from_str::<Plain>(&deep(MAX_DEPTH + 1)).is_err());
    let mut value = json!(1);
    for _ in 0..MAX_DEPTH {
        value = json!([value]);
    }
    assert!(Plain::from_host_value(value.clone()).is_ok());
    assert_eq!(
        Plain::from_host_value(json!([value])),
        Err(FormatError::TooDeep)
    );
    assert_eq!(Plain::null().value(), &Value::Null);
}

#[test]
fn a_plain_value_is_written_canonically() {
    // The precondition: in this test build the library keeps an object's members in the order
    // they were inserted, so a sorted output is this crate's doing.
    let library: Value = serde_json::from_str(r#"{"b":1,"a":2}"#).unwrap();
    assert_eq!(
        library
            .as_object()
            .and_then(|o| o.keys().next())
            .map(String::as_str),
        Some("b"),
        "precondition: the library keeps insertion order in this build"
    );
    let plain: Plain =
        serde_json::from_str(r#"{"b":[{"z":1,"y":2.5}],"a":null,"é":"x","A":true,"aa":-0}"#)
            .unwrap();
    let canonical = r#"{"A":true,"a":null,"aa":-0.0,"b":[{"y":2.5,"z":1}],"é":"x"}"#;
    assert_eq!(plain.to_json(), canonical);
    assert_eq!(write(&plain).unwrap(), canonical);
    assert_eq!(plain.to_string(), canonical);
    // Read again, it is the same value.
    assert_eq!(serde_json::from_str::<Plain>(canonical).unwrap(), plain);
}

#[test]
fn deep_nesting_is_refused_by_the_walk_before_it_recurses() {
    // Far deeper than any stack could hold if each level were descended: the walk refuses at
    // the first level past its limit, as its own `TooDeep`, not the parser's recursion limit.
    let arrays = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(check_shape_with(&arrays, OPEN), Err(FormatError::TooDeep));
    assert_eq!(check_shape_with(&arrays, FRAME), Err(FormatError::TooDeep));
    let objects = format!("{}1{}", r#"{"a":"#.repeat(100_000), "}".repeat(100_000));
    assert_eq!(check_shape_with(&objects, OPEN), Err(FormatError::TooDeep));
    // Unclosed: refused at the limit, never read to the end.
    assert_eq!(
        check_shape_with(&"[".repeat(100_000), OPEN),
        Err(FormatError::TooDeep)
    );
    // Nesting through the marker's objects is ordinary nesting.
    let markers = format!(
        "{}1{}",
        format!(r#"{{"{RAW_VALUE_KEY}":"#).repeat(MAX_DEPTH + 1),
        "}".repeat(MAX_DEPTH + 1)
    );
    assert_eq!(check_shape_with(&markers, OPEN), Err(FormatError::TooDeep));
    assert!(serde_json::from_str::<Plain>(&arrays).is_err());
}

#[test]
fn a_number_that_is_not_finite_is_never_written() {
    #[derive(Serialize)]
    struct Numbers {
        list: Vec<f64>,
        single: Option<f32>,
        nested: std::collections::BTreeMap<String, (u8, f64)>,
    }
    let finite = Numbers {
        list: vec![1.5, -0.0],
        single: Some(2.5),
        nested: [("a".to_owned(), (1, 3.0))].into(),
    };
    assert_eq!(
        write(&finite).unwrap(),
        r#"{"list":[1.5,-0.0],"single":2.5,"nested":{"a":[1,3.0]}}"#
    );
    for not_finite in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let in_list = Numbers {
            list: vec![1.0, not_finite],
            single: None,
            nested: Default::default(),
        };
        assert_eq!(write(&in_list), Err(FormatError::NotFinite));
        let nested = Numbers {
            list: Vec::new(),
            single: None,
            nested: [("a".to_owned(), (1, not_finite))].into(),
        };
        assert_eq!(write(&nested), Err(FormatError::NotFinite));
    }
    let single = Numbers {
        list: Vec::new(),
        single: Some(f32::NAN),
        nested: Default::default(),
    };
    assert_eq!(write(&single), Err(FormatError::NotFinite));
    assert_eq!(write(&f64::INFINITY), Err(FormatError::NotFinite));
}

#[test]
fn a_malformed_description_is_bounded_and_escaped() {
    // An unknown field's name is quoted by the parser's description: a long one, with a
    // control character, a direction override and a line separator.
    let name = format!(
        "a{}b{}c{}{}",
        '\u{7}',
        '\u{202e}',
        '\u{2028}',
        "x".repeat(10_000)
    );
    let text = serde_json::to_string(&json!({"kind": "geppio-sample", "version": 1, "names": [],
        "size": 1, name: 0}))
    .unwrap();
    let big = Format {
        max_bytes: 1 << 20,
        ..SAMPLE
    };
    let Err(FormatError::Malformed(detail)) = read::<Sample>(&text, &big) else {
        panic!("an unknown field is malformed");
    };
    assert!(detail.len() <= DETAIL_BYTES + 3, "{} bytes", detail.len());
    assert!(detail.ends_with("..."));
    assert!(
        detail.bytes().all(|b| (b' '..=b'~').contains(&b)),
        "{detail}"
    );
    assert!(detail.contains(&format!("{}u{{202e}}", '\\')), "{detail}");
    // A short description stays whole.
    assert_eq!(detail_of("expected value"), "expected value");
}

fn detail_of(message: &str) -> String {
    super::detail(message)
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
        (FormatError::NotFinite, "Number not finite"),
        (FormatError::Malformed("x".to_owned()), "Malformed file"),
    ] {
        assert_eq!(error.message(), message);
    }
    assert_eq!(
        FormatError::Malformed("x".to_owned()).to_string(),
        "Malformed file: x"
    );
}
