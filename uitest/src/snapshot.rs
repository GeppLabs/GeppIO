//! Semantic snapshots: the elements on screen (automation id, bounds, role, name, states and,
//! for a message, when a screen reader says it by itself) and selected fields of the
//! application state, as stable JSON, and their comparison with a baseline.
//!
//! The text is pretty-printed JSON with sorted keys and elements sorted by id, ending with a
//! line feed, so a baseline diff reads line by line. Two snapshots match when they list the
//! same ids with the same role, name, states and `live`, their bounds differ by at most
//! [`TOLERANCE`] logical pixels in each value, and the selected state fields are equal.
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

/// The largest difference, in logical pixels, between matching bounds values.
pub const TOLERANCE: f64 = 1.0;

/// The snapshot of a `tree` reply and the `fields` of a `state` reply. A field is a
/// top-level key (`documents`) or a `/`-separated path into one (`tools/reports`).
pub fn build(tree: &Value, state: &Value, fields: &[&str]) -> Value {
    let mut elements: Vec<Value> = tree["elements"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|e| {
            let mut kept = json!({
                "id": e["id"],
                "bounds": e["bounds"],
                "role": e["role"],
                "name": e["name"],
                "states": e["states"],
            });
            if !e["live"].is_null() {
                kept["live"] = e["live"].clone();
            }
            kept
        })
        .collect();
    let mut selected = Map::new();
    for path in fields {
        selected.insert((*path).to_owned(), field(state, path).clone());
    }
    let mut state = Value::Object(selected);
    // Random record ids (new bars, saved compositions) are `<uuid-n>` in the tree's order, before
    // the elements are sorted by id.
    let mut seen = Vec::new();
    elements
        .iter_mut()
        .chain(std::iter::once(&mut state))
        .for_each(|v| number_uuids(v, &mut seen));
    number_git(&mut elements);
    elements.iter_mut().for_each(hide_times);
    elements.sort_by(|a, b| {
        let key = |v: &Value| v["id"].as_str().unwrap_or_default().to_owned();
        key(a)
            .cmp(&key(b))
            .then_with(|| a.to_string().cmp(&b.to_string()))
    });
    json!({ "elements": elements, "state": state })
}

/// The value at `path` in `state`: a top-level key (`documents`) or a `/`-separated path
/// into one (`tools/reports`, `documents/tabs/0`); null when missing.
pub fn field<'a>(state: &'a Value, path: &str) -> &'a Value {
    path.split('/')
        .fold(state, |v, key| match key.parse::<usize>() {
            Ok(index) if v.is_array() => &v[index],
            _ => &v[key],
        })
}

/// The length of a UUID's text form: `8-4-4-4-12` lowercase hexadecimal digits.
const UUID_LEN: usize = 36;

/// Whether `text` at `at` holds a UUID's text form not inside a longer run of hexadecimal
/// digits.
fn uuid_at(text: &[u8], at: usize) -> bool {
    let Some(candidate) = text.get(at..at + UUID_LEN) else {
        return false;
    };
    let shaped = candidate.iter().enumerate().all(|(i, b)| match i {
        8 | 13 | 18 | 23 => *b == b'-',
        _ => b.is_ascii_digit() || (b'a'..=b'f').contains(b),
    });
    let hex = |b: Option<&u8>| b.is_some_and(u8::is_ascii_hexdigit);
    shaped && !hex(at.checked_sub(1).and_then(|i| text.get(i))) && !hex(text.get(at + UUID_LEN))
}

/// Replaces every UUID in the strings of `value` with `<uuid-n>`, numbered by first
/// appearance across calls sharing `seen`.
fn number_uuids(value: &mut Value, seen: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            let bytes = text.as_bytes();
            let mut out = String::with_capacity(text.len());
            let mut at = 0;
            let mut copied = 0;
            while at < bytes.len() {
                if uuid_at(bytes, at) {
                    let uuid = &text[at..at + UUID_LEN];
                    let n = match seen.iter().position(|s| s == uuid) {
                        Some(i) => i + 1,
                        None => {
                            seen.push(uuid.to_owned());
                            seen.len()
                        }
                    };
                    out.push_str(&text[copied..at]);
                    out.push_str(&format!("<uuid-{n}>"));
                    at += UUID_LEN;
                    copied = at;
                } else {
                    at += 1;
                }
            }
            if copied > 0 {
                out.push_str(&text[copied..]);
                *text = out;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| number_uuids(v, seen)),
        Value::Object(map) => map.values_mut().for_each(|v| number_uuids(v, seen)),
        _ => {}
    }
}

