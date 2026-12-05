//! The JSON values of the case and golden files: `serde_json`'s values, with the helpers the
//! areas share. Numbers compare by value: a case's `1` and a model's `1.0` are the same number.

pub use serde_json::Value as Json;

/// An object's members.
pub type JsonObject = serde_json::Map<String, Json>;

/// Reads a JSON text.
pub fn parse(text: &str) -> Result<Json, serde_json::Error> {
    serde_json::from_str(text)
}

/// A JSON string literal of `text`.
pub fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

/// What the areas read and write on values.
pub trait JsonExt {
    /// The compact JSON text.
    fn stringify(&self) -> String;
}

impl JsonExt for Json {
    fn stringify(&self) -> String {
        self.to_string()
    }
}

/// Building objects member by member.
pub trait ObjectExt {
    /// The object with `key` set to `value`.
    fn with(self, key: &str, value: Json) -> Self;
    /// Whether `key` is a member.
    fn has(&self, key: &str) -> bool;
}

impl ObjectExt for JsonObject {
    fn with(mut self, key: &str, value: Json) -> Self {
        self.insert(key.to_owned(), value);
        self
    }
    fn has(&self, key: &str) -> bool {
        self.contains_key(key)
    }
}

/// Two values are the same: numbers by value, objects member by member, arrays item by item.
pub fn same_value(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(x), Json::Number(y)) => x.as_f64() == y.as_f64(),
        (Json::Array(x), Json::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same_value(x, y))
        }
        (Json::Object(x), Json::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| same_value(v, w)))
        }
        _ => a == b,
    }
}

/// A number as the layout writes it: a whole value below 2^53 without a fraction, any other
/// as `serde_json` writes it.
pub fn number_text(n: &serde_json::Number) -> String {
    match n.as_f64() {
        Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 => {
            format!("{}", f as i64)
        }
        _ => n.to_string(),
    }
}
