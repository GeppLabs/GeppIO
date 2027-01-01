//! The grants file's format: what it writes, that it reads it back to the same bytes, every
//! refusal of its checks, and that the largest file the store can hold fits its limit.

use geppio_format::FormatError;
use geppio_plugin_api::{Capability, EndpointKind};
use serde_json::{Value, json};

use super::*;
use crate::fixtures::*;
use crate::grant::{Ask, Lifetime};
use crate::time::Time;

const T0: u64 = 1_765_000_000_000;
const READER_ID: &str = "01010101010101010101010101010101";
const STORE_ID: &str = "02020202020202020202020202020202";
/// The longest id a plugin has.
const LONGEST: &str = "gepplabs.agents-agents-agents-agents.agents-agents-agents-agents";

/// The reader's advanced mode on; budget.memory up to 48 MiB until revoked; background
/// persistence for the session (not stored); store.get until revoked; store.put until
/// revoked, waiting for a confirmation of the provider's changed purpose.
pub(super) fn sample() -> GrantStore {
    let (reader, provider) = (installation(READER, 1), installation(STORE, 2));
    let (manifest, provider_manifest) = (reader_manifest(), store_manifest());
    let now = Time::from_millis(T0);
    let mut store = GrantStore::new();
    store.set_advanced(&reader, true, now).unwrap();
    let asks = [
        Ask::Capability {
            capability: Capability::BudgetMemory,
            scope: Some(memory_scope(48)),
            lifetime: Lifetime::UntilRevoked,
        },
        Ask::Capability {
            capability: Capability::BackgroundPersistent,
            scope: None,
            lifetime: Lifetime::Session,
        },
    ];
    for ask in asks {
        store.give(&reader, &manifest, ask, now).unwrap();
    }
    for endpoint in [store_get(), key(EndpointKind::Command, "store.put", 1)] {
        let ask = Ask::Edge {
            provider: &provider,
            provider_manifest: &provider_manifest,
            key: endpoint,
            lifetime: Lifetime::UntilRevoked,
        };
        store.give(&reader, &manifest, ask, now).unwrap();
    }
    let changed = crate::fixtures::manifest(
        STORE,
        json!([]),
        json!([
            exposure("service", "store.get", 1, false, "Reads a stored note."),
            exposure("command", "store.put", 1, true, "Stores and shares a note."),
        ]),
        json!([]),
    );
    store.reconcile(&provider, &changed, now);
    store
}

/// Reads `bytes` at the sample's moment.
fn at_load(bytes: &[u8]) -> Result<GrantStore, HostError> {
    decode(bytes, TABLE, Time::from_millis(T0))
}

