//! The format of plugins' own data: what it reads back, what it refuses and why, the quota at
//! its limit and one byte past it, and the names of the files.

use geppio_plugin_api::{PluginId, PluginRef, Publisher};
use serde_json::{Value, json};

use super::*;
use crate::fixtures::{READER, STORE, installation};
use crate::identity::InstallationId;

fn value(value: Value) -> Json {
    Json::from_host_value(value).unwrap()
}

fn values(entries: &[(&str, Value)]) -> Values {
    let mut held = Values::default();
    for (key, entry) in entries {
        let entry = value(entry.clone());
        held.bytes += size(key, &entry);
        held.values.insert((*key).to_owned(), entry);
    }
    held
}

/// The JSON library's own markers, which its value type would read as something else.
const MARKERS: [&str; 2] = [
    "$serde_json::private::RawValue",
    "$serde_json::private::Number",
];

#[test]
fn a_file_reads_back_to_its_values_and_its_bytes() {
    let owner = installation(READER, 1);
    let held = values(&[
        ("count", json!(3)),
        ("notes", json!({"b": [1, 2.5, null], "a": "olá"})),
        ("ünïcode key", json!("value")),
        (MARKERS[0], json!({MARKERS[0]: "{\"a\":1,\"a\":2}"})),
        (MARKERS[1], json!({MARKERS[1]: "1e400"})),
    ]);
    let text = encode(&owner, &held).unwrap();
    assert!(text.starts_with(r#"{"kind":"geppio-plugin-data","version":1,"owner":"#));
    let read = decode(text.as_bytes(), &owner).unwrap();
    assert_eq!(read, held, "the markers are ordinary keys");
    assert_eq!(encode(&owner, &read).unwrap(), text, "the same bytes");
    assert_eq!(
        read.values[MARKERS[0]].value(),
        &json!({MARKERS[0]: "{\"a\":1,\"a\":2}"})
    );
}

/// A file of `owner` with these `values` written as `values` text.
fn file(owner: &Installation, values: &str) -> String {
    let who = owner_record(owner);
    format!(
        r#"{{"kind":"geppio-plugin-data","version":1,"owner":{{"publisher":"{}","id":"{}","installation":"{}"}},"values":{values}}}"#,
        who.publisher, who.id, who.installation
    )
}

#[test]
fn a_hostile_file_is_unreadable_and_says_why() {
    let owner = installation(READER, 1);
    let deep = format!("{}1{}", "[".repeat(33), "]".repeat(33));
    let long_key = "k".repeat(129);
    let big = format!(r#"{{"k":"{}"}}"#, "x".repeat(65_535));
    let many = format!(
        "{{{}}}",
        (0..1_025)
            .map(|n| format!(r#""k{n}":1"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    let cases: Vec<(String, DataFault)> = vec![
        (
            file(&owner, "{}").replace("geppio-plugin-data", "geppio-plugin-grants"),
            DataFault::Kind,
        ),
        (
            file(&owner, "{}").replace(r#""version":1"#, r#""version":2"#),
            DataFault::Version,
        ),
        ("not json".to_owned(), DataFault::Form),
        (file(&owner, r#"{"a":1,"a":2}"#), DataFault::Form),
        (file(&owner, r#"{"a":1,"a":2}"#), DataFault::Form),
        (file(&owner, "[]"), DataFault::Form),
        (
            file(&owner, "{}").replace(r#","values""#, r#","extra":1,"values""#),
            DataFault::Form,
        ),
        (file(&installation(STORE, 2), "{}"), DataFault::Owner),
        (file(&installation(READER, 3), "{}"), DataFault::Owner),
        (file(&owner, r#"{"":1}"#), DataFault::Key),
        (file(&owner, r#"{"a\u0001":1}"#), DataFault::Key),
        (
            file(&owner, &format!(r#"{{"{long_key}":1}}"#)),
            DataFault::Key,
        ),
        (
            file(&owner, &format!(r#"{{"k":{deep}}}"#)),
            DataFault::Value,
        ),
        (file(&owner, &big), DataFault::Value),
        (file(&owner, &many), DataFault::Quota),
        (
            format!("{}{}", file(&owner, "{}"), " ".repeat(FORMAT.max_bytes)),
            DataFault::Size,
        ),
    ];
    for (text, fault) in cases {
        assert_eq!(decode(text.as_bytes(), &owner), Err(fault), "{text:.120}");
    }
    assert_eq!(
        decode(&[0xff, 0xfe], &owner),
        Err(DataFault::Form),
        "not UTF-8"
    );
    // The JSON library's markers mean nothing here either: a value that holds one is the
    // object it is.
    for marker in MARKERS {
        let text = file(&owner, &format!(r#"{{"k":{{"{marker}":"1"}}}}"#));
        let read = decode(text.as_bytes(), &owner).unwrap();
        assert_eq!(read.values["k"].value(), &json!({marker: "1"}));
    }
}

/// Sixteen values of 65,533 bytes under three-byte keys: 1,048,576 bytes, the quota exactly.
fn at_the_quota(owner: &Installation, extra: usize) -> String {
    let entries: Vec<String> = (0..16)
        .map(|n| {
            let length = 65_531 + if n == 0 { extra } else { 0 };
            format!(r#""k{n:02}":"{}""#, "x".repeat(length))
        })
        .collect();
    file(owner, &format!("{{{}}}", entries.join(",")))
}

#[test]
fn the_quota_holds_at_its_limit_and_refuses_one_byte_past_it() {
    let owner = installation(READER, 1);
    let read = decode(at_the_quota(&owner, 0).as_bytes(), &owner).unwrap();
    assert_eq!(read.bytes, 1_048_576);
    assert_eq!(
        decode(at_the_quota(&owner, 1).as_bytes(), &owner),
        Err(DataFault::Quota)
    );
}

#[test]
fn the_largest_file_the_budget_allows_fits_its_limit() {
    let owner = Installation::new(
        PluginRef {
            publisher: Publisher::parse(&format!("key:{}", "f".repeat(64))).unwrap(),
            id: PluginId::parse(&format!("{}.{}", "a".repeat(32), "b".repeat(31))).unwrap(),
        },
        InstallationId::from_bytes([0xff; 16]),
    );
    // 1,024 keys of 128 bytes, each with a value of 896 bytes: 1 MiB exactly.
    let mut held = Values::default();
    for n in 0..1_024 {
        let key = format!("{n:0128}");
        let entry = value(json!("y".repeat(894)));
        held.bytes += size(&key, &entry);
        held.values.insert(key, entry);
    }
    assert_eq!(held.bytes, 1_048_576);
    let text = encode(&owner, &held).unwrap();
    assert!(text.len() <= FORMAT.max_bytes, "{} bytes", text.len());
    assert_eq!(decode(text.as_bytes(), &owner), Ok(held));
}

#[test]
fn every_part_of_the_identity_names_another_file() {
    let local = |id: &str, n: u8| installation(id, n);
    let signed = |id: &str, n: u8| {
        Installation::new(
            PluginRef {
                publisher: Publisher::parse(&format!("key:{}", "a".repeat(64))).unwrap(),
                id: PluginId::parse(id).unwrap(),
            },
            InstallationId::from_bytes([n; 16]),
        )
    };
    let owners = [
        local("acme.notes", 1),
        local("acme.notes", 2),
        local("acme.note", 1),
        local("acme.notess", 1),
        signed("acme.notes", 1),
    ];
    let names: Vec<String> = owners
        .iter()
        .map(|owner| {
            geppio_fs::profile::plugin_data_name(&identity(owner))
                .unwrap()
                .as_str()
                .to_owned()
        })
        .collect();
    for (n, name) in names.iter().enumerate() {
        assert_eq!(name.len(), 69);
        assert!(name.ends_with(".json"));
        assert_eq!(
            name.to_lowercase(),
            *name,
            "nothing for a file system to fold"
        );
        for other in &names[n + 1..] {
            assert_ne!(name, other);
        }
    }
    // The parts never run into one another.
    assert_ne!(
        identity(&local("acme.notes", 1)),
        identity(&local("acme.note", 1))
    );
}
