//! Record types hold no value type of the JSON library. A type read from untrusted JSON that
//! holds the library's `Value`, `Map`, `Number` or a raw value lets the library parse text
//! again on its own terms: its `Value` deserializer reads its private raw-value marker's string
//! as JSON, with no duplicate-key check, and a lenient reader has no read-back to notice. Such
//! a field holds `geppio_format::Plain` instead (docs/architecture/data.md).
//!
//! What is scanned: every Rust file under `src/` that is not a test (`tests.rs`, a file under
//! a `tests/` folder, and a module declared right after `#[cfg(test)]`: its `mod name;` or its
//! `mod name { ... }`), with comments and literals removed. A record type is a `struct` or
//! `enum` with an attribute that derives `Deserialize` (`derive(...)` listing it under any
//! path, also inside `cfg_attr`). Its generics and body (up to the closing `}` or `)`, or the
//! `;` of a unit type) may not name:
//!
//! - `serde_json` at all;
//! - `Value`, `RawValue` or `Number`, whatever the file imports (a type of the file's own
//!   with one of those names is named otherwise), nor `Map` in a file that names `serde_json`;
//! - a name the file imports from `serde_json` among those four, under an `as` alias, or all
//!   of them through a glob from `serde_json`;
//! - a `type` alias of the file whose definition names any of the above.
//!
//! And nowhere in that code, record or not:
//!
//! - `serde_json` renamed (`use serde_json as j`, `extern crate serde_json as j`, `self as j`
//!   in a group of `serde_json`), which would hide every name above;
//! - the module `serde_json::value` imported, whose items are the value types under other
//!   paths;
//! - a `type` alias whose definition names `serde_json` or a value type imported from it (an
//!   associated type of an `impl` or `trait` is no alias), which another file could use
//!   unseen.
//!
//! Not followed: a generic parameter instantiated elsewhere, a wrapper defined in another file.

use std::collections::BTreeSet;
use std::ops::Range;

use super::sources::tokens;
use crate::report::Violation;
use crate::rust_source::{self, line_of};

/// The JSON library.
const LIBRARY: &str = "serde_json";
/// The library's value types, as a file imports them.
const LIBRARY_TYPES: [&str; 4] = ["Value", "Map", "Number", "RawValue"];
/// The value types refused in a record whatever the file imports.
const ALWAYS: [&str; 3] = ["Value", "RawValue", "Number"];
const RULE: &str = "a record type holds no value type of the JSON library; hold \
                    `geppio_format::Plain` (docs/architecture/data.md)";

type Tokens<'a> = [(usize, &'a str)];

/// Whether `path` is a non-test source file the rule reads.
pub fn is_scanned(path: &str) -> bool {
    path.starts_with("src/")
        && path.ends_with(".rs")
        && !path.ends_with("/tests.rs")
        && !path.split('/').any(|part| part == "tests")
}

/// The tokens outside the modules declared right after `#[cfg(test)]`.
fn non_test<'a>(tokens: &Tokens<'a>) -> Vec<(usize, &'a str)> {
    let mut kept = Vec::with_capacity(tokens.len());
    let mut index = 0;
    while index < tokens.len() {
        if let Some(end) = test_module(tokens, index) {
            index = end;
            continue;
        }
        kept.push(tokens[index]);
        index += 1;
    }
    kept
}

/// At `#[cfg(test)]` followed (after other attributes and a visibility) by `mod`: the index
/// after the module's `;` or closing `}`.
fn test_module(tokens: &Tokens<'_>, start: usize) -> Option<usize> {
    let words: Vec<&str> = tokens.get(start..start + 7)?.iter().map(|t| t.1).collect();
    if words != ["#", "[", "cfg", "(", "test", ")", "]"] {
        return None;
    }
    let mut index = start + 7;
    loop {
        match tokens.get(index)?.1 {
            "#" if tokens.get(index + 1)?.1 == "[" => index = matching(tokens, index + 1)? + 1,
            "pub" if tokens.get(index + 1)?.1 == "(" => index = matching(tokens, index + 1)? + 1,
            "pub" => index += 1,
            "mod" => break,
            _ => return None,
        }
    }
    let mut cursor = index + 1;
    loop {
        match tokens.get(cursor)?.1 {
            ";" => return Some(cursor + 1),
            "{" => return Some(matching(tokens, cursor)? + 1),
            _ => cursor += 1,
        }
    }
}