fn holder(id: &str, installation: &str) -> String {
    format!(r#"{{"publisher":"local","id":"{id}","installation":"{installation}"}}"#)
}

#[test]
fn the_file_holds_what_is_kept_until_revoked_in_a_fixed_order() {
    let reader = holder(READER, READER_ID);
    let provider = holder(STORE, STORE_ID);
    let tail = format!(r#""source":"person","given":{T0},"used":{T0},"waiting""#);
    let expected = [
        r#"{"kind":"geppio-plugin-grants","version":2,"#.to_owned(),
        format!(r#""advanced":[{reader}],"#),
        format!(r#""capabilities":[{{"holder":{reader},"name":"budget.memory","#),
        format!(r#""scope":{{"memoryMiB":48}},"purpose":{{"en":"Keeps a day of samples in memory."}},{tail}:false}}],"#),
        format!(r#""edges":[{{"holder":{reader},"provider":{provider},"kind":"service","name":"store.get","version":1,"protected":false,"#),
        format!(r#""purpose":{{"en":"Reads notes to show them."}},"exposurePurpose":{{"en":"Reads a stored note."}},{tail}:false}},"#),
        format!(r#"{{"holder":{reader},"provider":{provider},"kind":"command","name":"store.put","version":1,"protected":true,"#),
        format!(r#""purpose":{{"en":"Saves notes."}},"exposurePurpose":{{"en":"Stores a note."}},{tail}:true}}],"#),
        r#""programs":[],"folders":[]}"#.to_owned(),
    ]
    .concat();
    assert_eq!(encode(&sample()).unwrap(), expected);
}

#[test]
fn reading_then_writing_gives_the_same_bytes() {
    let written = encode(&sample()).unwrap();
    let read = at_load(written.as_bytes()).unwrap();
    assert_eq!(encode(&read).unwrap(), written);
    assert_eq!(read.grants().count(), 3, "the session grant is not stored");
    assert!(
        read.grants()
            .all(|grant| grant.lifetime() == Lifetime::UntilRevoked)
    );
    assert_eq!(read.grants().filter(|grant| grant.waiting()).count(), 1);
    assert!(read.advanced(&installation(READER, 1)));
    let empty = encode(&GrantStore::new()).unwrap();
    assert_eq!(
        empty,
        r#"{"kind":"geppio-plugin-grants","version":2,"advanced":[],"capabilities":[],"edges":[],"programs":[],"folders":[]}"#
    );
    assert_eq!(at_load(empty.as_bytes()).unwrap().grants().count(), 0);
}

fn sample_value() -> Value {
    serde_json::from_str(&encode(&sample()).unwrap()).unwrap()
}

fn refused(change: impl FnOnce(&mut Value)) -> HostError {
    let mut value = sample_value();
    change(&mut value);
    at_load(value.to_string().as_bytes())
        .map(|_| ())
        .unwrap_err()
}

fn invalid(change: impl FnOnce(&mut Value)) -> Invalid {
    match refused(change) {
        HostError::Invalid(invalid) => invalid,
        other => panic!("not an invalid grant: {other:?}"),
    }
}

fn malformed(change: impl FnOnce(&mut Value)) -> bool {
    matches!(
        refused(change),
        HostError::Format(FormatError::Malformed(_))
    )
}

#[test]
fn the_envelope_and_the_record_are_read_strictly() {
    assert_eq!(
        refused(|v| v["kind"] = json!("geppio-plugin")),
        HostError::Format(FormatError::WrongKind)
    );
    for version in [1, 3] {
        assert_eq!(
            refused(|v| v["version"] = json!(version)),
            HostError::Format(FormatError::UnsupportedVersion)
        );
    }
    assert!(malformed(|v| v["notes"] = json!([])));
    assert!(malformed(|v| v["capabilities"][0]["expires"] = json!(0)));
    assert!(malformed(|v| {
        v["edges"][0].as_object_mut().unwrap().remove("waiting");
    }));
    assert!(malformed(|v| v["capabilities"][0]["given"] = json!(1.0)));
    assert!(malformed(|v| v["capabilities"][0]["given"] = json!(-1)));
    assert!(malformed(
        |v| v["capabilities"][0]["purpose"]["pt-BR"] = Value::Null
    ));
    assert!(malformed(|v| v["advanced"] = json!({})));
    let text = encode(&sample()).unwrap();
    let repeated = text.replacen(
        r#""waiting":false"#,
        r#""waiting":false,"waiting":false"#,
        1,
    );
    assert_eq!(
        at_load(repeated.as_bytes()).map(|_| ()),
        Err(HostError::Format(FormatError::DuplicateKey))
    );
    let mut bytes = text.clone().into_bytes();
    bytes.insert(20, 0xff);
    assert!(matches!(
        at_load(&bytes),
        Err(HostError::Format(FormatError::Malformed(_)))
    ));
    let marked = format!("\u{feff}{text}");
    assert!(matches!(
        at_load(marked.as_bytes()),
        Err(HostError::Format(_))
    ));
    let large = format!("{text}{}", " ".repeat(FORMAT.max_bytes));
    assert_eq!(
        at_load(large.as_bytes()).map(|_| ()),
        Err(HostError::Format(FormatError::TooLarge))
    );
}

#[test]
fn a_grant_names_only_a_capability_a_person_can_grant() {
    for name in [
        "storage",
        "log",
        "timer",
        "ui.surface",
        "ui.command",
        "documents.read",
        "terminal.session",
        "net.fetch",
        "process.run",
        "programs.run",
        "grants.change",
        "Budget.memory",
        "budget",
    ] {
        assert_eq!(
            invalid(|v| v["capabilities"][0]["name"] = json!(name)),
            Invalid::Capability,
            "{name}"
        );
    }
}

#[test]
fn a_grant_of_the_interface_is_kept_without_the_advanced_mode() {
    let names = ["ui.widget", "ui.panel", "status.item"];
    let kinds = [
        Capability::Widget,
        Capability::Panel,
        Capability::StatusItem,
    ];
    let declared: Vec<Value> = names
        .iter()
        .map(|name| declaration(name, "Shows notes."))
        .collect();
    let (reader, manifest) = (installation(READER, 1), interface(READER, declared.into()));
    let mut store = GrantStore::new();
    for capability in kinds {
        let ask = Ask::Capability {
            capability,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        store
            .give(&reader, &manifest, ask, Time::from_millis(T0))
            .unwrap();
    }
    let written = encode(&store).unwrap();
    for name in names {
        let record = format!(r#""name":"{name}","purpose":{{"en":"Shows notes."}}"#);
        assert_eq!(written.matches(&record).count(), 1, "{name}");
    }
    let read = at_load(written.as_bytes()).unwrap();
    assert!(!read.advanced(&reader));
    for capability in kinds {
        let subject = crate::grant::Subject::Capability(capability);
        let grant = read.find(&reader, &subject).unwrap();
        assert!(!grant.waiting(), "{capability:?}");
    }
    assert_eq!(encode(&read).unwrap(), written);
    // None of them has a scope.
    let mut scoped: Value = serde_json::from_str(&written).unwrap();
    scoped["capabilities"][0]["scope"] = json!({"memoryMiB": 48});
    assert_eq!(
        at_load(scoped.to_string().as_bytes()).map(|_| ()),
        Err(HostError::Invalid(Invalid::Scope))
    );
}

#[test]
fn a_scope_is_present_exactly_when_the_capability_has_one() {
    assert_eq!(
        invalid(|v| {
            v["capabilities"][0]
                .as_object_mut()
                .unwrap()
                .remove("scope");
        }),
        Invalid::Scope
    );
    assert_eq!(
        invalid(|v| v["capabilities"][0]["scope"] = Value::Null),
        Invalid::Scope
    );
    assert_eq!(
        invalid(|v| v["capabilities"][0]["scope"] = json!({"memoryMiB": 129})),
        Invalid::Scope
    );
    assert_eq!(
        invalid(|v| v["capabilities"][0]["scope"] = json!({"eventMs": 3000})),
        Invalid::Scope
    );
    assert_eq!(
        invalid(|v| v["capabilities"][0]["scope"] = json!({"memoryMiB": 48, "eventMs": 3000})),
        Invalid::Scope
    );
    assert_eq!(
        invalid(|v| v["capabilities"][0]["name"] = json!("background.persistent")),
        Invalid::Scope
    );
}

#[test]
fn purposes_sources_and_times_are_checked() {
    assert_eq!(
        invalid(|v| v["capabilities"][0]["purpose"]["en"] = json!("")),
        Invalid::Purpose
    );
    assert_eq!(
        invalid(|v| v["capabilities"][0]["purpose"]["en"] = json!("Keeps\u{202e} samples")),
        Invalid::Purpose
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["exposurePurpose"]["pt-BR"] = json!(" Lê")),
        Invalid::Purpose
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["purpose"]["en"] = json!("x".repeat(121))),
        Invalid::Purpose
    );
    assert_eq!(
        invalid(|v| v["capabilities"][0]["source"] = json!("assembly")),
        Invalid::Source,
        "reserved"
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["source"] = json!("Person")),
        Invalid::Source
    );
    assert_eq!(
        invalid(|v| v["capabilities"][0]["used"] = json!(1u64 << 53)),
        Invalid::Time
    );
    assert_eq!(
        invalid(|v| v["edges"][1]["given"] = json!(1u64 << 53)),
        Invalid::Time
    );
    let max = (1u64 << 53) - 1;
    let mut value = sample_value();
    value["capabilities"][0]["used"] = json!(max);
    assert!(
        at_load(value.to_string().as_bytes()).is_ok(),
        "2^53 - 1 is a time"
    );
}

#[test]
fn installations_are_read_by_their_grammars_and_name_one_plugin() {
    assert_eq!(
        invalid(|v| v["advanced"][0]["publisher"] = json!("official")),
        Invalid::Publisher,
        "reserved"
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["provider"]["publisher"] = json!("key:00")),
        Invalid::Publisher
    );
    assert_eq!(
        invalid(|v| v["capabilities"][0]["holder"]["id"] = json!("geppio.notes")),
        Invalid::PluginId
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["holder"]["id"] = json!("Acme.reader")),
        Invalid::PluginId
    );
    assert_eq!(
        invalid(|v| v["advanced"][0]["installation"] = json!("0101")),
        Invalid::InstallationId
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["provider"]["installation"] = json!(READER_ID)),
        Invalid::InstallationId,
        "one installation id, two plugins"
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["provider"] = v["edges"][0]["holder"].clone()),
        Invalid::SelfEdge
    );
    assert_eq!(
        invalid(|v| {
            v["edges"][0]["provider"]["id"] = json!(READER);
            v["edges"][0]["provider"]["installation"] = json!("03030303030303030303030303030303");
        }),
        Invalid::SelfEdge,
        "another installation of the same plugin"
    );
}

#[test]
fn an_edge_names_an_endpoint_of_the_vocabulary() {
    assert_eq!(
        invalid(|v| v["edges"][0]["kind"] = json!("slot")),
        Invalid::Endpoint,
        "reserved"
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["kind"] = json!("Service")),
        Invalid::Endpoint
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["name"] = json!("geppio.notes")),
        Invalid::Endpoint
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["name"] = json!("store..get")),
        Invalid::Endpoint
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["version"] = json!(0)),
        Invalid::Endpoint
    );
    assert_eq!(
        invalid(|v| v["edges"][0]["version"] = json!(256)),
        Invalid::Endpoint
    );
}

