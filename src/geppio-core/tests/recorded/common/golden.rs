//! Cases and their recorded results.
//!
//! `tests/cases/<file>.json` holds the inputs: every key except `shared` is a section, a list
//! of cases; `shared` holds tables the cases refer to by name. `tests/golden/<file>.json` holds
//! what the model produced for them: the same sections, each a list of
//! `{"case": <id>, "result": <value>}` in case order, where the id is the case's `name` or else
//! its index.
//!
//! A test computes the result of every case of a section, records it, and finishes: the
//! results are compared with the golden file, or, with `GEPPIO_BLESS=1`, written to it. A
//! blessed result that still matches the recorded one within the rules keeps the recorded
//! value, so a bless rewrites only what changed.

use std::fmt::Write as _;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use super::json::{self, Json, JsonExt, JsonObject, ObjectExt, same_value};

use super::layout;

/// The environment variable that turns comparison into rewriting.
pub const BLESS: &str = "GEPPIO_BLESS";

/// How a recorded value is compared with the actual one. A value's key is the nearest object
/// key on its path (array items take their array's key; the result itself has the key `""`).
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// Keys whose numbers may differ by at most `tolerance`; every other number is exact.
    pub approx: &'static [&'static str],
    pub tolerance: f64,
    /// Keys whose strings are JSON texts compared as values (property order ignored, numbers
    /// exact); every other string is compared byte for byte.
    pub json_texts: &'static [&'static str],
    /// Keys whose strings are JSON texts compared as values with `approx` applying inside.
    pub approx_texts: &'static [&'static str],
}

/// Everything exact.
pub const EXACT: Rules = Rules {
    approx: &[],
    tolerance: 0.0,
    json_texts: &[],
    approx_texts: &[],
};

/// Rectangles, guides and spacings within 1e-9; counters and everything else exact.
pub const GEOMETRY: Rules = Rules {
    approx: &[
        "x", "y", "width", "height", "line", "from", "to", "peerLine", "gap",
    ],
    tolerance: 1e-9,
    json_texts: &[],
    approx_texts: &[],
};

impl Rules {
    pub const fn with_json_texts(self, json_texts: &'static [&'static str]) -> Self {
        Self { json_texts, ..self }
    }

    pub const fn with_approx_texts(self, approx_texts: &'static [&'static str]) -> Self {
        Self {
            approx_texts,
            ..self
        }
    }

    /// The rules inside a JSON text held under `key`, if it holds one.
    fn inside(&self, key: &str) -> Option<Rules> {
        if self.json_texts.contains(&key) {
            Some(EXACT)
        } else if self.approx_texts.contains(&key) {
            Some(Rules {
                json_texts: &[],
                approx_texts: &[],
                ..*self
            })
        } else {
            None
        }
    }

    fn same_number(&self, key: &str, expected: f64, actual: f64) -> bool {
        if self.approx.contains(&key) {
            (expected - actual).abs() <= self.tolerance
                || (expected.is_infinite() && expected == actual)
        } else {
            expected == actual
        }
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn read(folder: &str, file: &str) -> Option<Json> {
    let path = root().join(folder).join(format!("{file}.json"));
    let text = std::fs::read_to_string(&path).ok()?;
    Some(json::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
}

/// One case of a section: its id and its input.
pub struct Case<'a> {
    pub id: Json,
    pub input: &'a Json,
}

impl Deref for Case<'_> {
    type Target = Json;
    fn deref(&self) -> &Json {
        self.input
    }
}

impl Case<'_> {
    /// The id as messages show it.
    pub fn label(&self) -> String {
        label(&self.id)
    }
}

fn label(id: &Json) -> String {
    match id {
        Json::String(name) => format!("{name:?}"),
        other => other.stringify(),
    }
}

/// The id of a case: its `name`, or else its position.
pub fn case_id(case: &Json, index: usize) -> Json {
    match case.get("name") {
        Some(Json::String(name)) => Json::String(name.clone()),
        _ => Json::from(index as u64),
    }
}

/// A case file.
pub struct Cases {
    file: &'static str,
    root: Json,
}

impl Cases {
    pub fn load(file: &'static str) -> Self {
        let root = read("cases", file).unwrap_or_else(|| panic!("tests/cases/{file}.json"));
        Self { file, root }
    }