/// The Git panel's ids end with the number of a change, of a commit or of a commit's file, which
/// grows with each answer of Git. Such an id's `<change-n>`, `<commit-n>` or `<file-n>` counts
/// them in the tree's order instead, so a recorded result does not depend on how many times Git was
/// asked before; the rows of one change, and its actions, have the same.
fn number_git(elements: &mut [Value]) {
    let mut seen: Vec<(&str, String)> = Vec::new();
    for element in elements {
        let Some((start, number)) = element["id"].as_str().and_then(|id| id.rsplit_once('-'))
        else {
            continue;
        };
        let what = if !start.starts_with("git-") || !number.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        } else if start.ends_with("-commit") {
            "commit"
        } else if start.ends_with("-history-file") {
            "file"
        } else if start.ends_with("-index") || start.ends_with("-working") {
            "change"
        } else {
            continue;
        };
        let one = (what, number.to_owned());
        if !seen.contains(&one) {
            seen.push(one.clone());
        }
        let same = seen.iter().filter(|(kind, _)| *kind == what);
        let before = same.take_while(|held| **held != one).count();
        element["id"] = json!(format!("{start}-<{what}-{}>", before + 1));
    }
}

/// The forms in which the interface writes a date with its time, each `0` a digit, and what a
/// snapshot holds in place of each: the form stays, so that a language that changes it shows.
const TIMES: [(&str, &str); 2] = [
    ("00/00/0000, 00:00:00", "<d/m/y, time>"),
    ("0000-00-00 00:00:00", "<y-m-d time>"),
];

/// Hides each date with its time in the name of `element`: what the application did just now has
/// another one in every run.
fn hide_times(element: &mut Value) {
    let Value::String(name) = &mut element["name"] else {
        return;
    };
    for (form, word) in TIMES {
        let is_there = |bytes: &[u8]| {
            let mut pairs = bytes.iter().zip(form.bytes());
            pairs.all(|(b, own)| *b == own || own == b'0' && b.is_ascii_digit())
        };
        while let Some(at) = name.as_bytes().windows(form.len()).position(is_there) {
            name.replace_range(at..at + form.len(), word);
        }
    }
}

