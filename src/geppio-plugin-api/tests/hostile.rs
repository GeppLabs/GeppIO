//! Hostile input at the contract's readers: the JSON library's raw-value marker, nesting far
//! beyond any limit, escaped spellings of a key, numbers out of range, identity fields in a
//! plugin's frames. Each test says which layer refuses.
//!
//! This test build turns on the library's `raw_value` and `preserve_order` (a dev-dependency):
//! the first test asserts the library's own value type reinterprets the marker here, so the
//! marker tests fail against any reader that lets the library parse the text again.
// The whole crate is test code; this lets its helpers unwrap and panic like the tests do.
#![cfg(test)]

use geppio_plugin_api::protocol::{Channel, MethodCall, ReplyError, ToGuest, ToHost, UI_EVENTS};
use geppio_plugin_api::{
    ApiError, ApiLevel, FrameProblem, Locale, ManifestProblem, Received, TextProblem, Texts, Tree,
    ViewProblem, limits, manifest,
};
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

/// A panel of 1.1, with `PANEL` where its members are.
const CONTRIBUTING: &str = r#"{"kind":"geppio-plugin","version":1,"api":"1.1","id":"acme.hello","name":{"en":"Hello"},"pluginVersion":"0.1.0","entry":"main.js","activation":"onDemand","capabilities":[{"name":"ui.panel","purpose":{"en":"Lists notes."}}],"exposes":[],"consumes":[],"texts":{"en":"texts/en.json"},"contributes":{"panels":[PANEL]}}"#;

const PANEL: &str = r#"{"name":"notes","title":"notes.title","icon":"list","place":"activity"}"#;

