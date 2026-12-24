//! Cases and their recorded results, as the model's recorded results keep them
//! (`docs/development/testing.md`): `tests/cases/<file>.json` holds the inputs, every key but
//! `shared` a section; `tests/golden/<file>.json` the results, each section a list of
//! `{"case": <id>, "result": <value>}` in case order. With `GEPPIO_BLESS=1` the results are
//! written instead of compared. The values and the stable layout are the model's own
//! (`src/geppio-core/tests/recorded/common/`), so both crates' files follow one writer.

use std::collections::BTreeMap;
use std::path::PathBuf;

#[allow(dead_code)]
#[path = "../../../geppio-core/tests/recorded/common/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "../../../geppio-core/tests/recorded/common/layout.rs"]
mod layout;

pub use json::Json;
use json::same_value;

const BLESS: &str = "GEPPIO_BLESS";

pub fn blessing() -> bool {
    std::env::var_os(BLESS).is_some_and(|value| value == "1")
}

fn path(folder: &str, file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(folder)
        .join(format!("{file}.json"))
}

/// A case file.
pub struct Cases {
    value: Json,
}

impl Cases {
    pub fn load(file: &str) -> Cases {
        let path = path("cases", file);
        let text =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        Cases { value }
    }

    /// The table `key` of `shared`.
    pub fn shared(&self, key: &str) -> &Json {
        self.value
            .get("shared")
            .and_then(|shared| shared.get(key))
            .unwrap_or_else(|| panic!("no shared {key}"))
    }

    /// The cases of `section`, each with its id: its `name`, or else its index.
    pub fn section(&self, section: &str) -> Vec<(Json, &Json)> {
        let list = self
            .value
            .get(section)
            .and_then(Json::as_array)
            .unwrap_or_else(|| panic!("no section {section}"));
        list.iter()
            .enumerate()
            .map(|(index, case)| match case.get("name") {
                Some(Json::String(name)) => (Json::String(name.clone()), case),
                _ => (Json::from(index as u64), case),
            })
            .collect()
    }
}

/// The results of one case file, written or compared at the end.
pub struct Results {
    file: &'static str,
    sections: BTreeMap<String, Vec<Json>>,
}

impl Results {
    pub fn new(file: &'static str) -> Results {
        Results {
            file,
            sections: BTreeMap::new(),
        }
    }

    pub fn record(&mut self, section: &str, id: &Json, result: Json) {
        let mut entry = json::JsonObject::new();
        entry.insert("case".into(), id.clone());
        entry.insert("result".into(), result);
        self.sections
            .entry(section.into())
            .or_default()
            .push(Json::Object(entry));
    }

    /// Writes the golden file with `GEPPIO_BLESS=1`; otherwise compares with it and names the
    /// first difference.
    pub fn finish(self) {
        let mut document = json::JsonObject::new();
        for (section, entries) in &self.sections {
            document.insert(section.clone(), Json::Array(entries.clone()));
        }
        let document = Json::Object(document);
        let path = path("golden", self.file);
        if blessing() {
            std::fs::write(&path, layout::document(&document, true))
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            return;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "{}: {e}; run `cargo run --locked -p xtask -- bless`",
                path.display()
            )
        });
        let golden: Json =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for (section, entries) in &self.sections {
            let recorded = golden
                .get(section)
                .and_then(Json::as_array)
                .unwrap_or_else(|| panic!("{}: no section {section}", self.file));
            for (index, entry) in entries.iter().enumerate() {
                let Some(expected) = recorded.get(index) else {
                    panic!("{}/{section}: no entry for {}", self.file, entry["case"]);
                };
                assert!(
                    same_value(expected, entry),
                    "{}/{section} case {}:\n  recorded {}\n  actual   {}",
                    self.file,
                    entry["case"],
                    expected["result"],
                    entry["result"]
                );
            }
            assert_eq!(
                recorded.len(),
                entries.len(),
                "{}/{section}: entries",
                self.file
            );
        }
        let sections = golden.as_object().map_or(0, json::JsonObject::len);
        assert_eq!(sections, self.sections.len(), "{}: sections", self.file);
    }
}