/// Takes the machine out of a snapshot, which goes to the repository. The folder of the `project` is
/// `<project>` in every string of it, and the folder that one is in `<temp>`. `Err` when it still has
/// one of `folders`, such as the person's own, however it is written there: the ids of the elements
/// and the names of the state's fields that do, never the texts.
pub fn hide_machine(
    snapshot: &mut Value,
    project: Option<&Path>,
    folders: &[PathBuf],
) -> Result<(), Vec<String>> {
    if let Some(project) = project {
        replace_text(snapshot, &project.to_string_lossy(), r"<temp>\<project>");
        if let Some(name) = project.file_name() {
            replace_text(snapshot, &name.to_string_lossy(), "<project>");
        }
    }
    let folders = folders.iter().map(|folder| {
        let folder = plain(&folder.to_string_lossy());
        let folder = folder.trim_start_matches(r"\\?\");
        folder.trim_end_matches('\\').to_owned()
    });
    let folders: Vec<String> = folders.filter(|folder| !folder.is_empty()).collect();
    let elements = snapshot["elements"].as_array().into_iter().flatten();
    let elements = elements.map(|element| (element["id"].as_str().unwrap_or_default(), element));
    let fields = snapshot["state"].as_object().into_iter().flatten();
    let fields = fields.map(|(field, value)| (field.as_str(), value));
    let left = elements.chain(fields);
    let left = left.filter(|(_, value)| holds(value, &folders));
    let left: Vec<String> = left.map(|(id, _)| id.to_owned()).collect();
    if left.is_empty() { Ok(()) } else { Err(left) }
}

/// Replaces `from` with `to` in every string of `value`, keys excepted.
fn replace_text(value: &mut Value, from: &str, to: &str) {
    match value {
        Value::String(text) => {
            let written = as_written(text);
            if written.contains(from) {
                *text = written.replace(from, to);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| replace_text(v, from, to)),
        Value::Object(map) => map.values_mut().for_each(|v| replace_text(v, from, to)),
        _ => {}
    }
}

/// `text` without the characters that nobody sees, with which a question of the interface keeps a
/// path whole: each space there is two of them, and a part that is written from the right has one
/// after it.
fn as_written(text: &str) -> String {
    let spaces = ["\u{200b}\u{a0}", "\u{200b}\u{2007}"];
    let mut written = text.replace('\u{200e}', "");
    for space in spaces {
        written = written.replace(space, " ");
    }
    written
}

/// `text` as paths are compared: in one letter case, with one separator.
fn plain(text: &str) -> String {
    as_written(text).replace('/', "\\").to_lowercase()
}

/// Whether a string of `value`, a key included, has one of `folders` ([`plain`]).
fn holds(value: &Value, folders: &[String]) -> bool {
    let has = |text: &str| {
        let text = plain(text);
        folders.iter().any(|folder| text.contains(folder.as_str()))
    };
    match value {
        Value::String(text) => has(text),
        Value::Array(items) => items.iter().any(|item| holds(item, folders)),
        Value::Object(map) => map
            .iter()
            .any(|(key, item)| has(key) || holds(item, folders)),
        _ => false,
    }
}

/// The snapshot's text: JSON with one member per line and keys sorted, arrays of plain values
/// (bounds, states) on one line, and a final line feed.
pub fn render(snapshot: &Value) -> String {
    let mut text = String::new();
    write_value(snapshot, 0, &mut text);
    text.push('\n');
    text
}

fn write_value(value: &Value, indent: usize, out: &mut String) {
    let pad = |n: usize| " ".repeat(n);
    match value {
        Value::Object(map) if !map.is_empty() => {
            out.push_str("{\n");
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (i, key) in keys.iter().enumerate() {
                out.push_str(&pad(indent + 2));
                out.push_str(&Value::String((*key).clone()).to_string());
                out.push_str(": ");
                write_value(&map[key.as_str()], indent + 2, out);
                out.push_str(if i + 1 < keys.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(indent));
            out.push('}');
        }
        Value::Array(items) if items.iter().any(|v| v.is_object() || v.is_array()) => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                out.push_str(&pad(indent + 2));
                write_value(item, indent + 2, out);
                out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(indent));
            out.push(']');
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(Value::to_string).collect();
            out.push('[');
            out.push_str(&parts.join(", "));
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// The differences between a baseline and a new snapshot, one readable line each; empty when
/// they match.
pub fn compare(expected: &Value, actual: &Value) -> Vec<String> {
    let mut diff = Vec::new();
    let index = |snapshot: &Value| -> Vec<(String, Value)> {
        snapshot["elements"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| (e["id"].as_str().unwrap_or_default().to_owned(), e.clone()))
            .collect()
    };
    let (before, after) = (index(expected), index(actual));
    for (id, element) in &before {
        if !after.iter().any(|(other, _)| other == id) {
            diff.push(format!("- {id}: gone ({})", summary(element)));
        }
    }
    for (id, element) in &after {
        match before.iter().find(|(other, _)| other == id) {
            None => diff.push(format!("+ {id}: new ({})", summary(element))),
            Some((_, old)) => compare_element(id, old, element, &mut diff),
        }
    }
    let fields = |snapshot: &Value| snapshot["state"].as_object().cloned().unwrap_or_default();
    let (old_state, new_state) = (fields(expected), fields(actual));
    let mut keys: Vec<&String> = old_state.keys().chain(new_state.keys()).collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let (old, new) = (
            old_state.get(key).unwrap_or(&Value::Null),
            new_state.get(key).unwrap_or(&Value::Null),
        );
        if old != new {
            diff.push(format!("~ state.{key}: {old} -> {new}"));
        }
    }
    diff
}

fn compare_element(id: &str, old: &Value, new: &Value, diff: &mut Vec<String>) {
    for field in ["role", "name", "states", "live"] {
        if old[field] != new[field] {
            diff.push(format!("~ {id}: {field} {} -> {}", old[field], new[field]));
        }
    }
    let numbers = |v: &Value| -> Vec<f64> {
        v["bounds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_f64)
            .collect()
    };
    let (a, b) = (numbers(old), numbers(new));
    let close = a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= TOLERANCE);
    if !close {
        diff.push(format!(
            "~ {id}: bounds {} -> {}",
            old["bounds"], new["bounds"]
        ));
    }
}

/// Characters beyond ASCII that an English name may hold: typographic punctuation and
/// arrows the interface uses in both languages, and the marks that nobody sees around what a
/// plugin puts in a text, which keep its direction to itself.
const ENGLISH_EXTRA: &[char] = &[
    '\u{b7}', '\u{2026}', '\u{2192}', '\u{2190}', '\u{2191}', '\u{2193}', '\u{21c5}', '\u{d7}',
    '\u{2014}', '\u{2013}', '\u{2022}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2068}',
    '\u{2069}', '\u{200e}',
];

/// Names written the same in every language: the Portuguese language's own name in the
/// language list.
const SAME_IN_EVERY_LANGUAGE: &[&str] = &["Portugu\u{ea}s (Brasil)"];

/// The elements of a snapshot taken in English whose name holds a character outside ASCII
/// and [`ENGLISH_EXTRA`] (and is not [`SAME_IN_EVERY_LANGUAGE`]): a text left in Portuguese.
/// Each is `id: "name"`.
pub fn untranslated_names(snapshot: &Value) -> Vec<String> {
    snapshot["elements"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let name = e["name"].as_str()?;
            if SAME_IN_EVERY_LANGUAGE.contains(&name) {
                return None;
            }
            name.chars()
                .any(|c| !c.is_ascii() && !ENGLISH_EXTRA.contains(&c))
                .then(|| format!("{}: {name:?}", e["id"].as_str().unwrap_or_default()))
        })
        .collect()
}

fn summary(element: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(role) = element["role"].as_str() {
        parts.push(role.to_owned());
    }
    if let Some(name) = element["name"].as_str() {
        parts.push(format!("\"{name}\""));
    }
    parts.push(element["bounds"].to_string());
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(elements: Value) -> Value {
        json!({ "elements": elements })
    }

    #[test]
    fn english_names_beyond_ascii_are_reported() {
        let t = tree(json!([
            {"id": "a", "bounds": [0, 0, 1, 1], "role": "button", "name": "Close", "states": []},
            {"id": "b", "bounds": [0, 0, 1, 1], "role": "button", "name": "Fechar ação", "states": []},
            {"id": "c", "bounds": [0, 0, 1, 1], "role": "status", "name": "Git · main …", "states": []},
            {"id": "d", "bounds": [0, 0, 1, 1], "role": "group", "states": []},
            {"id": "e", "bounds": [0, 0, 1, 1], "role": "menuitem", "name": "Português (Brasil)", "states": []},
            {"id": "f", "bounds": [0, 0, 1, 1], "role": "row", "name": "Row \u{2068}1\u{2069}\u{200e}", "states": []},
        ]));
        let snapshot = build(&t, &json!({}), &[]);
        assert_eq!(untranslated_names(&snapshot), ["b: \"Fechar ação\""]);
    }

    #[test]
    fn a_snapshot_sorts_elements_and_keeps_the_selected_state() {
        let t = tree(json!([
            {"id": "b", "bounds": [0.0, 0.0, 10.0, 10.0], "role": "button", "name": "B", "states": []},
            {"id": "a", "bounds": [1.0, 2.0, 3.0, 4.0], "role": null, "name": null, "states": ["on"], "extra": 1},
        ]));
        let state = json!({"experience": "workbench", "noise": 42});
        let snapshot = build(&t, &state, &["experience", "missing"]);
        assert_eq!(snapshot["elements"][0]["id"], "a");
        assert!(snapshot["elements"][0].get("extra").is_none());
        assert_eq!(
            snapshot["state"],
            json!({"experience": "workbench", "missing": null})
        );
        let text = render(&snapshot);
        assert!(text.ends_with("}\n"));
        // Keys are sorted: `bounds` comes before `id`; plain arrays stay on one line.
        assert!(text.find("\"bounds\"") < text.find("\"id\""));
        assert!(text.contains("\"bounds\": [1.0, 2.0, 3.0, 4.0],"), "{text}");
        assert!(text.contains("\"states\": [\"on\"]"), "{text}");
        let again: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(again, snapshot);
    }

    #[test]
    fn bounds_match_within_a_pixel_and_everything_else_exactly() {
        let snapshot = |x: f64, name: &str, states: Value, experience: &str| {
            build(
                &tree(
                    json!([{"id": "a", "bounds": [x, 0.0, 10.0, 10.0], "role": "button", "name": name, "states": states}]),
                ),
                &json!({"experience": experience}),
                &["experience"],
            )
        };
        let base = snapshot(10.0, "A", json!([]), "workbench");
        assert!(compare(&base, &snapshot(10.9, "A", json!([]), "workbench")).is_empty());
        assert!(compare(&base, &snapshot(9.0, "A", json!([]), "workbench")).is_empty());
        let moved = compare(&base, &snapshot(11.5, "A", json!([]), "workbench"));
        assert_eq!(moved.len(), 1);
        assert!(moved[0].starts_with("~ a: bounds"));
        let renamed = compare(&base, &snapshot(10.0, "B", json!(["on"]), "geppio-code"));
        assert_eq!(
            renamed,
            [
                "~ a: name \"A\" -> \"B\"",
                "~ a: states [] -> [\"on\"]",
                "~ state.experience: \"workbench\" -> \"geppio-code\"",
            ]
        );
    }

    #[test]
    fn when_a_message_is_said_is_kept_and_compared() {
        let snapshot = |live: Value| {
            let mut message = json!({"id": "a", "bounds": [0, 0, 1, 1], "role": "status", "name": "Saved", "states": []});
            message["live"] = live;
            build(&tree(json!([message])), &json!({}), &[])
        };
        let (said, mute) = (snapshot(json!("polite")), snapshot(Value::Null));
        assert_eq!(said["elements"][0]["live"], "polite");
        assert!(mute["elements"][0].get("live").is_none());
        assert!(compare(&said, &said).is_empty());
        assert_eq!(compare(&said, &mute), ["~ a: live \"polite\" -> null"]);
    }

    #[test]
    fn a_time_that_changes_with_each_run_is_not_kept() {
        let name = |text: &str| {
            let element = json!({"id": "a", "bounds": [0, 0, 1, 1], "role": "status", "name": text, "states": []});
            let snapshot = build(&tree(json!([element])), &json!({}), &[]);
            snapshot["elements"][0]["name"].as_str().unwrap().to_owned()
        };
        let once = "\u{da}ltima leitura: 24/12/2026, 02:33:13";
        assert_eq!(name(once), "\u{da}ltima leitura: <d/m/y, time>");
        let twice = "Read 2026-12-24 02:33:20, then 2026-12-24 02:34:20.";
        assert_eq!(name(twice), "Read <y-m-d time>, then <y-m-d time>.");
        // The date of a commit is the fixture's own.
        let commit = "Fixture Author \u{b7} 2026-01-01T12:00:00.000Z";
        assert_eq!(name(commit), commit);
    }

    #[test]
    fn uuids_are_numbered_in_paint_order_and_nested_fields_are_kept() {
        let a = "17cb585d-2002-4f51-9902-4eb5ed299f03";
        let b = "00000000-1111-4222-8333-444444444444";
        let t = tree(json!([
            {"id": format!("bar-bar-{b}"), "bounds": [0, 0, 1, 1], "role": "button", "name": "B", "states": []},
            {"id": format!("bar-bar-{a}"), "bounds": [0, 0, 1, 1], "role": "button", "name": "A", "states": []},
            {"id": "plain-0123456789abcdef0123456789abcdef0123", "bounds": [0, 0, 1, 1], "role": null, "name": null, "states": []},
        ]));
        let state = json!({"activeBar": format!("bar:{a}"), "tools": {"reports": ["x"], "lastRead": "now"}});
        let snapshot = build(&t, &state, &["activeBar", "tools/reports"]);
        let ids: Vec<&str> = snapshot["elements"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            [
                "bar-bar-<uuid-1>",
                "bar-bar-<uuid-2>",
                "plain-0123456789abcdef0123456789abcdef0123"
            ]
        );
        assert_eq!(snapshot["elements"][0]["name"], "B");
        assert_eq!(
            snapshot["state"],
            json!({"activeBar": "bar:<uuid-2>", "tools/reports": ["x"]})
        );
    }

    #[test]
    fn git_s_changes_and_commits_are_numbered_in_paint_order() {
        let element = |id: &str| json!({"id": id, "bounds": [0, 0, 1, 1], "role": null, "name": null, "states": []});
        let ids = |shown: &[&str]| {
            let elements: Vec<Value> = shown.iter().map(|id| element(id)).collect();
            let snapshot = build(&tree(json!(elements)), &json!({}), &[]);
            let elements = snapshot["elements"].as_array().unwrap().clone();
            let ids = elements
                .iter()
                .map(|e| e["id"].as_str().unwrap().to_owned());
            ids.collect::<Vec<_>>()
        };
        // Painted from the top: a staged change that has a later number, one that is in both
        // groups, and a commit, whose numbers are of their own.
        assert_eq!(
            ids(&[
                "git-code-file-index-12",
                "git-code-action-index-12",
                "git-code-file-index-3",
                "git-code-file-working-3",
                "git-code-action-working-3",
                "git-window-commit-15",
                "git-window-commit-12",
                "git-window-history-file-31",
            ]),
            [
                "git-code-action-index-<change-1>",
                "git-code-action-working-<change-2>",
                "git-code-file-index-<change-1>",
                "git-code-file-index-<change-2>",
                "git-code-file-working-<change-2>",
                "git-window-commit-<commit-1>",
                "git-window-commit-<commit-2>",
                "git-window-history-file-<file-1>",
            ]
        );
        // Any other id keeps its number.
        let others = ["code-search-result-3", "git-code-panel", "session-index-3"];
        assert_eq!(ids(&others), others);
    }

    #[test]
    fn the_folder_of_the_project_is_hidden_in_every_string() {
        let folder = r"C:\some one\Temp\geppio-test-ui-9";
        // As a question draws it: whole words, and a part of the other direction in its order.
        let drawn = "C:\\some\u{200b}\u{a0}one\\\u{200e}Temp\\geppio-test-ui-9";
        let mut value = json!({
            "a": "Projeto: geppio-test-ui-9",
            "b": ["geppio-test-ui-9", 3],
            "c": format!(r"{folder} e {folder}\src"),
            "d": drawn,
            "e": "1\u{a0}000",
        });
        assert_eq!(
            hide_machine(&mut value, Some(Path::new(folder)), &[]),
            Ok(())
        );
        assert_eq!(
            value,
            json!({
                "a": "Projeto: <project>",
                "b": ["<project>", 3],
                "c": r"<temp>\<project> e <temp>\<project>\src",
                "d": r"<temp>\<project>",
                "e": "1\u{a0}000",
            })
        );
    }

    /// However it is written there.
    #[test]
    fn a_result_that_still_has_a_folder_of_the_machine_is_refused() {
        let folders = [r"C:\Users\Some One", r"\\?\D:\Temp\", ""];
        let folders = folders.map(PathBuf::from);
        let project = Path::new(r"D:\Temp\geppio-test-ui-9");
        let snapshot = |name: &str, field: Value| {
            json!({
                "elements": [
                    {"id": "clean", "name": r"D:\Projects"},
                    {"id": "shown", "name": name},
                ],
                "state": {"documents": field, "theme": "dark"},
            })
        };
        let left = |mut snapshot: Value| hide_machine(&mut snapshot, Some(project), &folders);
        let clean = json!(["notes.txt"]);
        assert_eq!(
            left(snapshot(r"D:\Temp\geppio-test-ui-9\src", clean.clone())),
            Ok(())
        );
        for name in [
            r"C:\Users\Some One",
            "c:/users/some one/project",
            "In C:\\Users\\Some\u{200b}\u{a0}One\\project",
            r"D:\TEMP\another",
        ] {
            let found = left(snapshot(name, clean.clone()));
            assert_eq!(found, Err(vec!["shown".to_owned()]), "{name}");
        }
        for field in [json!([{"path": r"D:\Temp\x"}]), json!({r"D:\Temp\x": 1})] {
            let found = left(snapshot("Notes", field.clone()));
            assert_eq!(found, Err(vec!["documents".to_owned()]), "{field}");
        }
    }

    #[test]
    fn added_and_removed_elements_are_listed() {
        let one = build(
            &tree(
                json!([{"id": "a", "bounds": [0, 0, 1, 1], "role": "button", "name": "A", "states": []}]),
            ),
            &json!({}),
            &[],
        );
        let other = build(
            &tree(
                json!([{"id": "b", "bounds": [0, 0, 1, 1], "role": null, "name": null, "states": []}]),
            ),
            &json!({}),
            &[],
        );
        assert_eq!(
            compare(&one, &other),
            ["- a: gone (button \"A\" [0,0,1,1])", "+ b: new ([0,0,1,1])"]
        );
    }
}
