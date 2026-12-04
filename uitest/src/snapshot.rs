//! Semantic snapshots: the elements on screen (automation id, bounds, role, name, states)
//! and selected fields of the application state, as stable JSON, and their comparison with a
//! baseline.
//!
//! The text is pretty-printed JSON with sorted keys and elements sorted by id, ending with a
//! line feed, so a baseline diff reads line by line. Two snapshots match when they list the
//! same ids with the same role, name and states, their bounds differ by at most
//! [`TOLERANCE`] logical pixels in each value, and the selected state fields are equal.
use serde_json::{Map, Value, json};

/// The largest difference, in logical pixels, between matching bounds values.
pub const TOLERANCE: f64 = 1.0;

/// The snapshot of a `tree` reply and the `fields` of a `state` reply.
pub fn build(tree: &Value, state: &Value, fields: &[&str]) -> Value {
    let mut elements: Vec<Value> = tree["elements"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|e| {
            json!({
                "id": e["id"],
                "bounds": e["bounds"],
                "role": e["role"],
                "name": e["name"],
                "states": e["states"],
            })
        })
        .collect();
    elements.sort_by(|a, b| {
        let key = |v: &Value| v["id"].as_str().unwrap_or_default().to_owned();
        key(a)
            .cmp(&key(b))
            .then_with(|| a.to_string().cmp(&b.to_string()))
    });
    let mut selected = Map::new();
    for field in fields {
        selected.insert((*field).to_owned(), state[*field].clone());
    }
    json!({ "elements": elements, "state": selected })
}

/// Replaces `from` with `to` in every string of `value`, keys excepted.
pub fn replace_text(value: &mut Value, from: &str, to: &str) {
    match value {
        Value::String(text) if text.contains(from) => *text = text.replace(from, to),
        Value::Array(items) => items.iter_mut().for_each(|v| replace_text(v, from, to)),
        Value::Object(map) => map.values_mut().for_each(|v| replace_text(v, from, to)),
        _ => {}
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
    for field in ["role", "name", "states"] {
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
    fn a_varying_name_is_replaced_in_every_string() {
        let mut value = json!({"a": "Projeto: geppio-test-ui-9", "b": ["geppio-test-ui-9", 3]});
        replace_text(&mut value, "geppio-test-ui-9", "<project>");
        assert_eq!(
            value,
            json!({"a": "Projeto: <project>", "b": ["<project>", 3]})
        );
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
