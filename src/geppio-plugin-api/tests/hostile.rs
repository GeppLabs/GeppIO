//! Hostile input at the contract's readers: the JSON library's raw-value marker, nesting far
//! beyond any limit, escaped spellings of a key, numbers out of range, identity fields in a
//! plugin's frames. Each test says which layer refuses.
//!
//! This test build turns on the library's `raw_value` and `preserve_order` (a dev-dependency):
//! the first test asserts the library's own value type reinterprets the marker here, so the
//! marker tests fail against any reader that lets the library parse the text again.
// The whole crate is test code; this lets its helpers unwrap and panic like the tests do.
#![cfg(test)]

use geppio_plugin_api::protocol::{Channel, MethodCall, ReplyError, ToHost};
use geppio_plugin_api::{ApiError, ApiLevel, FrameProblem, ManifestProblem, Received, manifest};
use serde_json::{Value, json};

const MARKER: &str = "$serde_json::private::RawValue";

const MINIMAL: &str = r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.hello","name":{"en":"Hello"},"pluginVersion":"0.1.0","entry":"main.js","activation":"onDemand","capabilities":[],"exposes":[],"consumes":[]}"#;

const BUDGET: &str = r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.ticker","name":{"en":"Ticker"},"pluginVersion":"1.0.0","entry":"main.js","activation":"startup","capabilities":[{"name":"budget.memory","scope":SCOPE,"purpose":{"en":"Keeps samples."}}],"exposes":[],"consumes":[]}"#;

fn manifest_problem(text: &str) -> (String, ManifestProblem) {
    match manifest::parse(text.as_bytes()) {
        Err(ApiError::Manifest { path, problem }) => (path.as_str().into(), problem),
        other => panic!("expected a problem, got {other:?}"),
    }
}

fn receive(frame: &str) -> Result<Received, FrameProblem> {
    Channel::new(ApiLevel::CURRENT).receive(frame.as_bytes())
}

/// The frame a channel accepted.
fn accepted(read: Result<Received, FrameProblem>) -> ToHost {
    match read {
        Ok(Received::Frame(frame)) => frame.into_frame(),
        other => panic!("expected a frame, got {other:?}"),
    }
}

