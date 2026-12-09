//! `check size` and `size --update`: lines of code per Rust file against the hard limit,
//! with a list of existing larger files that may only shrink.
//!
//! A file's size is its number of lines that are not blank and do not start (after
//! whitespace) with `//`. The count ends at the first line that is exactly `#[cfg(test)]` at
//! column 0, unless the next line that is not an attribute or a comment declares a module
//! without a body (`mod name;`, with or without a visibility): those lines are not counted
//! and the count goes on after them. Test files are not measured: files named `tests.rs`,
//! `tests_<name>.rs` or `<name>_tests.rs`, and every file under a `tests/` folder. Such a
//! file outside a `tests/` folder, and a `tests/` folder that is a module, are declared only
//! for tests by their parent (`declaration`).

mod declaration;

use std::collections::BTreeMap;

pub use declaration::undeclared;

use crate::report::Violation;
use crate::rust_source::is_identifier_char;

pub const LIMIT: usize = 800;
pub const ALLOWANCES: &str = "xtask/size-allowances.txt";
const MODULE_RULES: &str = "docs/development/modules.md";
const UPDATE: &str = "cargo run --locked -p xtask -- size --update";
/// The line that ends the count, unless it gates a module declaration.
const TEST_GATE: &str = "#[cfg(test)]";
/// The folder whose files are never measured, and the stem of a test file's name.
const TESTS: &str = "tests";

pub fn code_lines(source: &str) -> usize {
    let mut lines = source.lines();
    let mut count = 0;
    while let Some(line) = lines.next() {
        if line == TEST_GATE {
            match lines.find(|line| !is_attribute_or_comment(line)) {
                Some(next) if declared_module(next).is_some() => continue,
                _ => break,
            }
        }
        let trimmed = line.trim_start();
        if !trimmed.is_empty() && !trimmed.starts_with("//") {
            count += 1;
        }
    }
    count
}

/// Whether `line`, after whitespace, starts an outer attribute or a `//` comment.
fn is_attribute_or_comment(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("#[") || trimmed.starts_with("//")
}

/// The name of the module `line` declares without a body: `mod name;`, after an optional
/// visibility (`pub`, `pub(crate)`, `pub(in path)`, ...).
fn declared_module(line: &str) -> Option<&str> {
    let mut rest = line.trim();
    if let Some(after) = rest.strip_prefix("pub") {
        rest = match after.strip_prefix('(') {
            Some(scope) => scope.split_once(')')?.1.trim_start(),
            None if after.starts_with(char::is_whitespace) => after.trim_start(),
            None => return None,
        };
    }
    let rest = rest.strip_prefix("mod")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let name = rest.trim_start().strip_suffix(';')?.trim_end();
    let identifier = name
        .chars()
        .next()
        .is_some_and(|first| !first.is_ascii_digit())
        && name.chars().all(is_identifier_char);
    identifier.then_some(name)
}

/// Whether a file name is a test file's: `tests.rs`, `tests_<name>.rs` or `<name>_tests.rs`.
fn is_test_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".rs") else {
        return false;
    };
    let named = |rest: Option<&str>| rest.is_some_and(|rest| !rest.is_empty());
    stem == TESTS || named(stem.strip_prefix("tests_")) || named(stem.strip_suffix("_tests"))
}

/// Whether the Rust file at `path` is counted at all.
pub fn is_measured(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let Some(name) = parts.pop() else {
        return false;
    };
    name.ends_with(".rs") && !is_test_name(name) && !parts.contains(&TESTS)
}

/// Code lines of every measured file among `sources` (`(path, text)`).
pub fn measure(sources: &[(String, String)]) -> BTreeMap<String, usize> {
    sources
        .iter()
        .filter(|(path, _)| is_measured(path))
        .map(|(path, text)| (path.clone(), code_lines(text)))
        .collect()
}