    /// A table of `shared`.
    pub fn shared(&self, key: &str) -> &Json {
        self.root
            .get("shared")
            .and_then(|shared| shared.get(key))
            .unwrap_or_else(|| panic!("cases/{}.json: no shared `{key}`", self.file))
    }

    /// The named entry of a shared table (a list of objects with `name`).
    pub fn named(&self, table: &str, name: &str) -> &Json {
        self.shared(table)
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| item.get("name").and_then(Json::as_str) == Some(name))
            })
            .unwrap_or_else(|| panic!("cases/{}.json: no `{name}` in `{table}`", self.file))
    }

    /// The cases of a section.
    pub fn section(&self, name: &str) -> Vec<Case<'_>> {
        let items = self
            .root
            .get(name)
            .and_then(Json::as_array)
            .unwrap_or_else(|| panic!("cases/{}.json: no section `{name}`", self.file));
        items
            .iter()
            .enumerate()
            .map(|(index, input)| Case {
                id: case_id(input, index),
                input,
            })
            .collect()
    }

    /// The recorder of a section's results.
    pub fn golden(&self, section: &'static str, rules: Rules) -> Golden {
        let ids = self.section(section).into_iter().map(|c| c.id).collect();
        Golden {
            file: self.file,
            section,
            rules,
            ids,
            recorded: Vec::new(),
        }
    }
}

/// The results of one section, compared or blessed by [`Golden::finish`].
pub struct Golden {
    file: &'static str,
    section: &'static str,
    rules: Rules,
    ids: Vec<Json>,
    recorded: Vec<(Json, Json, Rules)>,
}

impl Golden {
    /// The result of `case`, compared with the section's rules.
    pub fn record(&mut self, case: &Case, result: Json) {
        self.recorded.push((case.id.clone(), result, self.rules));
    }

    /// The result of `case`, compared with `rules`.
    pub fn record_with(&mut self, case: &Case, result: Json, rules: Rules) {
        self.recorded.push((case.id.clone(), result, rules));
    }

    /// Compares every recorded result with the golden file and panics with the differences,
    /// or rewrites the golden section when blessing.
    pub fn finish(self) {
        let recorded: Vec<&Json> = self.recorded.iter().map(|(id, _, _)| id).collect();
        let expected: Vec<&Json> = self.ids.iter().collect();
        assert!(
            recorded.len() == expected.len()
                && recorded
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| same_value(a, b)),
            "cases/{}.json `{}`: every case is recorded once, in order",
            self.file,
            self.section
        );
        let golden = read("golden", self.file);
        let entries = golden
            .as_ref()
            .and_then(|g| g.get(self.section))
            .and_then(Json::as_array);
        if blessing() {
            self.bless(entries.map(Vec::as_slice).unwrap_or_default());
        } else {
            self.compare(entries.map(Vec::as_slice));
        }
    }

    fn compare(&self, entries: Option<&[Json]>) {
        let Some(entries) = entries else {
            panic!(
                "golden/{}.json has no section `{}`: {}",
                self.file,
                self.section,
                hint()
            );
        };
        let mut report = String::new();
        let mut differing = 0;
        for (index, (id, actual, rules)) in self.recorded.iter().enumerate() {
            let mut found = Vec::new();
            match entries.get(index) {
                Some(entry) if entry.get("case").is_some_and(|c| same_value(c, id)) => {
                    let expected = entry.get("result").unwrap_or(&Json::Null);
                    compare(expected, actual, rules, "", &mut String::new(), &mut found);
                }
                Some(entry) => found.push(format!(
                    "the golden entry at this position is case {}",
                    entry.get("case").map_or_else(|| "?".to_owned(), label)
                )),
                None => found.push("no golden entry".to_owned()),
            }
            if !found.is_empty() {
                differing += 1;
            }
            for line in found.iter().take(8) {
                let _ = writeln!(report, "  case {}: {line}", label(id));
            }
            if found.len() > 8 {
                let _ = writeln!(report, "  case {}: … {} more", label(id), found.len() - 8);
            }
        }
        if entries.len() > self.recorded.len() {
            differing += 1;
            let _ = writeln!(
                report,
                "  {} golden entries for {} cases",
                entries.len(),
                self.recorded.len()
            );
        }
        assert!(
            differing == 0,
            "golden/{}.json `{}`: {differing} of {} cases differ from the recorded results\n{report}{}",
            self.file,
            self.section,
            self.recorded.len(),
            hint()
        );
    }

    fn bless(&self, entries: &[Json]) {
        let fresh: Vec<Json> = self
            .recorded
            .iter()
            .enumerate()
            .map(|(index, (id, actual, rules))| {
                let old = entries
                    .get(index)
                    .filter(|entry| entry.get("case").is_some_and(|c| same_value(c, id)))
                    .and_then(|entry| entry.get("result"));
                let result =
                    old.map_or_else(|| actual.clone(), |old| merge(old, actual, rules, ""));
                Json::Object(
                    JsonObject::new()
                        .with("case", id.clone())
                        .with("result", result),
                )
            })
            .collect();
        write_section(self.file, self.section, Json::Array(fresh));
    }
}

