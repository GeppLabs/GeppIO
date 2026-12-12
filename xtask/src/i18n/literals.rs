//! The text that stays out of the Rust source: no lookup of a message by its pt-BR sentence
//! (the transitional `legacy` path is gone), and no string literal holding a non-ASCII
//! letter in non-test code, except the entries of [`ALLOWLIST`], each with its reason (a
//! literal that is not interface text). A sentence the user reads is a catalog message. The
//! libraries' code (GeppUI's, beside the repository) follows the same rule, without exceptions.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{SOURCE_FOLDER, TEXT_DOC, is_test_file, non_test};
use crate::report::Violation;
use crate::rust_source;
use crate::sibling::is_library;

/// Literals with a non-ASCII letter that non-test source may hold: one per line, the path,
/// the literal as a JSON string and the reason, separated by tabs; `#` starts a comment.
pub const ALLOWLIST: &str = "xtask/i18n-allowlist.txt";

/// The names of the transitional lookup; none may appear in non-test source.
const TRANSITIONAL: [&str; 3] = ["legacy", "legacy_f", "from_pt_br"];

pub fn check(sources: &[(String, String)], allowlist: Option<&str>) -> Vec<Violation> {
    let mut violations = Vec::new();
    let allowed = entries(allowlist.unwrap_or(""), &mut violations);
    violations.extend(super::libraries::allowlisted(&allowed));
    let mut seen = BTreeSet::new();
    for (path, text) in sources {
        if is_test_file(path) || !(path.starts_with(SOURCE_FOLDER) || is_library(path)) {
            continue;
        }
        let code = non_test(text);
        transitional(path, code, &mut violations);
        for (line, value) in rust_source::literals_at(code) {
            if !value.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) {
                continue;
            }
            let key = (path.clone(), value);
            if allowed.iter().any(|(_, entry)| *entry == key) {
                seen.insert(key);
                continue;
            }
            violations.push(Violation::at(
                path,
                line,
                format!(
                    "string literal {} holds a non-ASCII letter: text the user reads is a \
                     catalog message ({TEXT_DOC}); a literal that is not interface text needs \
                     an entry with its reason in {ALLOWLIST}",
                    Value::String(key.1)
                ),
            ));
        }
    }
    for (line, entry) in &allowed {
        if !seen.contains(entry) {
            violations.push(Violation::at(
                ALLOWLIST,
                *line,
                format!("no such literal in non-test source of {}", entry.0),
            ));
        }
    }
    violations
}

/// The allowlist's entries with their lines; a malformed line is a violation.
fn entries(text: &str, violations: &mut Vec<Violation>) -> Vec<(usize, (String, String))> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        let literal = parts
            .get(1)
            .and_then(|part| serde_json::from_str::<Value>(part).ok());
        match (parts.as_slice(), literal) {
            ([path, _, reason], Some(Value::String(literal))) if !reason.trim().is_empty() => {
                found.push((index + 1, ((*path).to_owned(), literal)));
            }
            _ => violations.push(Violation::at(
                ALLOWLIST,
                index + 1,
                "expected a path, the literal as a JSON string and the reason, separated by tabs",
            )),
        }
    }
    found
}

/// A call or definition of the transitional lookup (`tr.legacy(…)`, `fn from_pt_br`).
fn transitional(path: &str, code: &str, violations: &mut Vec<Violation>) {
    let stripped = rust_source::strip(code);
    for name in TRANSITIONAL {
        for offset in rust_source::find_word(&stripped, name) {
            let before = stripped[..offset].trim_end();
            let after = stripped[offset + name.len()..].trim_start();
            let named = before.ends_with('.') || before.ends_with("::") || before.ends_with("fn");
            if named && after.starts_with(['(', '<']) || name == "from_pt_br" {
                violations.push(Violation::at(
                    path,
                    rust_source::line_of(&stripped, offset),
                    format!(
                        "`{name}` is the transitional lookup of a text by its pt-BR sentence; \
                         name the message with `Msg` ({TEXT_DOC})"
                    ),
                ));
            }
        }
    }
}