#[test]
fn the_marker_is_an_unknown_field_in_a_contribution() {
    precondition_the_library_reinterprets_the_marker_in_this_build();
    let malformed = (String::new(), ManifestProblem::Malformed);
    let with = |panel: &str| CONTRIBUTING.replace("PANEL", panel);
    assert!(manifest::parse(with(PANEL).as_bytes()).is_ok());
    // A whole panel hidden in the marker's string is not read as that panel.
    let hidden = format!(r#"{{"{MARKER}":{}}}"#, quoted(PANEL));
    assert_eq!(manifest_problem(&with(&hidden)), malformed);
    let member = PANEL.replace("\"icon\"", &format!("\"{MARKER}\":\"{{}}\",\"icon\""));
    assert_eq!(manifest_problem(&with(&member)), malformed);
    // Nor is a whole `contributes`, nor the files of the texts.
    let hidden = format!(
        r#"{{"{MARKER}":{}}}"#,
        quoted(&format!(r#"{{"panels":[{PANEL}]}}"#))
    );
    let contributes = with(PANEL).replace(&format!(r#"{{"panels":[{PANEL}]}}"#), &hidden);
    assert_eq!(manifest_problem(&contributes), malformed);
    let hidden = format!(r#"{{"{MARKER}":{}}}"#, quoted(r#"{"en":"texts/en.json"}"#));
    let texts = with(PANEL).replace(r#"{"en":"texts/en.json"}"#, &hidden);
    assert_eq!(manifest_problem(&texts), malformed);
    // A reserved member inside the marker's string is text, not a member.
    let reserved = format!(r#"{{"{MARKER}":{}}}"#, quoted(r#"{"windows":[]}"#));
    let contributes = with(PANEL).replace(&format!(r#"{{"panels":[{PANEL}]}}"#), &reserved);
    assert_eq!(manifest_problem(&contributes), malformed);
}

/// The pointer and the problem of an English table.
fn table_problem(text: &str) -> (String, ManifestProblem) {
    match Texts::parse(text.as_bytes(), None) {
        Err(ApiError::Texts {
            locale: Locale::En,
            path,
            problem,
        }) => (path.as_str().into(), problem),
        other => panic!("expected a problem, got {other:?}"),
    }
}

#[test]
fn a_hostile_text_table_is_refused() {
    precondition_the_library_reinterprets_the_marker_in_this_build();
    let table =
        |texts: &str| format!(r#"{{"kind":"geppio-plugin-texts","version":1,"texts":{texts}}}"#);
    // The marker is a key like any other, and outside the grammar of one.
    let hidden = format!(r#"{{"{MARKER}":{}}}"#, quoted(r#"{"a":"One"}"#));
    assert_eq!(
        table_problem(&table(&hidden)),
        ("/texts".into(), ManifestProblem::Grammar)
    );
    let text = format!(r#"{{"a":{{"{MARKER}":"x"}}}}"#);
    assert_eq!(
        table_problem(&table(&text)),
        (String::new(), ManifestProblem::Malformed)
    );
    // One key spelled twice, once with an escape.
    let twice = format!(r#"{{"a":"One","{}u0061":"Two"}}"#, '\\');
    assert_eq!(
        table_problem(&table(&twice)),
        (String::new(), ManifestProblem::DuplicateKey)
    );
    // A key with a meaning of its own in the plugin's language is outside the grammar.
    assert_eq!(
        table_problem(&table(r#"{"__proto__":"One"}"#)),
        ("/texts".into(), ManifestProblem::Grammar)
    );
    // Direction and control characters, raw or escaped.
    for text in ["\u{202e}enO", "\u{2066}One", "One\u{0}", "One\u{1b}[2J"] {
        assert_eq!(
            table_problem(&table(&format!(r#"{{"a":{}}}"#, quoted(text)))),
            (
                "/texts/a".into(),
                ManifestProblem::Text(TextProblem::Character)
            ),
            "{text:?}"
        );
    }
    let deep = format!("{}{}", "[".repeat(20_000), "]".repeat(20_000));
    assert_eq!(
        table_problem(&table(&deep)),
        (String::new(), ManifestProblem::TooDeep)
    );
}

/// The file whose tree is `view`.
fn view_file(view: &str) -> String {
    format!(r#"{{"kind":"geppio-plugin-view","version":1,"view":{view}}}"#)
}

/// The pointer and the problem of the view file whose tree is `view`.
fn view_problem(view: &str) -> (String, ViewProblem) {
    match Tree::parse_file(view_file(view).as_bytes(), ApiLevel::CURRENT) {
        Err(ApiError::View { path, problem }) => (path.as_str().into(), problem),
        other => panic!("expected a problem, got {other:?}"),
    }
}

#[test]
fn hostile_trees_never_panic() {
    precondition_the_library_reinterprets_the_marker_in_this_build();
    let divider = r#"{"kind":"divider"}"#;
    // The marker is an unknown field of a node, and a node hidden in it is not read.
    let hidden = format!(r#"{{"{MARKER}":{}}}"#, quoted(divider));
    assert_eq!(
        view_problem(&hidden),
        ("/view/kind".into(), ViewProblem::Malformed)
    );
    let member = format!(r#"{{"kind":"divider","{MARKER}":"{{}}"}}"#);
    assert_eq!(
        view_problem(&member),
        ("/view".into(), ViewProblem::Unknown)
    );
    let text = format!(r#"{{"kind":"badge","text":{{"{MARKER}":"{{\"data\":\"x\"}}"}}}}"#);
    assert_eq!(
        view_problem(&text),
        ("/view/text".into(), ViewProblem::Unknown)
    );
    // A field spelled twice, once with an escape.
    let twice = format!(r#"{{"kind":"divider","{}u006bind":"column"}}"#, '\\');
    let file = |problem| (String::new(), ViewProblem::File(problem));
    assert_eq!(view_problem(&twice), file(ManifestProblem::DuplicateKey));
    // A chain of nodes: past the tree's depth refused at the node, past a file's by the walk,
    // however long it is.
    let chain = |levels: usize| {
        let open = r#"{"kind":"column","children":["#.repeat(levels - 1);
        format!("{open}{divider}{}", "]}".repeat(levels - 1))
    };
    let max = limits::TREE_DEPTH;
    assert_eq!(
        view_problem(&chain(max + 1)),
        (
            format!("/view{}", "/children/0".repeat(max)),
            ViewProblem::TooDeep { max }
        )
    );
    assert_eq!(view_problem(&chain(5_000)), file(ManifestProblem::TooDeep));
    // More nodes than a tree holds, each as short as a node can be.
    let max = limits::TREE_NODES;
    let many = |n: usize| {
        let children = vec![divider; n - 1].join(",");
        format!(r#"{{"kind":"column","children":[{children}]}}"#)
    };
    assert_eq!(
        view_problem(&many(max + 1)),
        ("/view/children/4095".into(), ViewProblem::TooMany { max })
    );
    // Numbers out of range, and what is no number.
    let gap = |gap: &str| format!(r#"{{"kind":"column","children":[],"gap":{gap}}}"#);
    for (number, expected) in [
        ("1e308", ViewProblem::Range),
        ("-1e-300", ViewProblem::Range),
        ("18446744073709551616", ViewProblem::Range),
        ("\"1\"", ViewProblem::Malformed),
        ("[1]", ViewProblem::Malformed),
    ] {
        assert_eq!(
            view_problem(&gap(number)),
            ("/view/gap".into(), expected),
            "{number}"
        );
    }
    assert_eq!(
        view_problem(&gap("1e400")),
        file(ManifestProblem::Malformed)
    );
    // A kind of another type, of a later minor, and one that only looks like a known one.
    for (kind, expected) in [
        ("[\"divider\"]", ViewProblem::Malformed),
        ("null", ViewProblem::Malformed),
        ("\"canvas\"", ViewProblem::Reserved),
        ("\"Divider\"", ViewProblem::Unknown),
        ("\"divider \"", ViewProblem::Unknown),
        ("\"d\u{456}vider\"", ViewProblem::Unknown),
        ("\"__proto__\"", ViewProblem::Unknown),
    ] {
        assert_eq!(
            view_problem(&format!(r#"{{"kind":{kind}}}"#)),
            ("/view/kind".into(), expected),
            "{kind}"
        );
    }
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

/// A request of each method of the interface and of projects, with `EXTRA` as one more member of
/// its params.
const INTERFACE: [&str; 6] = [
    r#"{"type":"request","id":1,"method":"ui.render","params":{"surface":"agents","tree":{"kind":"divider"}EXTRA}}"#,
    r#"{"type":"request","id":1,"method":"ui.values","params":{"source":"agents","values":{"busy":true}EXTRA}}"#,
    r#"{"type":"request","id":1,"method":"ui.append","params":{"source":"agents","field":"answer","at":0,"text":"a"EXTRA}}"#,
    r#"{"type":"request","id":1,"method":"ui.focus","params":{"surface":"agents","key":"send"EXTRA}}"#,
    r#"{"type":"request","id":1,"method":"ui.show","params":{"surface":"agents"EXTRA}}"#,
    r#"{"type":"request","id":1,"method":"projects.get","params":{"project":"0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f"EXTRA}}"#,
];

/// Each event of the interface, with `EXTRA` as one more member.
const HAPPENED: [&str; 5] = [
    r#"{"type":"event","source":"ui","event":"activate","surface":"agents","key":"send","dropped":0EXTRA}"#,
    r#"{"type":"event","source":"ui","event":"select","surface":"agents","key":"model","value":"small","dropped":0EXTRA}"#,
    r#"{"type":"event","source":"ui","event":"change","surface":"agents","key":"wrap","value":true,"dropped":0EXTRA}"#,
    r#"{"type":"event","source":"ui","event":"submit","surface":"agents","key":"draft","value":"x","dropped":0EXTRA}"#,
    r#"{"type":"event","source":"ui","event":"visible","surface":"agents","shown":true,"dropped":0EXTRA}"#,
];

/// The event of projects, with `EXTRA` as one more member.
const CHANGED: &str = r#"{"type":"event","source":"projects"EXTRA}"#;

#[test]
fn a_hostile_member_of_an_interface_frame_is_refused() {
    precondition_the_library_reinterprets_the_marker_in_this_build();
    let marker = format!(r#","{MARKER}":"{{}}""#);
    let extras = [
        marker.as_str(),
        r#","plugin":{"publisher":"local","id":"acme.notes"}"#,
        r#","installation":7"#,
        r#","__proto__":{}"#,
        r#","copy":"w1""#,
        r#","region":"r1""#,
    ];
    for frame in INTERFACE {
        assert!(matches!(
            receive(&frame.replace("EXTRA", "")),
            Ok(Received::Frame(_))
        ));
        for extra in extras {
            // In the params: refused with a reply that does not name it.
            let refused = receive(&frame.replace("EXTRA", extra));
            let unnamed = matches!(
                refused,
                Ok(Received::Refused {
                    error: ReplyError::Invalid { field: None, .. },
                    problem: None,
                    ..
                })
            );
            assert!(unnamed, "{extra}: {refused:?}");
            // In the frame: the instance ends.
            let outside =
                frame
                    .replace("EXTRA", "")
                    .replacen("\"id\":1", &format!("\"id\":1{extra}"), 1);
            assert_eq!(receive(&outside), Err(FrameProblem::Shape), "{extra}");
        }
    }
    let decode = |text: String| ToGuest::decode(text.as_bytes()).map(|_| ());
    assert_eq!(HAPPENED.len(), UI_EVENTS.len());
    for (event, spec) in HAPPENED.iter().zip(UI_EVENTS) {
        assert!(event.contains(&format!(r#""event":"{}""#, spec.name)));
        assert_eq!(decode(event.replace("EXTRA", "")), Ok(()), "{event}");
        for extra in extras {
            let read = decode(event.replace("EXTRA", extra));
            assert_eq!(read, Err(FrameProblem::Shape), "{}: {extra}", spec.name);
        }
    }
    assert_eq!(decode(CHANGED.replace("EXTRA", "")), Ok(()));
    for extra in extras {
        let read = decode(CHANGED.replace("EXTRA", extra));
        assert_eq!(read, Err(FrameProblem::Shape), "projects: {extra}");
    }
    // A value, a tree and a field's name hidden in the marker's string are not read as such.
    let hidden = |text: &str| format!(r#"{{"{MARKER}":{}}}"#, quoted(text));
    for (frame, from, to, place) in [
        (
            INTERFACE[0],
            r#"{"kind":"divider"}"#,
            hidden(r#"{"kind":"divider"}"#),
            "/tree/kind",
        ),
        (
            INTERFACE[1],
            r#"{"busy":true}"#,
            hidden(r#"{"busy":true}"#),
            "/values",
        ),
        (INTERFACE[1], "true", hidden("true"), "/values/busy"),
    ] {
        match receive(&frame.replace("EXTRA", "").replace(from, &to)) {
            Ok(Received::Refused {
                error:
                    ReplyError::Invalid {
                        field: Some(field), ..
                    },
                ..
            }) => assert_eq!(field.as_str(), place),
            other => panic!("{place}: {other:?}"),
        }
    }
}

#[test]
fn nesting_far_past_every_limit_is_refused_before_it_is_descended() {
    // Refused by the strict reader's walk at the first level past the limit, as its own
    // `TooDeep`: no recursion goes deeper, whatever the parser's own limit is.
    // As deep as a manifest's size allows: 32,000 levels, or twice as many never closed.
    let deep = |levels: usize| format!("{}{}", "[".repeat(levels), "]".repeat(levels));
    let in_manifest = MINIMAL.replace("\"exposes\":[]", &format!("\"exposes\":{}", deep(32_000)));
    assert_eq!(
        manifest_problem(&in_manifest),
        (String::new(), ManifestProblem::TooDeep)
    );
    let unclosed = MINIMAL.replace(
        "\"exposes\":[]",
        &format!("\"exposes\":{}", "[".repeat(64_000)),
    );
    assert_eq!(
        manifest_problem(&unclosed),
        (String::new(), ManifestProblem::TooDeep)
    );
    // Past a manifest's size, refused by its size before a byte is parsed.
    let larger = MINIMAL.replace("\"exposes\":[]", &format!("\"exposes\":{}", deep(33_000)));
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
