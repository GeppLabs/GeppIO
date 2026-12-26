//! `check i18n`: the two text catalogs of `geppio-i18n` are in canonical form, define no id
//! twice and hold the same ids, and every id is used: its `Msg` variant appears in the
//! non-test Rust source under `src/`, or the plugin contract names it among its message ids
//! (`geppio_plugin_api::messages`, which cannot name `Msg`: each of those ids must then be in
//! both catalogs). That source holds no lookup of a text by its pt-BR
//! sentence and no string literal with a non-ASCII letter outside the allowlist
//! ([`literals`]): user-facing text lives in the catalogs. The libraries hold no pt-BR text
//! of the catalogs at all ([`libraries`]).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::report::Violation;
use crate::{rust_source, size};

mod libraries;
mod literals;

pub use literals::ALLOWLIST;

pub const EN: &str = "src/geppio-i18n/locales/en.json";
pub const PT_BR: &str = "src/geppio-i18n/locales/pt-BR.json";
/// The folder whose Rust source may use the messages.
pub const SOURCE_FOLDER: &str = "src/";
const TEXT_DOC: &str = "docs/development/text.md";

/// What `check i18n` reads. A catalog that could not be found is `None`.
pub struct Inputs<'a> {
    pub en: Option<&'a str>,
    pub pt_br: Option<&'a str>,
    /// `(path, text)` of every `.rs` file under [`SOURCE_FOLDER`] and of the libraries' (under
    /// [`crate::sibling::SOURCES`]).
    pub rust_sources: &'a [(String, String)],
    /// The text of [`ALLOWLIST`]; `None` when the file does not exist.
    pub allowlist: Option<&'a str>,
    /// The message ids the plugin contract names.
    pub contract: &'a [&'a str],
}

/// Where the plugin contract's message ids are defined.
pub const CONTRACT_MESSAGES: &str = "src/geppio-plugin-api/src/messages.rs";

pub fn check(inputs: &Inputs<'_>) -> Vec<Violation> {
    let mut violations = literals::check(inputs.rust_sources, inputs.allowlist);
    let en = catalog(EN, inputs.en, &mut violations);
    let pt_br = catalog(PT_BR, inputs.pt_br, &mut violations);
    let (Some(en), Some(pt_br)) = (en, pt_br) else {
        return violations;
    };
    violations.extend(libraries::check(&en, &pt_br, inputs.rust_sources));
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
    for id in inputs.contract {
        for (path, catalog) in [(EN, &en), (PT_BR, &pt_br)] {
            if !catalog.contains_key(*id) {
                violations.push(Violation::new(
                    path,
                    format!(
                        "id `{id}` is missing: the plugin contract names it ({CONTRACT_MESSAGES})"
                    ),
                ));
            }
        }
    }
    let mut used = variants_used(inputs.rust_sources);
    used.extend(inputs.contract.iter().map(|id| variant(id)));
    for id in en.keys() {
        if !used.contains(&variant(id)) {
            violations.push(Violation::new(
                EN,
                format!(
                    "id `{id}` is not used: `Msg::{}` appears in no non-test source under \
                     {SOURCE_FOLDER} ({TEXT_DOC})",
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

/// The `Msg` variants named by non-test source under [`SOURCE_FOLDER`].
fn variants_used(sources: &[(String, String)]) -> BTreeSet<String> {
    let mut variants = BTreeSet::new();
    for (path, text) in sources {
        if is_test_file(path) || !path.starts_with(SOURCE_FOLDER) {
            continue;
        }
        let stripped = rust_source::strip(non_test(text));
        for offset in rust_source::find_word(&stripped, "Msg") {
            let rest = &stripped[offset + "Msg".len()..];
            if let Some(rest) = rest.strip_prefix("::") {
                let name: String = rest
                    .chars()
                    .take_while(|c| rust_source::is_identifier_char(*c))
                    .collect();
                variants.insert(name);
            }
        }
    }
    variants
}

/// Test files are those that `check size` does not measure, by their names or their folder: that
/// check holds each of them to be declared for tests alone.
fn is_test_file(path: &str) -> bool {
    !size::is_measured(path)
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
