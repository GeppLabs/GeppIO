//! Manifests (`cases/manifests.json`): every example of the design read to its canonical form,
//! and every refusal with its problem and pointer. Every manifest read also reads back from
//! its canonical text as the same manifest.

use geppio_plugin_api::{ApiLevel, manifest};

use crate::common::{Cases, Json, Results, api_error, bytes, expand};

#[test]
fn manifest_cases_match() {
    let cases = Cases::load("manifests");
    let mut results = Results::new("manifests");
    let shared = |name: &str| expand(cases.shared(name).as_str().unwrap_or_default());
    for section in ["valid", "invalid"] {
        for (id, case) in cases.section(section) {
            let bytes = bytes(case, shared);
            let host = case
                .get("host")
                .and_then(Json::as_str)
                .map_or(ApiLevel::CURRENT, |level| {
                    ApiLevel::parse(level).unwrap_or_else(|e| panic!("{level}: {e:?}"))
                });
            let result = match manifest::parse_at(&bytes, host) {
                Ok(read) => {
                    assert_eq!(section, "valid", "{id} reads");
                    let canonical = read.canonical_json();
                    let again = manifest::parse_at(canonical.as_bytes(), host)
                        .unwrap_or_else(|e| panic!("{id}: its canonical text: {e}"));
                    assert_eq!(again, read, "{id}");
                    assert_eq!(again.canonical_json(), canonical, "{id}");
                    serde_json::from_str::<Json>(&canonical).unwrap_or_else(|e| panic!("{id}: {e}"))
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
