//! Checks the two catalogs in `locales/` and generates `messages.rs` in `OUT_DIR`: the
//! `Msg` enum (one variant per id) and one static text table per language.
//!
//! The build fails, naming the file and the id, when a catalog is not in canonical form
//! (UTF-8, LF, one-space indent, ids sorted, final newline), defines an id twice, breaks the
//! id grammar, has an empty text, or when the two catalogs differ in their ids or in the
//! placeholders of an id.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The reference catalog first.
const EN: &str = "locales/en.json";
const PT_BR: &str = "locales/pt-BR.json";

type Catalog = Vec<(String, String)>;

fn main() {
    let root = PathBuf::from(env("CARGO_MANIFEST_DIR"));
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={EN}");
    println!("cargo:rerun-if-changed={PT_BR}");
    let en = read_catalog(&root, EN);
    let pt_br = read_catalog(&root, PT_BR);
    compare(&en, &pt_br);
    let out = PathBuf::from(env("OUT_DIR")).join("messages.rs");
    if let Err(error) = std::fs::write(&out, generate(&en, &pt_br)) {
        fail(&format!("cannot write {}: {error}", out.display()));
    }
}

/// A broken catalog stops the build with a message that names the file and the id.
#[expect(
    clippy::panic,
    reason = "a build script reports a broken catalog by failing"
)]
fn fail(message: &str) -> ! {
    panic!("geppio-i18n: {message}");
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| fail(&format!("{name} is not set")))
}

/// The catalog's entries in file order, after every check that needs only this file.
fn read_catalog(root: &Path, path: &str) -> Catalog {
    let text = std::fs::read_to_string(root.join(path))
        .unwrap_or_else(|error| fail(&format!("{path}: cannot read: {error}")));
    let object: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&text)
        .unwrap_or_else(|error| fail(&format!("{path}: not a JSON object: {error}")));
    let mut seen = BTreeSet::new();
    for id in line_ids(&text) {
        if !seen.insert(id) {
            fail(&format!("{path}: id `{id}` is defined twice"));
        }
    }
    let mut entries = Catalog::new();
    for (id, value) in object {
        let Some(text) = value.as_str() else {
            fail(&format!("{path}: id `{id}`: the text is not a string"));
        };
        if !is_id(&id) {
            fail(&format!(
                "{path}: id `{id}` breaks the grammar `area.words_in_snake_case`"
            ));
        }
        if text.is_empty() {
            fail(&format!("{path}: id `{id}`: the text is empty"));
        }
        entries.push((id, text.to_owned()));
    }
    entries.sort();
    if canonical(&entries) != text {
        fail(&format!(
            "{path}: not in canonical form (UTF-8, LF, one-space indent, ids sorted, final \
             newline); first difference at line {}",
            first_difference(&canonical(&entries), &text)
        ));
    }
    entries
}

/// The ids of a canonical catalog's entry lines (` "id": …`), duplicates included.
fn line_ids(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter_map(|line| line.strip_prefix(" \""))
        .filter_map(|rest| rest.split_once("\": ").map(|(id, _)| id))
}

/// `[a-z][a-z0-9_]*` segments, at least two, joined by dots.
fn is_id(id: &str) -> bool {
    let segments: Vec<&str> = id.split('.').collect();
    segments.len() >= 2
        && segments.iter().all(|segment| {
            segment.starts_with(|c: char| c.is_ascii_lowercase())
                && segment
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}

/// The catalog as it must be written.
fn canonical(entries: &Catalog) -> String {
    if entries.is_empty() {
        return "{}\n".to_owned();
    }
    let lines: Vec<String> = entries
        .iter()
        .map(|(id, text)| format!(" {}: {}", quoted(id), quoted(text)))
        .collect();
    format!("{{\n{}\n}}\n", lines.join(",\n"))
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|error| fail(&format!("cannot quote: {error}")))
}

fn first_difference(expected: &str, found: &str) -> usize {
    let mut lines = expected.split('\n').zip(found.split('\n'));
    lines.position(|(a, b)| a != b).map_or_else(
        || expected.split('\n').count().min(found.split('\n').count()),
        |index| index + 1,
    )
}

/// The `{0}`, `{1}`… placeholders of a text.
fn placeholders(text: &str) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let tail = &rest[open..];
        match tail.find('}') {
            Some(close) if close > 1 && tail[1..close].chars().all(|c| c.is_ascii_digit()) => {
                found.insert(&tail[..=close]);
                rest = &tail[close + 1..];
            }
            _ => rest = &tail[1..],
        }
    }
    found
}

/// The two catalogs hold the same ids, and each id the same placeholders.
fn compare(en: &Catalog, pt_br: &Catalog) {
    let en_ids: BTreeSet<&str> = en.iter().map(|(id, _)| id.as_str()).collect();
    let pt_ids: BTreeSet<&str> = pt_br.iter().map(|(id, _)| id.as_str()).collect();
    if let Some(id) = en_ids.difference(&pt_ids).next() {
        fail(&format!("{PT_BR}: id `{id}` is missing (it is in {EN})"));
    }
    if let Some(id) = pt_ids.difference(&en_ids).next() {
        fail(&format!("{EN}: id `{id}` is missing (it is in {PT_BR})"));
    }
    for ((id, english), (_, portuguese)) in en.iter().zip(pt_br) {
        if placeholders(english) != placeholders(portuguese) {
            fail(&format!(
                "{PT_BR}: id `{id}`: placeholders {:?} differ from {EN} {:?}",
                placeholders(portuguese),
                placeholders(english)
            ));
        }
    }
}

/// `bars.archive_title` → `BarsArchiveTitle`.
fn variant(id: &str) -> String {
    id.split(['.', '_'])
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect()
}

fn generate(en: &Catalog, pt_br: &Catalog) -> String {
    let mut variants = BTreeSet::new();
    for (id, _) in en {
        if !variants.insert(variant(id)) {
            fail(&format!(
                "{EN}: id `{id}` gives the variant `{}` of an earlier id",
                variant(id)
            ));
        }
    }
    let count = en.len();
    let mut out = String::new();
    out.push_str("/// A message of the interface: one variant per id of the catalogs.\n");
    out.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]\n");
    out.push_str("pub enum Msg {\n");
    for (id, text) in en {
        let _ = writeln!(out, "    #[doc = {:?}]", format!("`{id}`: {text}"));
        let _ = writeln!(out, "    {},", variant(id));
    }
    out.push_str("}\n\nimpl Msg {\n    /// Every message, in id order.\n");
    let _ = writeln!(out, "    pub const ALL: [Msg; {count}] = [");
    for (id, _) in en {
        let _ = writeln!(out, "        Msg::{},", variant(id));
    }
    out.push_str("    ];\n}\n\n");
    table(
        &mut out,
        "IDS",
        "The ids, sorted.",
        en.iter().map(|(id, _)| id),
    );
    table(
        &mut out,
        "EN",
        "English texts by message.",
        en.iter().map(|(_, t)| t),
    );
    table(
        &mut out,
        "PT_BR",
        "pt-BR texts by message.",
        pt_br.iter().map(|(_, t)| t),
    );
    out
}

fn table<'a>(out: &mut String, name: &str, doc: &str, texts: impl Iterator<Item = &'a String>) {
    let texts: Vec<&String> = texts.collect();
    let _ = writeln!(out, "/// {doc}");
    let _ = writeln!(out, "pub(crate) static {name}: [&str; {}] = [", texts.len());
    for text in texts {
        let _ = writeln!(out, "    {text:?},");
    }
    out.push_str("];\n\n");
}
