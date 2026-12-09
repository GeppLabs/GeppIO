//! A test name alone does not leave code out of the count. A file exempt by its name, outside
//! a `tests/` folder, and a `tests/` folder that is a module (one not directly beside a
//! `Cargo.toml`, where it would hold a crate's integration tests) are declared only for tests
//! by their parent: the module file of the same folder (`mod.rs`, `lib.rs`, `main.rs`) or the
//! file named after the folder one level up. There, at column 0, `mod <name>;` (with or
//! without a visibility) comes right after a `#[cfg(...)]` that holds only in test builds
//! (`test`, or `all(...)` with `test` among its arguments), with only attribute and comment
//! lines between. There is such a declaration, and no other declaration of the module.
//!
//! The check reads declarations by the module's name: a `#[path]` attribute or an `include!`
//! that reaches a test file under another name is not followed, and stays for review.

use std::collections::{BTreeMap, BTreeSet};

use super::{MODULE_RULES, TESTS, declared_module, is_attribute_or_comment, is_test_name};
use crate::report::Violation;

/// The configuration predicate of test builds.
const TEST: &str = "test";
/// The files that may declare the modules of their folder.
const PARENTS: [&str; 3] = ["mod.rs", "lib.rs", "main.rs"];

/// What must be declared only for tests: the file or folder reported, the folder of its
/// parent module and the module's name.
struct Subject<'a> {
    path: &'a str,
    folder: &'a str,
    module: &'a str,
}

/// The test files and module `tests/` folders among `sources` (every Rust file of the tree,
/// `(path, text)`) that their parent does not declare only for tests. `manifests` are the
/// paths of every `Cargo.toml` of the tree.
pub fn undeclared(sources: &[(String, String)], manifests: &[&str]) -> Vec<Violation> {
    let texts: BTreeMap<&str, &str> = sources
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let crates: BTreeSet<&str> = manifests.iter().map(|path| split_name(path).0).collect();
    let subjects: BTreeMap<&str, Subject<'_>> = texts
        .keys()
        .filter_map(|path| subject(path, &crates))
        .map(|subject| (subject.path, subject))
        .collect();
    subjects
        .values()
        .filter_map(|subject| violation(subject, &texts))
        .collect()
}

/// The test file or module `tests/` folder that the Rust file at `path` makes a subject of
/// the rule, if any.
fn subject<'a>(path: &'a str, crates: &BTreeSet<&str>) -> Option<Subject<'a>> {
    let (folder, name) = split_name(path);
    match tests_folder(folder) {
        Some((tests, parent)) => (!crates.contains(parent)).then_some(Subject {
            path: tests,
            folder: parent,
            module: TESTS,
        }),
        None => is_test_name(name).then(|| Subject {
            path,
            folder,
            module: name.strip_suffix(".rs").unwrap_or(name),
        }),
    }
}

/// The folder of `path` (empty at the root) and its last name.
fn split_name(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// The outermost `tests` folder on `folder`'s path and the folder that holds it.
fn tests_folder(folder: &str) -> Option<(&str, &str)> {
    let mut start = 0;
    for part in folder.split('/') {
        let end = start + part.len();
        if part == TESTS {
            let parent = folder.get(..start)?.trim_end_matches('/');
            return Some((folder.get(..end)?, parent));
        }
        start = end + 1;
    }
    None
}

/// The finding for `subject`, unless its parent declares it only for tests.
fn violation(subject: &Subject<'_>, texts: &BTreeMap<&str, &str>) -> Option<Violation> {
    let module = subject.module;
    let mut declared = false;
    for parent in parents(subject.folder) {
        let Some(text) = texts.get(parent.as_str()) else {
            continue;
        };
        for (line, gated) in declarations(text, module) {
            if !gated {
                return Some(Violation::new(
                    subject.path,
                    format!(
                        "a test by its name, but `{parent}` line {line} declares `mod {module};` \
                         without a test-only `#[cfg(...)]` right before it; put `#[cfg(test)]` \
                         there, since tests are not counted ({MODULE_RULES})"
                    ),
                ));
            }
            declared = true;
        }
    }
    (!declared).then(|| {
        Violation::new(
            subject.path,
            format!(
                "a test by its name, but no parent module declares it; declare `mod {module};` \
                 right after `#[cfg(test)]` in the `mod.rs`, `lib.rs` or `main.rs` beside it, \
                 or in the file named after its folder ({MODULE_RULES})"
            ),
        )
    })
}

/// The files that may declare a module of `folder`.
fn parents(folder: &str) -> Vec<String> {
    if folder.is_empty() {
        return PARENTS.iter().map(|name| (*name).to_owned()).collect();
    }
    PARENTS
        .iter()
        .map(|name| format!("{folder}/{name}"))
        .chain(std::iter::once(format!("{folder}.rs")))
        .collect()
}

/// Every column-0 declaration of `module` in `source`: its line (1-based) and whether a
/// test-only `#[cfg(...)]` is among the attribute and comment lines right above it.
fn declarations(source: &str, module: &str) -> Vec<(usize, bool)> {
    let mut found = Vec::new();
    let mut gated = false;
    for (index, line) in source.lines().enumerate() {
        if is_attribute_or_comment(line) {
            gated |= is_test_gate(line);
            continue;
        }
        if !line.starts_with(char::is_whitespace) && declared_module(line) == Some(module) {
            found.push((index + 1, gated));
        }
        gated = false;
    }
    found
}

/// Whether `line` is a column-0 `#[cfg(...)]` that holds only in test builds: `test`, or
/// `all(...)` with `test` among its arguments.
fn is_test_gate(line: &str) -> bool {
    let Some(predicate) = line
        .trim_end()
        .strip_prefix("#[cfg(")
        .and_then(|rest| rest.strip_suffix(")]"))
    else {
        return false;
    };
    let predicate = predicate.trim();
    predicate == TEST
        || predicate
            .strip_prefix("all(")
            .and_then(|rest| rest.strip_suffix(')'))
            .is_some_and(names_test)
}

/// Whether `test` is one of the comma-separated `arguments` outside parentheses.
fn names_test(arguments: &str) -> bool {
    let mut depth = 0usize;
    arguments.split(',').any(|argument| {
        let outside = depth == 0;
        depth += argument.matches('(').count();
        depth = depth.saturating_sub(argument.matches(')').count());
        outside && argument.trim() == TEST
    })
}