/// The violations of one source file.
pub fn check_records(path: &str, source: &str) -> Vec<Violation> {
    if !is_scanned(path) {
        return Vec::new();
    }
    let code = rust_source::strip(source);
    let tokens = non_test(&tokens(&code));
    let names_library = tokens.iter().any(|t| t.1 == LIBRARY);
    let forbidden = forbidden_names(&tokens);
    let mut found = file_rules(&tokens, &forbidden);
    let refused = |token: &str| {
        token == LIBRARY
            || ALWAYS.contains(&token)
            || (names_library && token == "Map")
            || forbidden.contains(token)
    };
    let mut index = 0;
    while index < tokens.len() {
        let Some((name, body)) = record_at(&tokens, index) else {
            index += 1;
            continue;
        };
        let held = &tokens[body.clone()];
        let mut position = 0;
        while let Some((offset, token)) = held.get(position) {
            position += 1;
            if refused(token) {
                found.push((
                    *offset,
                    format!("`{name}` derives `Deserialize` and names `{token}`"),
                ));
                // One violation per path: `serde_json::value::Value` is one name.
                while held.get(position).map(|t| t.1) == Some("::") {
                    position += 2;
                }
            }
        }
        index = body.end.max(index + 1);
    }
    found.sort_by_key(|(offset, _)| *offset);
    found
        .into_iter()
        .map(|(offset, what)| {
            Violation::at(path, line_of(&code, offset), format!("{what}; {RULE}"))
        })
        .collect()
}

/// The names of the file that stand for the library's value types: imported from
/// `serde_json` (or aliased on import), and `type` aliases defined with them.
fn forbidden_names(tokens: &Tokens<'_>) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index].1;
        let end = statement_end(tokens, index);
        let statement = &tokens[index..end];
        if token == "use" && statement.iter().any(|t| t.1 == LIBRARY) {
            for (position, (_, item)) in statement.iter().enumerate() {
                let next = statement.get(position + 1).map(|t| t.1);
                let alias = statement.get(position + 2).map(|t| t.1);
                if LIBRARY_TYPES.contains(item) {
                    names.insert((*item).to_owned());
                    if let (Some("as"), Some(alias)) = (next, alias) {
                        names.insert(alias.to_owned());
                    }
                }
                if *item == "*" {
                    names.extend(LIBRARY_TYPES.iter().map(|name| (*name).to_owned()));
                }
            }
            index = end;
            continue;
        }
        if let Some(alias) = alias_at(tokens, index)
            && statement
                .iter()
                .skip(2)
                .any(|t| t.1 == LIBRARY || LIBRARY_TYPES.contains(&t.1) || names.contains(t.1))
        {
            names.insert(alias.to_owned());
        }
        index += 1;
    }
    names
}

/// What the file does with the library anywhere: renames it, imports its `value` module, or
/// defines a `type` alias naming it. Each with its offset.
fn file_rules(tokens: &Tokens<'_>, forbidden: &BTreeSet<String>) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let associated = associated_ranges(tokens);
    for (index, (offset, token)) in tokens.iter().enumerate() {
        let next = tokens.get(index + 1).map(|t| t.1);
        if *token == LIBRARY && next == Some("as") {
            found.push((*offset, format!("`{LIBRARY}` is renamed")));
        }
        if *token == "use" {
            let end = statement_end(tokens, index);
            let statement = &tokens[index..end];
            if statement.iter().any(|t| t.1 == LIBRARY) {
                for (position, (offset, item)) in statement.iter().enumerate() {
                    let before = position.checked_sub(1).and_then(|p| statement.get(p));
                    let after = statement.get(position + 1).map(|t| t.1);
                    let starts_item = matches!(before.map(|t| t.1), Some("::" | "{" | ","));
                    if *item == "value" && starts_item {
                        found.push((*offset, format!("`{LIBRARY}::value` is imported")));
                    }
                    if *item == "self" && after == Some("as") {
                        found.push((*offset, format!("`{LIBRARY}` is renamed")));
                    }
                }
            }
        }
        if let Some(alias) = alias_at(tokens, index)
            && !associated.iter().any(|range| range.contains(&index))
        {
            let end = statement_end(tokens, index);
            let names_library = tokens[index + 2..end]
                .iter()
                .any(|t| t.1 == LIBRARY || (forbidden.contains(t.1) && t.1 != alias));
            if names_library {
                found.push((
                    *offset,
                    format!("the alias `{alias}` names the JSON library"),
                ));
            }
        }
    }
    found
}

