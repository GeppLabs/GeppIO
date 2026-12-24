//! Trees (`cases/views.json`): the canonical form of what a view file reads to, or its refusal
//! with the problem and the pointer. A case's `view` is the tree of its file, written as JSON,
//! in which `{U+XXXX}` names a character the case file does not hold itself; a case without one
//! describes its bytes as a manifest's case does.

use geppio_plugin_api::{ApiLevel, Tree};

use crate::common::{Cases, Json, Results, api_error, bytes, expand};

/// The bytes of a case's file.
fn file(cases: &Cases, case: &Json) -> Vec<u8> {
    let shared = |name: &str| expand(cases.shared(name).as_str().unwrap_or_default());
    match case.get("view") {
        Some(view) => shared("file")
            .replace("VIEW", &expand(&view.to_string()))
            .into_bytes(),
        None => bytes(case, shared),
    }
}

#[test]
fn view_cases_match() {
    let cases = Cases::load("views");
    let mut results = Results::new("views");
    for section in ["valid", "invalid"] {
        for (id, case) in cases.section(section) {
            let result = match Tree::parse_file(&file(&cases, case), ApiLevel::CURRENT) {
                Ok(tree) => {
                    assert_eq!(section, "valid", "{id} reads");
                    let written = tree.canonical_json();
                    serde_json::from_str(&written).unwrap_or_else(|e| panic!("{id}: {e}"))
                }
                Err(error) => {
                    assert_eq!(section, "invalid", "{id}: {error}");
                    api_error(&error)
                }
            };
            results.record(section, &id, result);
        }
    }
    results.finish();
}
