//! The codec's round trips: writing a document that was read and reading it back gives the
//! same document, and writing that again gives the same bytes. Checked over every document
//! the case files hold and, from [`super::session`], every committed draft.
//!
//! [`KNOWN_GAPS`] lists the round trips the model does not keep today. A difference one of
//! them explains is counted, not failed; each gap's smallest input is asserted to fail
//! still, so the list ends with the gap.

use geppio_core::json::{self, Json, JsonObject};
use geppio_core::workbench::{
    Registry, WorkbenchSnapshot, parse_workbench, serialize_workbench, snapshot_json,
};

use crate::common::model::registry;
use crate::common::{Cases, text};

/// A round trip the model does not keep today.
pub struct KnownGap {
    pub name: &'static str,
    /// The smallest input it shows on: read and written again, its bytes change.
    pub input: &'static str,
    /// The registry the input is read with.
    pub registry: &'static str,
    /// Whether two texts of one document differ only by this gap.
    pub explains: fn(&str, &str) -> bool,
}

/// The product's initial workbench as the model writes it.
const INITIAL_WORKBENCH: &str = r#"{"schemaVersion":1,"kind":"geppio-workbench","layout":{"schemaVersion":1,"engine":"freeform","constraintVersion":1,"reference":{"main":{"width":1567,"height":774},"sidebar":{"width":253,"height":950},"bottom":{"width":1543,"height":147}},"placements":[]},"organization":{"views":[],"bars":[{"id":"home","name":"bars.default_tools","userNamed":false,"icon":"home","archived":false,"members":[],"positions":{}}],"activeBar":"home","compositions":[],"favorites":["system:default","system:focus","system:balanced"],"defaultComposition":"system:default","chrome":{"sidebar":{"visible":true,"size":283},"bottom":{"visible":true,"size":167}},"presentations":{"version":2,"entries":[]}}}"#;

/// Chrome key order: a chrome record the model creates (the default chrome) writes
/// `visible` before `size`, while a record read from a document writes `size` first
/// (`RegionChrome::size_first`). A document holding the default chrome (any document
/// written from a fresh start, or read without chrome) changes its bytes and its snapshot
/// after one read; the values stay the same.
pub const KNOWN_GAPS: [KnownGap; 1] = [KnownGap {
    name: "chrome key order",
    input: INITIAL_WORKBENCH,
    registry: "production",
    explains: chrome_order_only,
}];

/// The two texts differ, and only in the member order of the records under `chrome`.
fn chrome_order_only(a: &str, b: &str) -> bool {
    a != b && normalized(a).is_some_and(|n| Some(n) == normalized(b))
}

/// The text with the members of every chrome record sorted.
fn normalized(text: &str) -> Option<String> {
    json::parse(text).ok().map(|v| sorted(&v, 0).stringify())
}

/// `depth` counts the levels below a `chrome` key: its records are at depth 2.
fn sorted(value: &Json, depth: u8) -> Json {
    match value {
        Json::Array(items) => Json::Array(items.iter().map(|i| sorted(i, 0)).collect()),
        Json::Object(object) => {
            let mut members: Vec<(&str, &Json)> = object.iter().collect();
            if depth == 2 {
                members.sort_by(|a, b| a.0.cmp(b.0));
            }
            let mut out = JsonObject::new();
            for (key, member) in members {
                let next = match (key, depth) {
                    ("chrome", _) => 1,
                    (_, 1) => 2,
                    _ => 0,
                };
                out.insert(key, sorted(member, next));
            }
            Json::Object(out)
        }
        scalar => scalar.clone(),
    }
}

/// One broken round trip: what broke, and the two texts that should be equal.
pub struct Broken {
    what: &'static str,
    expected: String,
    actual: String,
}

