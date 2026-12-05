//! The codec's round trips: writing a document that was read and reading it back gives the
//! same document, and writing that again gives the same bytes. Checked over every document
//! the case files hold and, from [`super::session`], every committed draft.
//!
//! [`KNOWN_GAPS`] lists the round trips the model does not keep today (none). A difference
//! one of them explains is counted, not failed; each gap's smallest input is asserted to fail
//! still, so the list ends with the gap.

use crate::common::json::Json;
use geppio_core::workbench::{
    Registry, WorkbenchSnapshot, initial_workbench, parse_workbench, serialize_workbench,
    snapshot_json,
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

/// No known gap: every stored document reads back as itself and writes the same bytes.
pub const KNOWN_GAPS: [KnownGap; 0] = [];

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
fn the_initial_workbench_writes_the_same_bytes_after_a_read() {
    let registry = registry("production");
    let written = serialize_workbench(&initial_workbench(), &registry).expect("written");
    let read = parse_workbench(&written, &registry).expect("read");
    assert_eq!(snapshot_json(&read), snapshot_json(&initial_workbench()));
    assert_eq!(
        serialize_workbench(&read, &registry).as_deref(),
        Ok(written.as_str())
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
