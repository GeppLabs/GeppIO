//! Display texts (`cases/texts.json`): a plugin's names and purposes against the display rules.
//! A case's text is its `text` followed by the characters of its `codes`, so the case file
//! holds no control, direction or invisible character itself.

use geppio_plugin_api::text::check;
use serde_json::json;

use crate::common::{Cases, Json, Results, expand};

#[test]
fn text_cases_match() {
    let cases = Cases::load("texts");
    let mut results = Results::new("texts");
    for (id, case) in cases.section("display") {
        let mut text = expand(case.get("text").and_then(Json::as_str).unwrap_or_default());
        if let Some(repeat) = case.get("repeat").and_then(Json::as_u64) {
            text = text.repeat(repeat as usize);
        }
        for code in case
            .get("codes")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
        {
            let code = code.as_u64().unwrap_or_else(|| panic!("{id}")) as u32;
            text.push(char::from_u32(code).unwrap_or_else(|| panic!("{id}: U+{code:X}")));
        }
        let units = case["units"].as_u64().unwrap_or_else(|| panic!("{id}")) as usize;
        let result = match check(&text, units) {
            Ok(()) => json!("ok"),
            Err(problem) => json!(problem.name()),
        };
        results.record("display", &id, result);
    }
    results.finish();
}
