//! `check golden` and `bless`: the recorded results of the model and of the plugin contract.
//!
//! In each crate of [`RECORDED`], every `tests/cases/<file>.json` has a `golden/<file>.json`
//! beside it and the reverse. Both are in the stable layout ([`layout`]). In a case file every
//! key except `shared` is a section, a list of cases; the golden file has exactly those
//! sections, each a list of `{"case": <id>, "result": <value>}` with the ids of the section's
//! cases in order (a case's `name`, or else its index). `bless` reruns the recorded-result
//! tests with [`BLESS_VARIABLE`] set, which rewrites the golden files from the crates (and
//! the plugin contract's declaration file, `sdk/geppio-plugin.d.ts`).

mod layout;
mod value;

use std::collections::BTreeMap;

use value::Json;

use crate::report::Violation;

/// The folders of cases and of their recorded results, crate by crate.
pub const RECORDED: [(&str, &str); 2] = [
    (
        "src/geppio-core/tests/cases",
        "src/geppio-core/tests/golden",
    ),
    (
        "src/geppio-plugin-api/tests/cases",
        "src/geppio-plugin-api/tests/golden",
    ),
];
/// What `bless` may rewrite, for the list of changed files it prints.
pub const BLESSED: [&str; 3] = [
    "src/geppio-core/tests/golden",
    "src/geppio-plugin-api/tests/golden",
    "sdk/geppio-plugin.d.ts",
];
/// The environment variable that turns the recorded-result tests into rewriting.
pub const BLESS_VARIABLE: &str = "GEPPIO_BLESS";
/// The arguments of the cargo command `bless` runs.
pub const BLESS_ARGS: [&str; 8] = [
    "test",
    "--locked",
    "-p",
    "geppio-core",
    "-p",
    "geppio-plugin-api",
    "--test",
    "recorded",
];
/// Sections of a case file that are not cases.
const SHARED: &str = "shared";
const TESTING_DOC: &str = "docs/development/testing.md";

/// The file name of `path` when it is a JSON file directly inside `folder`.
fn inside<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    path.strip_prefix(folder)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|name| !name.contains('/') && name.ends_with(".json"))
}

/// Whether `path` is a case or golden file.
pub fn is_recorded(path: &str) -> bool {
    RECORDED
        .iter()
        .any(|(cases, golden)| inside(path, cases).or(inside(path, golden)).is_some())
}

/// The violations of `files`: `(path, text)` of every [`is_recorded`] file.
pub fn check(files: &[(String, String)]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (cases_folder, golden_folder) in RECORDED {
        let mut cases = BTreeMap::new();
        let mut golden = BTreeMap::new();
        for (path, text) in files {
            let (folder, sort, name) =
                match (inside(path, cases_folder), inside(path, golden_folder)) {
                    (Some(name), _) => (&mut cases, false, name),
                    (_, Some(name)) => (&mut golden, true, name),
                    _ => continue,
                };
            if let Some(value) = parsed(path, text, sort, &mut violations) {
                folder.insert(name.to_owned(), value);
            }
        }
        let names: Vec<&String> = cases.keys().chain(golden.keys()).collect();
        for name in names.into_iter().collect::<std::collections::BTreeSet<_>>() {
            let (case_path, golden_path) = (
                format!("{cases_folder}/{name}"),
                format!("{golden_folder}/{name}"),
            );
            match (cases.get(name), golden.get(name)) {
                (Some(c), Some(g)) => violations.extend(paired(&case_path, &golden_path, c, g)),
                (Some(_), None) => violations.push(Violation::new(
                    case_path,
                    format!("no {golden_path}: run `cargo run --locked -p xtask -- bless`"),
                )),
                (None, _) => violations.push(Violation::new(
                    golden_path,
                    format!("no {case_path}: a golden file belongs to a case file"),
                )),
            }
        }
    }
    violations
}

