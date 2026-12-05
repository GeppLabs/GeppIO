//! The stable layout of the recorded cases and goldens, as the model's recorded-result tests
//! write it (`src/geppio-core/tests/recorded/common/layout.rs`). Scalars are written as the
//! model's JSON writer writes them. A container goes on one line, with `", "` and `": "`
//! separators, when that line fits in [`WIDTH`] characters (indent and key included);
//! otherwise it holds one member per line, indented by two spaces. Golden files sort object
//! keys; case files keep their order. LF line ends and a final newline.

use geppio_core::json::{Json, JsonObject, quote};

/// The widest line a container is written on before it is split.
pub const WIDTH: usize = 100;

/// The whole file: the top level always expanded, then a newline.
pub fn document(value: &Json, sort: bool) -> String {
    let mut out = String::new();
    match value {
        Json::Object(object) if !object.is_empty() => {
            out.push_str("{\n");
            for (index, (key, item)) in members(object, sort).into_iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                let key = format!("{}: ", quote(key));
                out.push_str("  ");
                out.push_str(&key);
                write(item, sort, 2, key.chars().count(), &mut out);
            }
            out.push_str("\n}\n");
        }
        other => {
            write(other, sort, 0, 0, &mut out);
            out.push('\n');
        }
    }
    out
}

fn members(object: &JsonObject, sort: bool) -> Vec<(&str, &Json)> {
    let mut members: Vec<(&str, &Json)> = object.iter().collect();
    if sort {
        members.sort_by(|a, b| a.0.cmp(b.0));
    }
    members
}

fn inline(value: &Json, sort: bool) -> String {
    match value {
        Json::Array(items) => {
            let parts: Vec<String> = items.iter().map(|item| inline(item, sort)).collect();
            format!("[{}]", parts.join(", "))
        }
        Json::Object(object) => {
            let parts: Vec<String> = members(object, sort)
                .into_iter()
                .map(|(key, item)| format!("{}: {}", quote(key), inline(item, sort)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        scalar => scalar.stringify(),
    }
}

fn write(value: &Json, sort: bool, indent: usize, prefix: usize, out: &mut String) {
    let one = inline(value, sort);
    let expandable = match value {
        Json::Array(items) => !items.is_empty(),
        Json::Object(object) => !object.is_empty(),
        _ => false,
    };
    if !expandable || indent + prefix + one.chars().count() <= WIDTH {
        out.push_str(&one);
        return;
    }
    let pad = " ".repeat(indent + 2);
    match value {
        Json::Array(items) => {
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad);
                write(item, sort, indent + 2, 0, out);
            }
            out.push('\n');
            out.push_str(&" ".repeat(indent));
            out.push(']');
        }
        Json::Object(object) => {
            out.push_str("{\n");
            for (index, (key, item)) in members(object, sort).into_iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                let key = format!("{}: ", quote(key));
                out.push_str(&pad);
                out.push_str(&key);
                write(item, sort, indent + 2, key.chars().count(), out);
            }
            out.push('\n');
            out.push_str(&" ".repeat(indent));
            out.push('}');
        }
        _ => {}
    }
}