/// The allowances file: `path lines` per line, sorted by path, each path once. Lines that
/// break this are violations and are left out.
pub fn parse_allowances(text: &str) -> (BTreeMap<String, usize>, Vec<Violation>) {
    let mut allowances = BTreeMap::new();
    let mut violations = Vec::new();
    let mut previous: Option<&str> = None;
    for (index, line) in text.lines().enumerate() {
        let mut fields = line.split(' ');
        let parsed = match (fields.next(), fields.next(), fields.next()) {
            (Some(path), Some(lines), None) if !path.is_empty() => {
                lines.parse::<usize>().ok().map(|lines| (path, lines))
            }
            _ => None,
        };
        let Some((path, lines)) = parsed else {
            violations.push(Violation::at(
                ALLOWANCES,
                index + 1,
                "expected `path lines`",
            ));
            continue;
        };
        if previous.is_some_and(|previous| previous >= path) {
            violations.push(Violation::at(
                ALLOWANCES,
                index + 1,
                format!("`{path}` is out of order or repeated; paths are sorted and unique"),
            ));
            continue;
        }
        previous = Some(path);
        allowances.insert(path.to_owned(), lines);
    }
    (allowances, violations)
}

pub fn format_allowances(allowances: &BTreeMap<String, usize>) -> String {
    allowances
        .iter()
        .map(|(path, lines)| format!("{path} {lines}\n"))
        .collect()
}

/// Every measured file within its allowance or the limit; allowances no larger than needed.
pub fn check(
    counts: &BTreeMap<String, usize>,
    allowances: &BTreeMap<String, usize>,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (path, allowance) in allowances {
        let message = match counts.get(path) {
            None => format!("listed in {ALLOWANCES} but not a measured file; run `{UPDATE}`"),
            Some(count) if count > allowance => {
                format!(
                    "{count} lines of code, above its allowance of {allowance}; it may only shrink ({MODULE_RULES})"
                )
            }
            Some(count) if *count <= LIMIT => {
                format!(
                    "{count} lines of code, within the limit of {LIMIT}; run `{UPDATE}` to remove it from {ALLOWANCES}"
                )
            }
            Some(count) if count < allowance => {
                format!(
                    "{count} lines of code, below its allowance of {allowance}; run `{UPDATE}` to lower it"
                )
            }
            Some(_) => continue,
        };
        violations.push(Violation::new(path, message));
    }
    for (path, count) in counts {
        if *count > LIMIT && !allowances.contains_key(path) {
            violations.push(Violation::new(
                path,
                format!("{count} lines of code, above the limit of {LIMIT} ({MODULE_RULES})"),
            ));
        }
    }
    violations
}

/// The allowances lowered to the current counts. A file that grew keeps its allowance and a
/// new file over the limit is not added: both are returned as violations.
pub fn update(
    counts: &BTreeMap<String, usize>,
    allowances: &BTreeMap<String, usize>,
) -> (BTreeMap<String, usize>, Vec<Violation>) {
    let mut lowered = BTreeMap::new();
    let mut violations = Vec::new();
    for (path, allowance) in allowances {
        match counts.get(path) {
            Some(count) if count > allowance => {
                lowered.insert(path.clone(), *allowance);
                violations.push(Violation::new(
                    path,
                    format!("{count} lines of code, above its allowance of {allowance}; an allowance is never raised"),
                ));
            }
            Some(count) if *count > LIMIT => {
                lowered.insert(path.clone(), *count);
            }
            _ => {}
        }
    }
    for (path, count) in counts {
        if *count > LIMIT && !allowances.contains_key(path) {
            violations.push(Violation::new(
                path,
                format!("{count} lines of code, above the limit of {LIMIT}; a file is never added to {ALLOWANCES}"),
            ));
        }
    }
    (lowered, violations)
}

/// The first allowances: every measured file above the limit at its current count.
pub fn initial(counts: &BTreeMap<String, usize>) -> BTreeMap<String, usize> {
    counts
        .iter()
        .filter(|(_, count)| **count > LIMIT)
        .map(|(path, count)| (path.clone(), *count))
        .collect()
}

#[cfg(test)]
mod tests;