/// The broken round trips of a document `first` that the model wrote as `written`.
pub fn written_round_trip(
    first: &WorkbenchSnapshot,
    written: &str,
    registry: &Registry,
) -> Vec<Broken> {
    let read = match parse_workbench(written, registry) {
        Ok(read) => read,
        Err(e) => {
            return vec![Broken {
                what: "its own bytes are refused",
                expected: written.to_owned(),
                actual: e.message().to_owned(),
            }];
        }
    };
    let mut found = Vec::new();
    let (before, after) = (snapshot_json(first), snapshot_json(&read));
    if before != after {
        found.push(Broken {
            what: "write then read changed the document",
            expected: before,
            actual: after,
        });
    }
    let again = serialize_workbench(&read, registry).unwrap_or_else(|e| e.message().to_owned());
    if again != written {
        found.push(Broken {
            what: "read then write changed the bytes",
            expected: written.to_owned(),
            actual: again,
        });
    }
    found
}

/// The broken round trips no known gap explains, as messages; counts the explained ones.
pub fn unexplained(found: Vec<Broken>, explained: &mut usize) -> Vec<String> {
    found
        .into_iter()
        .filter_map(|b| {
            let known = KNOWN_GAPS
                .iter()
                .any(|gap| (gap.explains)(&b.expected, &b.actual));
            *explained += usize::from(known);
            (!known).then(|| b.what.to_owned())
        })
        .collect()
}

/// The broken round trips of a stored document. A document the codec refuses, or cannot
/// write, has nothing to check.
fn round_trip(raw: &str, registry: &Registry) -> Vec<Broken> {
    let Ok(first) = parse_workbench(raw, registry) else {
        return Vec::new();
    };
    match serialize_workbench(&first, registry) {
        Ok(written) => written_round_trip(&first, &written, registry),
        Err(_) => Vec::new(),
    }
}

/// Every stored document of the case files, with its label and registry name.
fn documents() -> Vec<(String, String, String)> {
    let mut documents = Vec::new();
    let mut add = |label: String, raw: &str, registry: &str| {
        documents.push((label, raw.to_owned(), registry.to_owned()));
    };
    let codec = Cases::load("codec");
    for case in codec.section("cases") {
        add(
            format!("codec {}", case.label()),
            text(&case, "raw"),
            text(&case, "registry"),
        );
    }
    for file in ["commands", "compositions"] {
        let cases = Cases::load(file);
        for document in cases.shared("documents").as_array().expect("documents") {
            let label = format!("{file} {}", text(document, "name"));
            add(label, text(document, "raw"), text(document, "registry"));
        }
    }
    let presentations = Cases::load("presentations");
    for document in presentations
        .shared("documents")
        .as_array()
        .expect("documents")
    {
        let label = format!("presentations {}", text(document, "name"));
        add(label, text(document, "raw"), "demo");
    }
    let session = Cases::load("session");
    for script in session.section("scripts") {
        if let Some(raw) = script.get("stored").and_then(Json::as_str) {
            add(
                format!("session {}", script.label()),
                raw,
                text(&script, "registry"),
            );
        }
    }
    let history = Cases::load("history");
    for item in history.section("signatures") {
        if let Some(raw) = item.get("document").and_then(Json::as_str) {
            add(
                format!("history {}", item.label()),
                raw,
                text(&item, "registry"),
            );
        }
    }
    documents
}

#[test]
fn every_document_of_the_cases_survives_the_codec() {
    let documents = documents();
    let (mut read, mut explained) = (0, 0);
    let mut found = Vec::new();
    for (label, raw, name) in &documents {
        let registry = registry(name);
        read += usize::from(parse_workbench(raw, &registry).is_ok());
        let broken = unexplained(round_trip(raw, &registry), &mut explained);
        found.extend(broken.into_iter().map(|f| format!("{label}: {f}")));
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
    assert!(
        read >= 60,
        "{read} of {} documents read ({explained} differences of known gaps)",
        documents.len()
    );
}

#[test]
fn known_gaps_still_fail() {
    for gap in &KNOWN_GAPS {
        let registry = registry(gap.registry);
        let first = parse_workbench(gap.input, &registry)
            .unwrap_or_else(|e| panic!("{}: the input is refused: {e}", gap.name));
        let written = serialize_workbench(&first, &registry).expect("written");
        assert!(
            (gap.explains)(gap.input, &written),
            "{}: read then written, the input no longer changes as the gap says; if the gap \
             is closed, remove it from KNOWN_GAPS",
            gap.name
        );
    }
}
