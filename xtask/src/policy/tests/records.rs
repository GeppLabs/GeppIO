use super::super::records::*;
use super::messages;

const FILE: &str = "src/geppio-plugin-api/src/manifest/record.rs";
const RULE: &str = "a record type holds no value type of the JSON library; hold \
                    `geppio_format::Plain` (docs/architecture/data.md)";

fn said(line: usize, record: &str, token: &str) -> String {
    format!("{FILE}: line {line}: `{record}` derives `Deserialize` and names `{token}`; {RULE}")
}

fn found(line: usize, what: &str) -> String {
    format!("{FILE}: line {line}: {what}; {RULE}")
}

#[test]
fn a_record_holds_no_value_type_of_the_json_library() {
    let source = [
        /* 1 */ "use serde_json::{Map, Value as Json};",
        /* 2 */ "use serde::Deserialize;",
        /* 3 */ "type Members = Map<String, Json>;",
        /* 4 */ "#[derive(Debug, Deserialize)]",
        /* 5 */ "#[serde(deny_unknown_fields)]",
        /* 6 */ "pub(crate) struct A {",
        /* 7 */ "    scope: Option<serde_json::Value>,",
        /* 8 */ "    data: Json,",
        /* 9 */ "    members: Members,",
        /* 10 */ "    raw: Box<RawValue>,",
        /* 11 */ "}",
        /* 12 */ "#[derive(serde::Deserialize)] enum B { One(serde_json::Number), Two }",
        /* 13 */ "#[derive(Deserialize)] struct C(Vec<Json>);",
        /* 14 */
        "#[cfg_attr(test, derive(Deserialize))] struct D<T = Map<String, u8>> { t: T }",
    ]
    .join("\n");
    assert_eq!(
        messages(&check_records(FILE, &source)),
        vec![
            found(3, "the alias `Members` names the JSON library"),
            said(7, "A", "serde_json"),
            said(8, "A", "Json"),
            said(9, "A", "Members"),
            said(10, "A", "RawValue"),
            said(12, "B", "serde_json"),
            said(13, "C", "Json"),
            said(14, "D", "Map"),
        ]
    );
}

#[test]
fn the_value_types_are_refused_by_name_whatever_the_imports() {
    // No import at all: `Value`, `Number` and `RawValue` are still refused, by any path.
    let source = [
        /* 1 */ "struct Value;",
        /* 2 */ "#[derive(Deserialize)] struct R { v: Value, n: other::Number }",
        /* 3 */ "#[derive(Deserialize)] enum E { Raw(Box<RawValue>), Text(String) }",
        /* 4 */ "#[derive(Deserialize)] struct M { m: Map<String, u8> }",
    ]
    .join("\n");
    assert_eq!(
        messages(&check_records(FILE, &source)),
        vec![
            said(2, "R", "Value"),
            said(2, "R", "Number"),
            said(3, "E", "RawValue"),
        ]
    );
    // `Map` once the file names the library anywhere.
    let named = format!("fn f() -> String {{ serde_json::to_string(&1).unwrap() }}\n{source}");
    assert_eq!(
        messages(&check_records(FILE, &named)),
        vec![
            said(3, "R", "Value"),
            said(3, "R", "Number"),
            said(4, "E", "RawValue"),
            said(5, "M", "Map"),
        ]
    );
}

#[test]
fn the_library_is_never_renamed_its_value_module_never_imported() {
    let source = [
        /* 1 */ "use serde_json as json;",
        /* 2 */ "extern crate serde_json as j;",
        /* 3 */ "use serde_json::{self as k, json};",
        /* 4 */ "use serde_json::value::RawValue;",
        /* 5 */ "use serde_json::{json, value};",
        /* 6 */ "use serde_json::value;",
        /* 7 */ "use serde_json::{to_string, from_str};",
        /* 8 */ "fn f() { let v = serde_json::value::to_value(1); }",
    ]
    .join("\n");
    assert_eq!(
        messages(&check_records(FILE, &source)),
        vec![
            found(1, "`serde_json` is renamed"),
            found(2, "`serde_json` is renamed"),
            found(3, "`serde_json` is renamed"),
            found(4, "`serde_json::value` is imported"),
            found(5, "`serde_json::value` is imported"),
            found(6, "`serde_json::value` is imported"),
        ]
    );
}

#[test]
fn no_alias_names_the_library_anywhere() {
    let source = [
        /* 1 */ "use serde_json::{Map, Value};",
        /* 2 */ "pub(crate) type Object = Map<String, Value>;",
        /* 3 */ "type Failure = (String, Option<serde_json::Value>);",
        /* 4 */ "type Count = u32;",
        /* 5 */ "impl<'de> Visitor<'de> for Walk { type Value = Value; }",
        /* 6 */ "trait Read { type Value; }",
        /* 7 */ "fn f(x: impl Fn()) { type Local = Map<String, u8>; }",
        /* 8 */ "pub trait T { type Out = Value; }",
    ]
    .join("\n");
    assert_eq!(
        messages(&check_records(FILE, &source)),
        vec![
            found(2, "the alias `Object` names the JSON library"),
            found(3, "the alias `Failure` names the JSON library"),
            found(7, "the alias `Local` names the JSON library"),
        ]
    );
}

#[test]
fn other_types_and_other_files_pass() {
    let source = [
        "use serde_json::Value;",
        "use geppio_format::Plain;",
        "#[derive(Serialize)] struct Out { v: Value }",
        "#[derive(Deserialize)] struct In { scope: Option<Plain>, value: u32, map: Mapping }",
        "fn f(v: &serde_json::Value) -> Value { v.clone() }",
        "// #[derive(Deserialize)] struct Commented { v: Value }",
        "#[derive(Deserialize)] struct Named { number: u64, value_text: String }",
    ]
    .join("\n");
    assert!(
        check_records(FILE, &source).is_empty(),
        "{:#?}",
        check_records(FILE, &source)
    );
    // Without the library named, `Map` is the file's own.
    let own = "struct Map; #[derive(Deserialize)] struct R { m: Map }";
    assert!(check_records(FILE, own).is_empty());
    // Tests are not records read from untrusted input.
    let bad = "#[derive(Deserialize)] struct T { v: serde_json::Value }";
    for path in [
        "src/geppio-format/src/tests.rs",
        "src/geppio-plugin-api/tests/recorded/main.rs",
        "xtask/src/golden/value.rs",
    ] {
        assert!(check_records(path, bad).is_empty(), "{path}");
    }
    let prefs = "src/geppio/src/prefs.rs";
    assert_eq!(check_records(prefs, bad).len(), 1);
    // A module declared right after `#[cfg(test)]` is a test; only that module.
    let inline = format!("fn a() {{}}\n#[cfg(test)]\nmod tests {{\n{bad}\n}}\n");
    assert!(check_records(prefs, &inline).is_empty());
    let attributed = format!("#[cfg(test)]\n#[allow(dead_code)]\npub(crate) mod t {{ {bad} }}");
    assert!(check_records(prefs, &attributed).is_empty());
    let declared = format!("#[cfg(test)]\nmod tests;\n{bad}\n");
    assert_eq!(check_records(prefs, &declared).len(), 1);
    // `#[cfg(test)]` on anything else cuts nothing.
    let item = format!("#[cfg(test)]\nfn helper() {{}}\n{bad}\n");
    assert_eq!(check_records(prefs, &item).len(), 1);
    let on_record = format!("#[cfg(test)]\n{bad}\n");
    assert_eq!(check_records(prefs, &on_record).len(), 1);
}