#[test]
fn nothing_is_held_twice_and_no_advanced_grant_without_the_mode() {
    assert_eq!(
        invalid(|v| {
            let copy = v["capabilities"][0].clone();
            v["capabilities"].as_array_mut().unwrap().push(copy);
        }),
        Invalid::Duplicate
    );
    assert_eq!(
        invalid(|v| {
            let copy = v["edges"][1].clone();
            v["edges"].as_array_mut().unwrap().push(copy);
        }),
        Invalid::Duplicate
    );
    assert_eq!(
        invalid(|v| {
            let copy = v["advanced"][0].clone();
            v["advanced"].as_array_mut().unwrap().push(copy);
        }),
        Invalid::Duplicate
    );
    assert_eq!(invalid(|v| v["advanced"] = json!([])), Invalid::AdvancedOff);
    assert_eq!(
        invalid(|v| v["advanced"] = Value::Array(vec![v["advanced"][0].clone(); MAX_ADVANCED + 1])),
        Invalid::TooMany
    );
    assert_eq!(
        invalid(|v| v["edges"] = Value::Array(vec![v["edges"][0].clone(); MAX_GRANTS])),
        Invalid::TooMany,
        "with the capability grant, one more than the file holds"
    );
}

/// The largest file the store can write: every list full, every id, name and purpose at its
/// longest (purposes and paths of characters three bytes long in UTF-8), every number at its
/// largest.
#[test]
fn the_largest_file_fits_its_limit() {
    let fingerprint = "0f".repeat(32);
    let first = format!("{}.{}", "a".repeat(32), "b".repeat(31));
    let second = format!("{}.{}", "c".repeat(32), "d".repeat(31));
    let endpoint = format!("{}.{}", "e".repeat(32), "f".repeat(31));
    assert_eq!((first.len(), endpoint.len()), (64, 64));
    let purpose = json!({"en": "\u{20ac}".repeat(120), "pt-BR": "\u{20ac}".repeat(120)});
    let max = (1u64 << 53) - 1;
    let installation = |plugin: &str, n: usize| {
        json!({"publisher": format!("key:{fingerprint}"), "id": plugin,
               "installation": format!("{n:032x}")})
    };
    let own = |n: usize| json!({"publisher": "official", "id": LONGEST, "installation": format!("{:032x}", n + 5_000)});
    let advanced: Vec<Value> = (0..MAX_ADVANCED).map(|n| installation(&first, n)).collect();
    let edges: Vec<Value> = (0..MAX_GRANTS)
        .map(|n| {
            json!({"holder": installation(&first, n), "provider": installation(&second, MAX_GRANTS),
                   "kind": "service", "name": endpoint, "version": 255, "protected": false, "purpose": purpose,
                   "exposurePurpose": purpose, "source": "person", "given": max, "used": max,
                   "waiting": false})
        })
        .collect();
    // GeppIO's own plugins fill the two other lists, each entry with all it may hold.
    let advanced: Vec<Value> = (0..MAX_ADVANCED)
        .map(|n| {
            if n < MAX_PROGRAMS {
                own(n)
            } else {
                advanced[n].clone()
            }
        })
        .collect();
    let path = format!(r"C:\{}\{}", "\u{20ac}".repeat(128), "\u{20ac}".repeat(127));
    let identity = [u64::MAX.to_string().as_str(); 3].join(":");
    let variables: Vec<(String, String)> = ('A'..='P')
        .map(|name| {
            (
                name.to_string(),
                "x".repeat(if name == 'P' { 106 } else { 256 }),
            )
        })
        .collect();
    let part = |part: &str| {
        json!({"part": part, "path": path, "identity": identity, "size": 1u64 << 30,
               "changed": u64::MAX.to_string(), "sha256": fingerprint,
               "signer": {"name": "\u{20ac}".repeat(128), "subject": fingerprint}})
    };
    let programs: Vec<Value> = (0..MAX_PROGRAMS)
        .map(|n| {
            json!({"holder": own(n), "program": {"name": "a".repeat(64), "purpose": purpose,
                                                 "set": variables},
                   "path": path, "shape": "script",
                   "files": [part("program"), part("script"), part("batch")],
                   "given": max, "used": max, "waiting": false})
        })
        .collect();
    let folders: Vec<Value> = (0..MAX_FOLDERS)
        .map(|n| {
            json!({"holder": own(n), "name": first, "purpose": purpose, "path": path,
                   "identity": identity, "files": vec!["a".repeat(64); 8], "depth": 8,
                   "given": max, "used": max, "waiting": false})
        })
        .collect();
    let file = json!({"kind": "geppio-plugin-grants", "version": 2, "advanced": advanced,
                      "capabilities": [], "edges": edges, "programs": programs,
                      "folders": folders});
    let table = Pinned::testing(&[LONGEST]);
    let store = read(file.to_string().as_bytes(), table).unwrap();
    let written = encode(&store).unwrap();
    assert!(
        written.len() <= FORMAT.max_bytes,
        "{} > {}",
        written.len(),
        FORMAT.max_bytes
    );
    assert_eq!(
        read(written.as_bytes(), table).map(|s| s.grants().count()),
        Ok(MAX_GRANTS + MAX_PROGRAMS + MAX_FOLDERS)
    );
}