/// A started channel that issued one call.
fn provider() -> Channel {
    let mut channel = Channel::new(ApiLevel::CURRENT);
    assert!(channel.next_call_id().is_some());
    assert!(channel.receive(br#"{"type":"started"}"#).is_ok());
    channel
}

/// A JSON string literal of `text` (its quotes and backslashes escaped).
fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap()
}

#[test]
fn precondition_the_library_reinterprets_the_marker_in_this_build() {
    let text = format!(r#"{{"{MARKER}":"{{\"a\":1,\"a\":2}}"}}"#);
    let library: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        library,
        json!({"a": 2}),
        "the library's own value type reads the marker"
    );
}

#[test]
fn the_marker_is_an_unknown_field_in_a_manifest() {
    precondition_the_library_reinterprets_the_marker_in_this_build();
    // Refused by the typed record: the strict reader's walk kept it as an ordinary key.
    let top = MINIMAL.replace("\"entry\"", &format!("\"{MARKER}\":\"{{}}\",\"entry\""));
    assert_eq!(
        manifest_problem(&top),
        (String::new(), ManifestProblem::Malformed)
    );
    // A whole manifest hidden in the marker's string is not read as that manifest.
    let hidden = format!(r#"{{"{MARKER}":{}}}"#, quoted(MINIMAL));
    assert_eq!(
        manifest_problem(&hidden),
        (String::new(), ManifestProblem::WrongKind)
    );
    // In a scope: refused by the scope's grammar, at the scope.
    let scope = format!(r#"{{"{MARKER}":{}}}"#, quoted(r#"{"memoryMiB":64}"#));
    assert_eq!(
        manifest_problem(&BUDGET.replace("SCOPE", &scope)),
        ("/capabilities/0/scope".into(), ManifestProblem::Malformed)
    );
}

#[test]
fn the_marker_is_an_unknown_field_in_a_frame_and_data_in_a_value() {
    precondition_the_library_reinterprets_the_marker_in_this_build();
    // A frame member: the frame's shape refuses it and the instance ends.
    let frame = format!(r#"{{"type":"started","{MARKER}":"{{}}"}}"#);
    assert_eq!(receive(&frame), Err(FrameProblem::Shape));
    // A member of params: refused with a reply that does not name it.
    let params = format!(
        r#"{{"type":"request","id":1,"method":"storage.keys","params":{{"{MARKER}":"{{}}"}}}}"#
    );
    assert!(matches!(
        receive(&params),
        Ok(Received::Refused {
            error: ReplyError::Invalid { field: None, .. },
            ..
        })
    ));
    // Inside a plugin value: data, held as it was written (its repeated keys are text).
    let inner = r#"{"a":1,"a":2}"#;
    let value = format!(r#"{{"{MARKER}":{}}}"#, quoted(inner));
    let set = format!(
        r#"{{"type":"request","id":1,"method":"storage.set","params":{{"key":"k","value":{value}}}}}"#
    );
    let ToHost::Request {
        call: MethodCall::StorageSet { value, .. },
        ..
    } = accepted(receive(&set))
    else {
        panic!("a storage.set");
    };
    assert_eq!(value.value(), &json!({ MARKER: inner }));
    assert_eq!(
        value.encode(),
        format!(r#"{{"{MARKER}":{}}}"#, quoted(inner))
    );
}

#[test]
fn nesting_far_past_every_limit_is_refused_before_it_is_descended() {
    // Refused by the strict reader's walk at the first level past the limit, as its own
    // `TooDeep`: no recursion goes deeper, whatever the parser's own limit is.
    // As deep as a manifest's size allows: 8,000 levels.
    let deep = |levels: usize| format!("{}{}", "[".repeat(levels), "]".repeat(levels));
    let in_manifest = MINIMAL.replace("\"exposes\":[]", &format!("\"exposes\":{}", deep(8_000)));
    assert_eq!(
        manifest_problem(&in_manifest),
        (String::new(), ManifestProblem::TooDeep)
    );
    let unclosed = MINIMAL.replace(
        "\"exposes\":[]",
        &format!("\"exposes\":{}", "[".repeat(8_000)),
    );
    assert_eq!(
        manifest_problem(&unclosed),
        (String::new(), ManifestProblem::TooDeep)
    );
    // Past a manifest's size, refused by its size before a byte is parsed.
    let larger = MINIMAL.replace("\"exposes\":[]", &format!("\"exposes\":{}", deep(9_000)));
    assert_eq!(
        manifest_problem(&larger),
        (String::new(), ManifestProblem::TooLarge)
    );
    // As deep as a frame's size allows: 100,000 levels, closed or not.
    let set = |value: &str| {
        format!(
            r#"{{"type":"request","id":1,"method":"storage.set","params":{{"key":"k","value":{value}}}}}"#
        )
    };
    assert_eq!(receive(&set(&deep(100_000))), Err(FrameProblem::TooDeep));
    assert_eq!(
        receive(&set(&"[".repeat(200_000))),
        Err(FrameProblem::TooDeep)
    );
    assert_eq!(receive(&set(&deep(140_000))), Err(FrameProblem::TooLarge));
    // Through the marker's objects too.
    let markers = format!(
        r#"{{"type":"request","id":1,"method":"storage.set","params":{{"key":"k","value":{}1{}}}}}"#,
        format!(r#"{{"{MARKER}":"#).repeat(50),
        "}".repeat(50)
    );
    assert_eq!(receive(&markers), Err(FrameProblem::TooDeep));
}

#[test]
fn numbers_out_of_range_and_spellings_of_ids() {
    let get = |id: &str| {
        format!(r#"{{"type":"request","id":{id},"method":"storage.get","params":{{"key":"k"}}}}"#)
    };
    assert_eq!(receive(&get("1e400")), Err(FrameProblem::Syntax));
    assert_eq!(
        receive(&get("18446744073709551616")),
        Err(FrameProblem::Shape)
    );
    assert_eq!(receive(&get("-1")), Err(FrameProblem::Shape));
    assert_eq!(receive(&get("-0")), Err(FrameProblem::Shape));
    assert_eq!(receive(&get("1e0")), Err(FrameProblem::Shape));
    assert_eq!(receive(&get("01")), Err(FrameProblem::Syntax));
    assert!(matches!(receive(&get("1")), Ok(Received::Frame(_))));
    // As data, a huge integer is a number like another, kept as the float it reads as.
    let set = r#"{"type":"request","id":1,"method":"storage.set","params":{"key":"k","value":[18446744073709551616,-0,1e308]}}"#;
    let ToHost::Request {
        call: MethodCall::StorageSet { value, .. },
        ..
    } = accepted(receive(set))
    else {
        panic!("a storage.set");
    };
    assert_eq!(value.encode(), "[1.8446744073709552e+19,-0.0,1e+308]");
}

#[test]
fn identity_chain_and_handle_fields_end_the_instance() {
    let request = r#"{"type":"request","id":1,"method":"storage.keys","params":{}FIELD}"#;
    for field in [
        r#""caller":{"publisher":"local","id":"acme.notes"}"#,
        r#""plugin":{"publisher":"local","id":"acme.notes"}"#,
        r#""publisher":"local""#,
        r#""provider":{"publisher":"local","id":"acme.notes"}"#,
        r#""installation":7"#,
        r#""chain":[]"#,
        r#""handle":1"#,
        r#""instance":1"#,
    ] {
        let frame = request.replace("FIELD", &format!(",{field}"));
        assert_eq!(receive(&frame), Err(FrameProblem::Shape), "{field}");
    }
    // The same fields as a provider's reply: refused too.
    let reply = br#"{"type":"reply","id":1,"result":1,"caller":{"publisher":"local","id":"a.b"}}"#;
    assert_eq!(provider().receive(reply), Err(FrameProblem::Shape));
    // As data inside a value they are plain data.
    let reply = br#"{"type":"reply","id":1,"result":{"caller":{"publisher":"local","id":"a.b"}}}"#;
    assert!(matches!(provider().receive(reply), Ok(Received::Frame(_))));
}

#[test]
fn look_alike_text_is_refused_in_ids_and_attributed_in_names() {
    // A Cyrillic letter in an id is outside its grammar.
    let id = MINIMAL.replace("acme.hello", "\u{430}cme.hello");
    assert_eq!(
        manifest_problem(&id),
        ("/id".into(), ManifestProblem::Grammar)
    );
    let id = MINIMAL.replace("acme.hello", "acme.he\u{217c}lo");
    assert_eq!(
        manifest_problem(&id),
        ("/id".into(), ManifestProblem::Grammar)
    );
    // In a name it is read: the host attributes every name to its plugin and provenance.
    let name = MINIMAL.replace("\"Hello\"", "\"\u{405}tore\"");
    assert!(manifest::parse(name.as_bytes()).is_ok());
    // Control, direction and invisible characters in a purpose are refused, raw or escaped.
    let purpose = |text: &str| {
        BUDGET
            .replace("SCOPE", r#"{"memoryMiB":64}"#)
            .replace("\"Keeps samples.\"", &quoted(text))
    };
    for text in [
        "Keeps \u{202e}selpmas",
        "Keeps\u{200b}samples",
        "Keeps\u{2066}samples",
        "Keeps\nsamples",
    ] {
        let manifest = purpose(text);
        assert_eq!(
            manifest_problem(&manifest),
            (
                "/capabilities/0/purpose/en".into(),
                ManifestProblem::Text(geppio_plugin_api::TextProblem::Character)
            ),
            "{text:?}"
        );
    }
}
