//! Text tables (`cases/tables.json`): what a pair of tables reads to, or its refusal with the
//! language, the problem and the pointer; and what the host shows of a manifest's
//! contributions with them. A case's `en` and `ptBr` are described as a manifest's case is.

use geppio_plugin_api::{ApiError, LocalText, Locale, Shown, Texts, manifest};
use serde_json::json;

use crate::common::{Cases, Json, Results, api_error, bytes, expand};

/// The tables of a case: `en`, and `ptBr` when it has one.
fn texts(cases: &Cases, case: &Json) -> Result<Texts, ApiError> {
    let shared = |name: &str| expand(cases.shared(name).as_str().unwrap_or_default());
    let en = bytes(&case["en"], shared);
    let pt_br = case.get("ptBr").map(|table| bytes(table, shared));
    Texts::parse(&en, pt_br.as_deref())
}

fn table(texts: &Texts, locale: Locale) -> Json {
    texts.table(locale).map_or(Json::Null, |table| {
        table
            .iter()
            .map(|(key, text)| (key.as_str().to_owned(), Json::from(text)))
            .collect()
    })
}

fn shown_text(text: Option<&LocalText>) -> Json {
    text.map_or(
        Json::Null,
        |text| json!({ "en": text.en(), "pt-BR": text.pt_br() }),
    )
}

fn shown(shown: &Shown) -> Json {
    json!({
        "title": shown_text(Some(shown.title())),
        "description": shown_text(shown.description()),
        "text": shown_text(shown.text()),
    })
}

#[test]
fn table_cases_match() {
    let cases = Cases::load("tables");
    let mut results = Results::new("tables");
    for section in ["valid", "invalid"] {
        for (id, case) in cases.section(section) {
            let result = match texts(&cases, case) {
                Ok(read) => {
                    assert_eq!(section, "valid", "{id} reads");
                    json!({ "en": table(&read, Locale::En), "pt-BR": table(&read, Locale::PtBr) })
                }
                Err(error) => {
                    assert_eq!(section, "invalid", "{id}: {error}");
                    api_error(&error)
                }
            };
            results.record(section, &id, result);
        }
    }
    let contributing = cases.shared("contributing").as_str().unwrap_or_default();
    let manifest = manifest::parse(contributing.as_bytes()).unwrap();
    for (id, case) in cases.section("shown") {
        let texts = texts(&cases, case).unwrap_or_else(|e| panic!("{id}: {e}"));
        let result = match manifest.shown(&texts) {
            Ok(all) => all
                .iter()
                .map(|(name, one)| (name.as_str().to_owned(), shown(one)))
                .collect(),
            Err(error) => api_error(&error),
        };
        results.record("shown", &id, result);
    }
    results.finish();
}
