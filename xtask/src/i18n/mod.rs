//! `check i18n`: the two text catalogs of `geppio-i18n` are in canonical form, define no id
//! twice and hold the same ids, and every id is used. An id is used when its `Msg` variant
//! appears in the non-test Rust source under `src/`, or when its pt-BR text is a string
//! literal there: the transitional lookup of sentences held as data.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::report::Violation;
use crate::rust_source;

pub const EN: &str = "src/geppio-i18n/locales/en.json";
pub const PT_BR: &str = "src/geppio-i18n/locales/pt-BR.json";
/// The folder whose Rust source may use the messages.
pub const SOURCE_FOLDER: &str = "src/";
const TEXT_DOC: &str = "docs/development/text.md";

/// What `check i18n` reads. A catalog that could not be found is `None`.
pub struct Inputs<'a> {
    pub en: Option<&'a str>,
    pub pt_br: Option<&'a str>,
    /// `(path, text)` of every `.rs` file under [`SOURCE_FOLDER`].
    pub rust_sources: &'a [(String, String)],
}

pub fn check(inputs: &Inputs<'_>) -> Vec<Violation> {
    let mut violations = Vec::new();
    let en = catalog(EN, inputs.en, &mut violations);
    let pt_br = catalog(PT_BR, inputs.pt_br, &mut violations);
    let (Some(en), Some(pt_br)) = (en, pt_br) else {
        return violations;
    };
    for id in en.keys().filter(|id| !pt_br.contains_key(*id)) {
        violations.push(Violation::new(
            PT_BR,
            format!("id `{id}` is missing (it is in {EN})"),
        ));
    }
    for id in pt_br.keys().filter(|id| !en.contains_key(*id)) {
        violations.push(Violation::new(
            EN,
            format!("id `{id}` is missing (it is in {PT_BR})"),
        ));
    }
    let used = Usage::of(inputs.rust_sources);
    for id in en.keys() {
        if !used.covers(id, pt_br.get(id).map(String::as_str)) {
            violations.push(Violation::new(
                EN,
                format!(
                    "id `{id}` is not used: neither `Msg::{}` nor its pt-BR text appears in \
                     non-test source under {SOURCE_FOLDER} ({TEXT_DOC})",
                    variant(id)
                ),
            ));
        }
    }
    violations
}

/// The catalog's entries, or `None` when it is missing or not a flat object of texts. Lines
/// that define an id twice and a text that is not in canonical form are violations.
fn catalog(
    path: &str,
    text: Option<&str>,
    violations: &mut Vec<Violation>,
) -> Option<BTreeMap<String, String>> {
    let Some(text) = text else {
        violations.push(Violation::new(path, "file not found"));
        return None;
    };
    let mut seen = BTreeSet::new();
    for (index, line) in text.lines().enumerate() {
        let id = line
            .strip_prefix(" \"")
            .and_then(|rest| rest.split_once("\": "));
        if let Some((id, _)) = id
            && !seen.insert(id)
        {
            violations.push(Violation::at(
                path,
                index + 1,
                format!("id `{id}` is defined twice"),
            ));
        }
    }
    let entries = match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(object)) => object
            .into_iter()
            .map(|(id, value)| value.as_str().map(|text| (id, text.to_owned())))
            .collect::<Option<BTreeMap<_, _>>>(),
        _ => None,
    };
    let Some(entries) = entries else {
        violations.push(Violation::new(
            path,
            "not a JSON object whose values are texts",
        ));
        return None;
    };
    if canonical(&entries) != text {
        violations.push(Violation::new(
            path,
            "not in canonical form: UTF-8, LF, one-space indent, ids sorted, a final newline",
        ));
    }
    Some(entries)
}

/// The catalog as it must be written.
pub fn canonical(entries: &BTreeMap<String, String>) -> String {
    if entries.is_empty() {
        return "{}\n".to_owned();
    }
    let quoted = |text: &str| Value::String(text.to_owned()).to_string();
    let lines: Vec<String> = entries
        .iter()
        .map(|(id, text)| format!(" {}: {}", quoted(id), quoted(text)))
        .collect();
    format!("{{\n{}\n}}\n", lines.join(",\n"))
}

/// The variant the build script generates for an id: `bars.archive_title` →
/// `BarsArchiveTitle`.
pub fn variant(id: &str) -> String {
    id.split(['.', '_'])
        .map(|word| {
            let mut characters = word.chars();
            characters.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + characters.as_str()
            })
        })
        .collect()
}

/// The `Msg` variants named and the string literals held by non-test source.
struct Usage {
    variants: BTreeSet<String>,
    literals: BTreeSet<String>,
}

impl Usage {
    fn of(sources: &[(String, String)]) -> Self {
        let mut usage = Self {
            variants: BTreeSet::new(),
            literals: BTreeSet::new(),
        };
        for (path, text) in sources {
            if is_test_file(path) {
                continue;
            }
            let code = non_test(text);
            usage.literals.extend(rust_source::literals(code));
            let stripped = rust_source::strip(code);
            for offset in rust_source::find_word(&stripped, "Msg") {
                let rest = &stripped[offset + "Msg".len()..];
                if let Some(rest) = rest.strip_prefix("::") {
                    let name: String = rest
                        .chars()
                        .take_while(|c| rust_source::is_identifier_char(*c))
                        .collect();
                    usage.variants.insert(name);
                }
            }
        }
        usage
    }

    fn covers(&self, id: &str, portuguese: Option<&str>) -> bool {
        self.variants.contains(&variant(id))
            || portuguese.is_some_and(|text| self.literals.contains(text))
    }
}

/// Test files are `tests.rs` and the files under a `tests/` folder.
fn is_test_file(path: &str) -> bool {
    path.ends_with("/tests.rs") || path.split('/').any(|part| part == "tests")
}

/// The source up to the first line that is exactly `#[cfg(test)]`.
fn non_test(text: &str) -> &str {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_end_matches(['\n', '\r']) == "#[cfg(test)]" {
            break;
        }
        offset += line.len();
    }
    &text[..offset]
}

#[cfg(test)]
mod tests;