fn blessing() -> bool {
    std::env::var_os(BLESS).is_some_and(|value| value == "1")
}

fn hint() -> String {
    format!(
        "If the change is intended, rewrite the golden files with \
         `cargo run --locked -p xtask -- bless` (or {BLESS}=1), review the diff like code and \
         explain it in the Issue."
    )
}

/// Serializes the read-modify-write of golden files between the tests of this binary.
static WRITING: Mutex<()> = Mutex::new(());

fn write_section(file: &str, section: &str, entries: Json) {
    let _guard = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let path = root().join("golden").join(format!("{file}.json"));
    let mut golden = match read("golden", file) {
        Some(Json::Object(object)) => object,
        _ => JsonObject::new(),
    };
    golden.insert(section.to_owned(), entries);
    let text = layout::document(&Json::Object(golden), true);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }
}

fn short(value: &Json) -> String {
    let text = value.stringify();
    if text.chars().count() > 160 {
        format!("{}…", text.chars().take(160).collect::<String>())
    } else {
        text
    }
}

/// Appends a line per difference between `expected` and `actual` at `path`.
fn compare(
    expected: &Json,
    actual: &Json,
    rules: &Rules,
    key: &str,
    path: &mut String,
    out: &mut Vec<String>,
) {
    let at = |path: &str| if path.is_empty() { "/" } else { path }.to_owned();
    match (expected, actual) {
        (Json::Number(e), Json::Number(a))
            if rules.same_number(
                key,
                e.as_f64().unwrap_or(f64::NAN),
                a.as_f64().unwrap_or(f64::NAN),
            ) => {}
        (Json::String(e), Json::String(a)) if rules.inside(key).is_some() => {
            match (json::parse(e), json::parse(a)) {
                (Ok(e), Ok(a)) => {
                    let inner_rules = rules.inside(key).unwrap_or(EXACT);
                    let mut inner = format!("{path} (JSON text)");
                    compare(&e, &a, &inner_rules, "", &mut inner, out);
                }
                _ if e == a => {}
                _ => out.push(format!(
                    "{}: expected {}, actual {}",
                    at(path),
                    short(expected),
                    short(actual)
                )),
            }
        }
        (Json::Array(e), Json::Array(a)) => {
            if e.len() != a.len() {
                out.push(format!(
                    "{}: expected {} items, actual {}",
                    at(path),
                    e.len(),
                    a.len()
                ));
            }
            for (index, (e, a)) in e.iter().zip(a).enumerate() {
                let length = path.len();
                let _ = write!(path, "/{index}");
                compare(e, a, rules, key, path, out);
                path.truncate(length);
            }
        }
        (Json::Object(e), Json::Object(a)) => {
            for (name, e) in e.iter() {
                let length = path.len();
                let _ = write!(path, "/{name}");
                match a.get(name) {
                    Some(a) => compare(e, a, rules, name, path, out),
                    None => out.push(format!("{path}: expected {}, actual absent", short(e))),
                }
                path.truncate(length);
            }
            for (name, a) in a.iter().filter(|(name, _)| !e.has(name.as_str())) {
                out.push(format!(
                    "{}/{name}: expected absent, actual {}",
                    path,
                    short(a)
                ));
            }
        }
        (e, a) if same_value(e, a) => {}
        (e, a) => out.push(format!(
            "{}: expected {}, actual {}",
            at(path),
            short(e),
            short(a)
        )),
    }
}