#[test]
fn an_edge_records_whether_the_person_approved_it_protected() {
    assert!(malformed(|v| {
        v["edges"][0].as_object_mut().unwrap().remove("protected");
    }));
    assert!(malformed(|v| v["edges"][0]["protected"] = json!("yes")));
    let read = at_load(encode(&sample()).unwrap().as_bytes()).unwrap();
    let protected: Vec<bool> = read
        .grants()
        .filter(|grant| matches!(grant.subject(), crate::grant::Subject::Edge(_)))
        .map(|grant| grant.approved_protected())
        .collect();
    assert_eq!(protected, vec![false, true]);
}

#[test]
fn a_time_in_the_future_is_brought_back_to_the_moment_of_the_load() {
    let ahead = T0 + 10 * crate::time::DAY;
    let mut value = sample_value();
    value["capabilities"][0]["given"] = json!(ahead);
    value["capabilities"][0]["used"] = json!(ahead);
    value["edges"][0]["used"] = json!(ahead);
    let store = at_load(value.to_string().as_bytes()).unwrap();
    for grant in store.grants() {
        assert!(
            grant.given().millis() <= T0 && grant.used().millis() <= T0,
            "{grant:?}"
        );
    }
    assert!(store.revision() != 0, "a change to write");
    let untouched = at_load(encode(&sample()).unwrap().as_bytes()).unwrap();
    assert_eq!(
        untouched.revision(),
        0,
        "nothing in the future: nothing to write"
    );
}
