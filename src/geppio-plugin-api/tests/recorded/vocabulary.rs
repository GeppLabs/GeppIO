//! The vocabulary (`cases/vocabulary.json`, each case named by the word it asks about): what
//! each capability name is (known, reserved, never or unknown) with a known one's tier, scope,
//! minor and texts; what each method name is with its authority and params; what each
//! top-level manifest field is (known, never, reserved or unknown).

use geppio_plugin_api::capability::{Lookup, lookup};
use geppio_plugin_api::manifest::{FIELDS, NEVER_FIELDS, RESERVED_FIELDS};
use geppio_plugin_api::protocol::{Authority, Method};
use geppio_plugin_api::{ApiLevel, ScopeKind};
use serde_json::json;

use crate::common::{Cases, Json, Results};

fn scope_name(kind: ScopeKind) -> &'static str {
    match kind {
        ScopeKind::None => "none",
        ScopeKind::Memory => "memory",
        ScopeKind::Time => "time",
        ScopeKind::Storage => "storage",
        ScopeKind::Origins => "origins",
        ScopeKind::Prefixes => "prefixes",
        ScopeKind::Access => "access",
    }
}

#[test]
fn vocabulary_cases_match() {
    let cases = Cases::load("vocabulary");
    let mut results = Results::new("vocabulary");
    for (id, case) in cases.section("capabilities") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        let result = match lookup(name) {
            Lookup::Known(c) => json!({
                "lookup": "known",
                "tier": c.tier().number(),
                "implicit": c.implicit(),
                "scope": scope_name(c.scope_kind()),
                "since": c.since(),
                "display": c.display_message(),
                "grant": c.grant_message(),
            }),
            Lookup::Reserved => json!({ "lookup": "reserved" }),
            Lookup::Never => json!({ "lookup": "never" }),
            Lookup::Unknown => json!({ "lookup": "unknown" }),
        };
        results.record("capabilities", &id, result);
    }
    for (id, case) in cases.section("methods") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        let result = match Method::lookup(name, ApiLevel::CURRENT) {
            Some(method) => {
                let spec = method.spec();
                let authority = match spec.authority {
                    Authority::Capability(c) => json!({ "capability": c.name() }),
                    Authority::Edge => json!("edge"),
                    Authority::OwnExposure => json!("ownExposure"),
                };
                let params: Vec<Json> = spec
                    .params
                    .iter()
                    .map(|p| json!({ "name": p.name, "required": p.required, "since": p.since }))
                    .collect();
                json!({ "authority": authority, "since": spec.since, "params": params })
            }
            None => json!("unknown"),
        };
        results.record("methods", &id, result);
    }
    for (id, case) in cases.section("fields") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        let result = match FIELDS.iter().find(|(field, _)| *field == name) {
            Some((_, since)) => json!({ "field": "known", "since": since }),
            None if NEVER_FIELDS.contains(&name) => json!({ "field": "never" }),
            None if RESERVED_FIELDS.contains(&name) => json!({ "field": "reserved" }),
            None => json!({ "field": "unknown" }),
        };
        results.record("fields", &id, result);
    }
    results.finish();
}
