//! Codec (`cases/codec.json`): stored workbench documents read with a recorded registry,
//! their snapshot, their serialized bytes and the snapshot read back from those bytes; or
//! the rejection.

use crate::common::json::{self, Json, JsonExt, ObjectExt};
use geppio_core::freeform::CodecError;
use geppio_core::workbench::{parse_workbench, serialize_workbench, snapshot_json};

use crate::common::model::{registry, rejection_text};
use crate::common::{Cases, EXACT, Golden, object, text};

/// A rejection: a file that does not follow the reading rules by the rule it broke, any
/// other by its text.
fn rejection_json(error: &CodecError) -> Json {
    match error {
        CodecError::Format(format) => object([
            ("ok", false.into()),
            ("errorName", "FormatError".into()),
            ("error", format.message().into()),
        ]),
        other => object([
            ("ok", false.into()),
            ("errorName", "Error".into()),
            ("error", rejection_text(other).into()),
        ]),
    }
}

#[test]
fn codec_cases_match() {
    let cases = Cases::load("codec");
    let mut golden: Golden = cases.golden("cases", EXACT);
    let (mut accepted, mut rejected) = (0, 0);
    for case in cases.section("cases") {
        let registry = registry(text(&case, "registry"));
        let parsed = match parse_workbench(text(&case, "raw"), &registry) {
            Ok(parsed) => parsed,
            Err(error) => {
                golden.record(&case, rejection_json(&error));
                rejected += 1;
                continue;
            }
        };
        let result = match serialize_workbench(&parsed, &registry) {
            Ok(raw) => {
                let reparsed = parse_workbench(&raw, &registry)
                    .unwrap_or_else(|e| panic!("{}: its own bytes are refused: {e}", case.label()));
                object([
                    ("ok", true.into()),
                    ("snapshot", snapshot_json(&parsed).into()),
                    ("serialized", raw.into()),
                    ("serializeError", Json::Null),
                    ("reparsed", snapshot_json(&reparsed).into()),
                ])
            }
            Err(error) => object([
                ("ok", true.into()),
                ("snapshot", snapshot_json(&parsed).into()),
                ("serialized", Json::Null),
                ("serializeError", error.message().into()),
                ("reparsed", Json::Null),
            ]),
        };
        golden.record(&case, result);
        accepted += 1;
    }
    golden.finish();
    assert!(
        accepted >= 20 && rejected >= 60,
        "{accepted} accepted, {rejected} rejected"
    );
}

#[test]
fn more_placements_than_widgets_are_rejected_before_seed_parsing() {
    use geppio_core::workbench::samples;
    let registry = samples::registry();
    let raw = serialize_workbench(&samples::start(), &registry).unwrap();
    assert!(parse_workbench(&raw, &registry).is_ok());
    let root = json::parse(&raw).unwrap();
    let root = root.as_object().unwrap();
    let layout = root.get("layout").and_then(Json::as_object).unwrap();
    let first = layout.get("placements").and_then(Json::as_array).unwrap()[0].clone();
    let layout = layout
        .clone()
        .with("placements", Json::Array(vec![first; 17]));
    let hostile = Json::Object(root.clone().with("layout", Json::Object(layout))).stringify();
    assert!(parse_workbench(&hostile, &registry).is_err());
}