/// `text` with each `{U+XXXX}` replaced by that character, so a case file names control,
/// direction and escape characters without holding them.
pub fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{U+") {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 3..];
        let end = tail
            .find('}')
            .unwrap_or_else(|| panic!("unclosed {{U+ in {text}"));
        let code = u32::from_str_radix(&tail[..end], 16).unwrap_or_else(|e| panic!("{text}: {e}"));
        out.push(char::from_u32(code).unwrap_or_else(|| panic!("U+{code:X} is no character")));
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The bytes a case describes: its `text`, or the shared text its `base` names, with each
/// `replace` pair applied once (`[from, to, n]` puts `n` copies of `to`, joined by commas),
/// then each `fill` (`[marker, piece, n]`: the marker replaced by `n` copies of `piece`), then
/// `prefix` (hexadecimal bytes) before it and spaces after it up to `padTo` bytes.
pub fn bytes(case: &Json, shared: impl Fn(&str) -> String) -> Vec<u8> {
    let mut text = match (case.get("text"), case.get("base")) {
        (Some(Json::String(text)), None) => expand(text),
        (None, Some(Json::String(base))) => shared(base),
        _ => panic!("a case has a text or a base: {case}"),
    };
    for pair in case
        .get("replace")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
    {
        let from = expand(pair[0].as_str().unwrap_or_else(|| panic!("{case}")));
        let to = expand(pair[1].as_str().unwrap_or_else(|| panic!("{case}")));
        // A third member repeats the replacement, joined by commas.
        let times = pair.get(2).and_then(Json::as_u64).unwrap_or(1) as usize;
        let to = vec![to; times].join(",");
        assert!(text.contains(&from), "{from} is not in {text}");
        text = text.replacen(&from, &to, 1);
    }
    for fill in case
        .get("fill")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
    {
        let marker = fill[0].as_str().unwrap_or_else(|| panic!("{case}"));
        let piece = expand(fill[1].as_str().unwrap_or_else(|| panic!("{case}")));
        let times = fill[2].as_u64().unwrap_or_else(|| panic!("{case}")) as usize;
        assert!(text.contains(marker), "{marker} is not in {text}");
        text = text.replacen(marker, &piece.repeat(times), 1);
    }
    let mut bytes = Vec::new();
    if let Some(prefix) = case.get("prefix").and_then(Json::as_str) {
        for pair in prefix.as_bytes().chunks(2) {
            let pair = std::str::from_utf8(pair).unwrap_or_default();
            bytes.push(u8::from_str_radix(pair, 16).unwrap_or_else(|e| panic!("{prefix}: {e}")));
        }
    }
    bytes.extend_from_slice(text.as_bytes());
    if let Some(to) = case.get("padTo").and_then(Json::as_u64) {
        bytes.resize(to as usize, b' ');
    }
    bytes
}

/// A refusal of the contract as its recorded result: the problem, its numbers and its path.
pub fn api_error(error: &geppio_plugin_api::ApiError) -> Json {
    use geppio_plugin_api::ApiError;
    let mut object = json::JsonObject::new();
    match error {
        ApiError::Manifest { path, problem } => refusal(&mut object, path, problem),
        ApiError::Texts {
            locale,
            path,
            problem,
        } => {
            object.insert("locale".into(), locale.name().into());
            refusal(&mut object, path, problem);
        }
        ApiError::View { path, problem } => view_refusal(&mut object, path, problem),
        ApiError::Frame(problem) => {
            object.insert("frame".into(), problem.name().into());
        }
        ApiError::Grammar(problem) => {
            object.insert("grammar".into(), problem.name().into());
        }
        _ => panic!("an error this harness does not know: {error:?}"),
    }
    Json::Object(object)
}

/// A tree's problem, its numbers and its path; one of its file, before the tree, says so.
fn view_refusal(
    object: &mut json::JsonObject,
    path: &geppio_plugin_api::Pointer,
    problem: &geppio_plugin_api::ViewProblem,
) {
    use geppio_plugin_api::ViewProblem;
    if let ViewProblem::File(problem) = problem {
        object.insert("file".into(), true.into());
        refusal(object, path, problem);
        return;
    }
    object.insert("problem".into(), problem.name().into());
    object.insert("path".into(), path.as_str().into());
    match problem {
        ViewProblem::NotInApi { since } => {
            object.insert("since".into(), (*since).into());
        }
        ViewProblem::TooLong { max }
        | ViewProblem::TooMany { max }
        | ViewProblem::TooDeep { max } => {
            object.insert("max".into(), (*max as u64).into());
        }
        _ => {}
    }
}

/// A file's problem, its numbers and its path.
fn refusal(
    object: &mut json::JsonObject,
    path: &geppio_plugin_api::Pointer,
    problem: &geppio_plugin_api::ManifestProblem,
) {
    use geppio_plugin_api::ManifestProblem;
    object.insert("problem".into(), problem.name().into());
    object.insert("path".into(), path.as_str().into());
    match problem {
        ManifestProblem::ApiTooNew {
            required,
            supported,
        } => {
            object.insert("required".into(), (*required).into());
            object.insert("supported".into(), (*supported).into());
        }
        ManifestProblem::NotInApi { since } => {
            object.insert("since".into(), (*since).into());
        }
        ManifestProblem::TooMany { max } => {
            object.insert("max".into(), (*max as u64).into());
        }
        ManifestProblem::Text(text) => {
            object.insert("text".into(), text.name().into());
        }
        _ => {}
    }
}
