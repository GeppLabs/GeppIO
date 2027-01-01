//! Scopes (`cases/scopes.json`): each grammar read to its JSON or its problem, and `within`
//! over pairs of scopes, the edge cases of the design among them (ports, internationalized
//! names, trailing dots, IP literals, special-use names, prefixes and case, the whole project,
//! repeated items).

use geppio_format::Plain;
use geppio_plugin_api::scope::{Scope, ScopeKind};
use serde_json::json;

use crate::common::{Cases, Json, Results, api_error};

fn kind(case: &Json) -> ScopeKind {
    match case["kind"].as_str() {
        Some("none") => ScopeKind::None,
        Some("memory") => ScopeKind::Memory,
        Some("time") => ScopeKind::Time,
        Some("storage") => ScopeKind::Storage,
        Some("origins") => ScopeKind::Origins,
        Some("prefixes") => ScopeKind::Prefixes,
        Some("access") => ScopeKind::Access,
        Some("programs") => ScopeKind::Programs,
        _ => panic!("no kind: {case}"),
    }
}

fn read(kind: ScopeKind, value: &Json) -> Result<Scope, geppio_plugin_api::ApiError> {
    let plain = Plain::from_host_value(value.clone()).unwrap_or_else(|e| panic!("{value}: {e}"));
    Scope::parse(kind, &plain)
}

#[test]
fn scope_cases_match() {
    let cases = Cases::load("scopes");
    let mut results = Results::new("scopes");
    for (id, case) in cases.section("parse") {
        let result = match read(kind(case), &case["value"]) {
            Ok(scope) => {
                let again = read(kind(case), &scope.to_json());
                assert_eq!(again.as_ref(), Ok(&scope), "{id}: round trip");
                json!({ "scope": scope.to_json() })
            }
            Err(error) => api_error(&error),
        };
        results.record("parse", &id, result);
    }
    for (id, case) in cases.section("within") {
        let narrow = read(kind(case), &case["self"]).unwrap_or_else(|e| panic!("{id}: {e}"));
        let wide = read(kind(case), &case["wider"]).unwrap_or_else(|e| panic!("{id}: {e}"));
        results.record("within", &id, Json::Bool(narrow.within(&wide)));
    }
    results.finish();
}