#[test]
fn the_document_has_one_version_and_one_bar_limit() {
    use geppio_core::workbench::model::limits;
    use geppio_core::workbench::{Positions, UserBar, samples};
    let registry = samples::registry();
    let raw = serialize_workbench(&samples::start(), &registry).unwrap();
    assert!(
        raw.starts_with(r#"{"kind":"geppio-workbench","version":1,"layout":"#),
        "{raw}"
    );
    // Every other version is refused, and so is a file without one or of another kind:
    // nothing reads another shape.
    for version in ["0", "2", "3", "1.0", "\"1\""] {
        let other = raw.replacen(r#""version":1"#, &format!(r#""version":{version}"#), 1);
        let error = parse_workbench(&other, &registry).unwrap_err();
        assert_eq!(error.message(), "Unsupported version", "{version}");
    }
    let unversioned = raw.replacen(r#""version":1,"#, "", 1);
    let error = parse_workbench(&unversioned, &registry).unwrap_err();
    assert_eq!(error.message(), "Unsupported version");
    let other = raw.replacen("geppio-workbench", "geppio-layout", 1);
    let error = parse_workbench(&other, &registry).unwrap_err();
    assert_eq!(error.message(), "Another kind of file");
    // Unknown fields, repeated keys, a body too deep or too large are refused.
    let unknown = raw.replacen(r#""layout":"#, r#""extra":0,"layout":"#, 1);
    assert_eq!(
        parse_workbench(&unknown, &registry).unwrap_err().message(),
        "Malformed file"
    );
    let repeated = raw.replacen(r#""version":1,"#, r#""version":1,"version":1,"#, 1);
    assert_eq!(
        parse_workbench(&repeated, &registry).unwrap_err().message(),
        "Duplicate key"
    );
    let padded = format!("{raw}{}", " ".repeat(64 * 1024));
    assert_eq!(
        parse_workbench(&padded, &registry).unwrap_err().message(),
        "File too large"
    );
    let deep = raw.replacen(
        r#""favorites":["#,
        &format!(r#""favorites":[{}{},"#, "[".repeat(70), "]".repeat(70)),
        1,
    );
    assert_eq!(
        parse_workbench(&deep, &registry).unwrap_err().message(),
        "Nested too deeply"
    );
    // At most `ACTIVE_BARS` active custom bars, however the document was written.
    let with_bars = |count: usize| {
        let mut snapshot = samples::start();
        snapshot
            .organization
            .bars
            .extend((0..count).map(|i| UserBar {
                id: format!("bar:{i}"),
                name: format!("Bar {i}"),
                user_named: true,
                icon: "star".into(),
                archived: false,
                members: Vec::new(),
                positions: Positions::new(),
            }));
        serialize_workbench(&snapshot, &registry)
    };
    assert!(with_bars(limits::ACTIVE_BARS).is_ok());
    let error = with_bars(limits::ACTIVE_BARS + 1).unwrap_err();
    assert_eq!(error.message(), "Protected Home or bar cap");
}

/// The strings of a value, but the names a person typed (`name`).
fn stored_strings(value: &Json, key: &str, out: &mut Vec<String>) {
    match value {
        Json::String(s) if key != "name" => out.push(s.clone()),
        Json::Array(items) => {
            for item in items {
                stored_strings(item, key, out);
            }
        }
        Json::Object(members) => {
            for (k, member) in members {
                stored_strings(member, k, out);
            }
        }
        _ => {}
    }
}

/// Stored documents hold ids, never interface text: no string of a written document but the
/// names a person typed is the text of a message in either language.
#[test]
fn written_documents_hold_no_interface_text() {
    use geppio_i18n::{Locale, Msg};
    let texts: std::collections::HashSet<&str> = Msg::ALL
        .iter()
        .flat_map(|m| {
            [
                geppio_i18n::text(Locale::PtBr, *m),
                geppio_i18n::text(Locale::En, *m),
            ]
        })
        .collect();
    let cases = Cases::load("codec");
    let mut scanned = 0;
    for case in cases.section("cases") {
        let registry = registry(text(&case, "registry"));
        let Ok(parsed) = parse_workbench(text(&case, "raw"), &registry) else {
            continue;
        };
        let Ok(raw) = serialize_workbench(&parsed, &registry) else {
            continue;
        };
        let mut found = Vec::new();
        stored_strings(&json::parse(&raw).expect("written JSON"), "", &mut found);
        for s in found {
            assert!(!texts.contains(s.as_str()), "{}: {s:?}", case.label());
        }
        scanned += 1;
    }
    assert!(scanned >= 20, "{scanned}");
}
