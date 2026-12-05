//! What every area shares: the case and golden files, readers of case values and the texts
//! the recorded results hold (the pt-BR interface's).

pub mod golden;
pub mod layout;
pub mod model;

pub use golden::{Case, Cases, EXACT, GEOMETRY, Golden, Rules};

use geppio_core::json::{Json, JsonObject};
use geppio_i18n::{Locale, Msg, Text, TextArg};

pub fn get<'a>(v: &'a Json, key: &str) -> &'a Json {
    v.get(key)
        .unwrap_or_else(|| panic!("missing {key} in {}", short(v)))
}
pub fn num(v: &Json, key: &str) -> f64 {
    get(v, key)
        .as_f64()
        .unwrap_or_else(|| panic!("{key} is not a number"))
}
pub fn text<'a>(v: &'a Json, key: &str) -> &'a str {
    get(v, key)
        .as_str()
        .unwrap_or_else(|| panic!("{key} is not a string"))
}
pub fn array<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    get(v, key)
        .as_array()
        .unwrap_or_else(|| panic!("{key} is not an array"))
}
/// A boolean that is `false` when absent.
pub fn flag(v: &Json, key: &str) -> bool {
    v.get(key).and_then(Json::as_bool).unwrap_or(false)
}
pub fn optional<'a>(v: &'a Json, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Json::as_str)
}
pub fn strings(v: &Json) -> Vec<String> {
    v.as_array()
        .expect("strings")
        .iter()
        .map(|s| s.as_str().expect("string").to_owned())
        .collect()
}
pub fn short(v: &Json) -> String {
    v.stringify().chars().take(200).collect()
}

/// A message's pt-BR text: the recorded results hold what the pt-BR interface shows.
pub fn pt(msg: Msg) -> &'static str {
    geppio_i18n::text(Locale::PtBr, msg)
}
/// A text of the model as the pt-BR interface shows it.
pub fn pt_text(text: &Text) -> String {
    text.render(Locale::PtBr)
}
/// A message or plain value as the pt-BR interface shows it.
pub fn pt_arg(arg: &TextArg) -> String {
    arg.render(Locale::PtBr)
}

/// A JSON number of a count, an index or an id.
pub fn count(n: impl TryInto<i64> + Copy + std::fmt::Debug) -> Json {
    let n: i64 = n.try_into().unwrap_or_else(|_| panic!("count {n:?}"));
    Json::Number(n as f64)
}
/// A string or `null`.
pub fn nullable(value: Option<&str>) -> Json {
    value.map_or(Json::Null, Json::from)
}
/// An object from its members, in order.
pub fn object<const N: usize>(members: [(&str, Json); N]) -> Json {
    let mut object = JsonObject::new();
    for (key, value) in members {
        object.insert(key, value);
    }
    Json::Object(object)
}
/// `object` plus a member when `value` is `Some`.
pub fn with_some(mut value: Json, key: &str, member: Option<Json>) -> Json {
    if let (Json::Object(object), Some(member)) = (&mut value, member) {
        object.insert(key, member);
    }
    value
}
/// The FNV-1a (32-bit) digest over UTF-16 code units the recorded results use for long texts.
pub fn fnv1a(text: &str) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for unit in text.encode_utf16() {
        hash ^= u32::from(unit);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}
