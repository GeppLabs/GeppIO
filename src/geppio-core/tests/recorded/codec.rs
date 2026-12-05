//! Codec (`cases/codec.json`): stored workbench documents read with a recorded registry,
//! their snapshot, their serialized bytes and the snapshot read back from those bytes; or
//! the rejection.

use geppio_core::freeform::CodecError;
use geppio_core::json::{self, Json};
use geppio_core::workbench::{parse_workbench, serialize_workbench, snapshot_json};

use crate::common::model::{registry, rejection_text};
use crate::common::{Cases, EXACT, Golden, object, text};

/// A rejection: a syntax error by its kind only, any other by its text.
fn rejection_json(error: &CodecError) -> Json {
    match error {
        CodecError::Syntax(_) => {
            object([("ok", false.into()), ("errorName", "SyntaxError".into())])
        }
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
    let registry = samples::registry(&[]);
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
    let registry = samples::registry(&[]);
    let raw = serialize_workbench(&samples::start(), &registry).unwrap();
    assert!(
        raw.starts_with(r#"{"schemaVersion":1,"kind":"geppio-workbench","#),
        "{raw}"
    );
    // Every other version is refused: nothing reads an earlier shape.
    for version in ["0", "2", "3"] {
        let other = raw.replacen(
            r#""schemaVersion":1"#,
            &format!(r#""schemaVersion":{version}"#),
            1,
        );
        let error = parse_workbench(&other, &registry).unwrap_err();
        assert_eq!(error.message(), "Unsupported workbench", "{version}");
    }
    let presentations = r#""presentations":{"version":2,"#;
    assert!(raw.contains(presentations));
    let other = raw.replacen(presentations, r#""presentations":{"version":1,"#, 1);
    let error = parse_workbench(&other, &registry).unwrap_err();
    assert_eq!(error.message(), "Unsupported presentations");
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