fn same(expected: &Json, actual: &Json, rules: &Rules, key: &str) -> bool {
    let mut found = Vec::new();
    compare(expected, actual, rules, key, &mut String::new(), &mut found);
    found.is_empty()
}

/// `actual`, keeping every part of `old` that still matches it within the rules.
fn merge(old: &Json, actual: &Json, rules: &Rules, key: &str) -> Json {
    if same(old, actual, rules, key) {
        return old.clone();
    }
    match (old, actual) {
        (Json::Array(o), Json::Array(a)) if o.len() == a.len() => Json::Array(
            o.iter()
                .zip(a)
                .map(|(o, a)| merge(o, a, rules, key))
                .collect(),
        ),
        (Json::Object(o), Json::Object(a)) if o.len() == a.len() && o.keys().all(|k| a.has(k)) => {
            let mut merged = JsonObject::new();
            for (name, a) in a.iter() {
                let o = o.get(name).unwrap_or(&Json::Null);
                merged.insert(name.clone(), merge(o, a, rules, name));
            }
            Json::Object(merged)
        }
        _ => actual.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Json {
        json::parse(text).unwrap()
    }

    #[test]
    fn differences_name_the_path_and_both_values() {
        let mut found = Vec::new();
        compare(
            &parse(r#"{"a":[1,{"x":1}],"b":"t","c":1}"#),
            &parse(r#"{"a":[1,{"x":1.5}],"b":"u","d":1}"#),
            &GEOMETRY,
            "",
            &mut String::new(),
            &mut found,
        );
        assert_eq!(
            found,
            [
                "/a/1/x: expected 1, actual 1.5",
                "/b: expected \"t\", actual \"u\"",
                "/c: expected 1, actual absent",
                "/d: expected absent, actual 1",
            ]
        );
    }

    #[test]
    fn tolerance_applies_only_to_its_keys_and_json_texts_ignore_order() {
        let near = |key: &str| parse(&format!(r#"{{"{key}":1.0000000000001}}"#));
        assert!(same(&near("x"), &parse(r#"{"x":1}"#), &GEOMETRY, ""));
        assert!(!same(
            &near("states"),
            &parse(r#"{"states":1}"#),
            &GEOMETRY,
            ""
        ));
        let texts = EXACT.with_json_texts(&[""]);
        let a = Json::from(r#"{"a":1,"b":[2]}"#);
        let b = Json::from(r#"{"b":[2],"a":1}"#);
        assert!(same(&a, &b, &texts, ""));
        assert!(!same(&a, &b, &EXACT, ""));
    }

    #[test]
    fn a_merge_keeps_what_still_matches() {
        let old = parse(r#"{"x":1,"y":2,"keep":[1,2]}"#);
        let actual = parse(r#"{"x":1.0000000000001,"y":3,"keep":[1,2]}"#);
        // The kept `x` is the recorded `1`, written without a fraction.
        let merged = merge(&old, &actual, &GEOMETRY, "");
        assert_eq!(merged["x"].to_string(), "1");
        assert!(same_value(&merged, &parse(r#"{"x":1,"y":3,"keep":[1,2]}"#)));
        let replaced = parse(r#"{"x":1}"#);
        assert!(same_value(
            &merge(&old, &replaced, &GEOMETRY, ""),
            &replaced
        ));
    }

    #[test]
    fn the_layout_splits_only_what_does_not_fit() {
        // `"c": {"long": "…"}` at indent 4 fills exactly the width; one more character splits
        // it. Golden files sort keys.
        let long = |n: usize| "x".repeat(n);
        let fits = layout::WIDTH - 4 - r#""c": "#.len() - r#"{"long": ""}"#.len();
        for (n, split) in [(fits, false), (fits + 1, true)] {
            let value = parse(&format!(
                r#"{{"b":[1,2],"a":{{"c":{{"long":"{}"}}}}}}"#,
                long(n)
            ));
            let c = if split {
                format!("{{\n      \"long\": \"{}\"\n    }}", long(n))
            } else {
                format!("{{\"long\": \"{}\"}}", long(n))
            };
            let expected = format!("{{\n  \"a\": {{\n    \"c\": {c}\n  }},\n  \"b\": [1, 2]\n}}\n");
            assert_eq!(layout::document(&value, true), expected, "{n}");
        }
    }
}
