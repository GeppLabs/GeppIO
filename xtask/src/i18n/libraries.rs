//! The reusable libraries (`src/geppui*/`) hold no text of the product's interface in a
//! language: none of their Rust files (code, comments and tests) holds, as a whole word, a
//! pt-BR catalog text that differs from its English text, and the allowlist of non-ASCII
//! literals names no library file. Their texts come from the caller.

use std::collections::{BTreeMap, BTreeSet};

use super::{ALLOWLIST, PT_BR};
use crate::policy::LIBRARY_FOLDERS;
use crate::report::Violation;

/// Catalog texts shorter than this many letters are not looked for (too many ordinary
/// words of other languages share them).
const MIN_LETTERS: usize = 3;

/// A violation for each line of a library file that holds a pt-BR text of the catalogs.
pub fn check(
    en: &BTreeMap<String, String>,
    pt_br: &BTreeMap<String, String>,
    sources: &[(String, String)],
) -> Vec<Violation> {
    let texts: BTreeSet<&str> = pt_br
        .iter()
        .filter(|(id, text)| en.get(*id) != Some(*text))
        .map(|(_, text)| text.trim())
        .filter(|text| text.chars().filter(|c| c.is_alphabetic()).count() >= MIN_LETTERS)
        .collect();
    let mut violations = Vec::new();
    for (path, source) in sources {
        if !path.starts_with(LIBRARY_FOLDERS) {
            continue;
        }
        for (index, line) in source.lines().enumerate() {
            if let Some(text) = texts.iter().find(|text| holds_word(line, text)) {
                violations.push(Violation::at(
                    path,
                    index + 1,
                    format!(
                        "holds the {PT_BR} text {text:?}: libraries take their texts from the \
                         caller, with English defaults (docs/development/text.md)"
                    ),
                ));
            }
        }
    }
    violations
}

/// An allowlist entry for a library file: libraries take no exception.
pub fn allowlisted(entries: &[(usize, (String, String))]) -> Vec<Violation> {
    entries
        .iter()
        .filter(|(_, (path, _))| path.starts_with(LIBRARY_FOLDERS))
        .map(|(line, (path, _))| {
            Violation::at(
                ALLOWLIST,
                *line,
                format!("{path} is a library: its literals take no exception"),
            )
        })
        .collect()
}

/// Whether `line` holds `text` with no letter or digit right before or after it.
fn holds_word(line: &str, text: &str) -> bool {
    line.match_indices(text).any(|(start, _)| {
        let before = line[..start].chars().next_back();
        let after = line[start + text.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}