/// At a `type` keyword that starts an alias (`type Name ... =`): its name.
fn alias_at<'a>(tokens: &Tokens<'a>, index: usize) -> Option<&'a str> {
    if tokens.get(index)?.1 != "type" {
        return None;
    }
    let name = tokens.get(index + 1)?.1;
    let end = statement_end(tokens, index);
    tokens[index..end]
        .iter()
        .any(|t| t.1 == "=")
        .then_some(name)
}

/// The token ranges of the bodies of `impl` and `trait` items, where a `type` is an
/// associated type. An `impl` in a type position (`x: impl Fn()`, `-> impl Trait`) starts no
/// item: an item's keyword follows the end of an item or attribute, a visibility or `unsafe`.
fn associated_ranges(tokens: &Tokens<'_>) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for (index, (_, token)) in tokens.iter().enumerate() {
        if *token != "impl" && *token != "trait" {
            continue;
        }
        let before = index
            .checked_sub(1)
            .and_then(|i| tokens.get(i))
            .map(|t| t.1);
        if !matches!(
            before,
            None | Some("{" | "}" | ";" | "]" | ")" | "pub" | "unsafe")
        ) {
            continue;
        }
        let Some(open) = tokens[index..]
            .iter()
            .position(|t| t.1 == "{" || t.1 == ";")
        else {
            continue;
        };
        let open = index + open;
        if tokens[open].1 == "{"
            && let Some(close) = matching(tokens, open)
        {
            ranges.push(open..close + 1);
        }
    }
    ranges
}

/// The index after the `;` that ends the statement starting at `start`.
fn statement_end(tokens: &Tokens<'_>, start: usize) -> usize {
    tokens[start..]
        .iter()
        .position(|t| t.1 == ";")
        .map_or(tokens.len(), |position| start + position + 1)
}

/// At a `#` that starts a `derive` attribute listing `Deserialize`, followed by a `struct` or
/// `enum`: its name and the range of tokens of its generics and body.
fn record_at(tokens: &Tokens<'_>, start: usize) -> Option<(String, Range<usize>)> {
    if tokens.get(start)?.1 != "#" || tokens.get(start + 1)?.1 != "[" {
        return None;
    }
    let close = matching(tokens, start + 1)?;
    let attribute = &tokens[start + 2..close];
    let derives = attribute.iter().any(|t| t.1 == "derive");
    if !derives || !attribute.iter().any(|t| t.1 == "Deserialize") {
        return None;
    }
    // Skip further attributes and the visibility, up to `struct` or `enum`.
    let mut index = close + 1;
    loop {
        match tokens.get(index)?.1 {
            "#" if tokens.get(index + 1)?.1 == "[" => index = matching(tokens, index + 1)? + 1,
            "pub" if tokens.get(index + 1)?.1 == "(" => index = matching(tokens, index + 1)? + 1,
            "pub" => index += 1,
            "struct" | "enum" => break,
            _ => return None,
        }
    }
    let name = tokens.get(index + 1)?.1.to_owned();
    let from = index + 2;
    let mut cursor = from;
    let mut angle = 0usize;
    while let Some((_, token)) = tokens.get(cursor) {
        match *token {
            "<" => angle += 1,
            ">" => angle = angle.saturating_sub(1),
            "{" | "(" if angle == 0 => {
                let end = matching(tokens, cursor)?;
                return Some((name, from..end + 1));
            }
            ";" if angle == 0 => return Some((name, from..cursor + 1)),
            _ => {}
        }
        cursor += 1;
    }
    None
}

/// The index of the bracket that closes the one at `open`.
fn matching(tokens: &Tokens<'_>, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, (_, token)) in tokens.iter().enumerate().skip(open) {
        match *token {
            "[" | "(" | "{" => depth += 1,
            "]" | ")" | "}" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}