/// The value of a file in the stable layout; a file that is not JSON or not in the layout is
/// a violation.
fn parsed(path: &str, text: &str, sort: bool, violations: &mut Vec<Violation>) -> Option<Json> {
    let Ok(value) = value::parse(text) else {
        violations.push(Violation::new(path, "not JSON"));
        return None;
    };
    if layout::document(&value, sort) != text {
        let keys = if sort {
            "keys sorted"
        } else {
            "keys in their order"
        };
        violations.push(Violation::new(
            path,
            format!(
                "not in the stable layout: UTF-8, LF, two-space indent, a container on one line \
                 when it fits in {} characters, {keys}, a final newline ({TESTING_DOC})",
                layout::WIDTH
            ),
        ));
    }
    match value {
        Json::Object(_) => Some(value),
        _ => {
            violations.push(Violation::new(path, "not a JSON object of sections"));
            None
        }
    }
}

/// The id of a case: its `name`, or else its index.
fn case_id(case: &Json, index: usize) -> Json {
    match case.get("name") {
        Some(Json::String(name)) => Json::String(name.clone()),
        _ => Json::Number((index as u64).into()),
    }
}

fn label(id: &Json) -> String {
    match id {
        Json::String(name) => format!("{name:?}"),
        other => value::scalar(other),
    }
}

/// The section pairing of one case file and its golden file.
fn paired(case_path: &str, golden_path: &str, cases: &Json, golden: &Json) -> Vec<Violation> {
    let mut violations = Vec::new();
    let sections = |value: &Json| -> Vec<String> {
        value
            .as_object()
            .map(|o| {
                o.iter()
                    .map(|(k, _)| k)
                    .filter(|k| *k != SHARED)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    };
    let in_cases = sections(cases);
    for section in sections(golden).iter().filter(|s| !in_cases.contains(s)) {
        violations.push(Violation::new(
            golden_path,
            format!("section `{section}` has no cases"),
        ));
    }
    for section in &in_cases {
        let Some(list) = cases.get(section).and_then(Json::as_array) else {
            violations.push(Violation::new(
                case_path,
                format!("section `{section}` is not a list of cases"),
            ));
            continue;
        };
        let ids: Vec<Json> = list
            .iter()
            .enumerate()
            .map(|(i, c)| case_id(c, i))
            .collect();
        let Some(entries) = golden.get(section).and_then(Json::as_array) else {
            violations.push(Violation::new(
                golden_path,
                format!("no section `{section}`: run `cargo run --locked -p xtask -- bless`"),
            ));
            continue;
        };
        violations.extend(entries_against(golden_path, section, &ids, entries));
    }
    violations
}

/// Each golden entry is `{"case", "result"}` with the id of the case at its position.
fn entries_against(path: &str, section: &str, ids: &[Json], entries: &[Json]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let shape = entry.as_object().is_some_and(|o| {
            o.len() == 2
                && o.iter().any(|(k, _)| k == "case")
                && o.iter().any(|(k, _)| k == "result")
        });
        if !shape {
            violations.push(Violation::new(
                path,
                format!("`{section}` entry {index} is not {{\"case\", \"result\"}}"),
            ));
            continue;
        }
        let id = entry.get("case").unwrap_or(&Json::Null);
        match ids.get(index) {
            Some(expected) if expected == id => {}
            Some(expected) => violations.push(Violation::new(
                path,
                format!(
                    "`{section}` entry {index} is case {}, the case there is {}",
                    label(id),
                    label(expected)
                ),
            )),
            None => violations.push(Violation::new(
                path,
                format!("`{section}` entry {index} (case {}) has no case", label(id)),
            )),
        }
    }
    for (index, id) in ids.iter().enumerate().skip(entries.len()) {
        violations.push(Violation::new(
            path,
            format!(
                "`{section}` has no entry for case {} (position {index})",
                label(id)
            ),
        ));
    }
    violations
}

#[cfg(test)]
mod tests;
