//! The rules every stored or exchanged JSON file follows (`docs/architecture/data.md`), in
//! one implementation shared by the model's stored formats and the plugin contract.
//!
//! A file is one JSON object in UTF-8 with the fields `kind`, the name of its format, and
//! `version`, the integer version of that format (a writer puts them first). A reader checks,
//! in order:
//!
//! 1. the size, against the format's limit ([`FormatError::TooLarge`]);
//! 2. the syntax, that no object repeats a key ([`FormatError::DuplicateKey`]; keys are
//!    compared after their escapes are decoded) and that containers nest at most
//!    [`MAX_DEPTH`] levels ([`FormatError::TooDeep`]);
//! 3. the envelope: another `kind` is [`FormatError::WrongKind`], a `version` this build does
//!    not read (or none) is [`FormatError::UnsupportedVersion`];
//! 4. the typed record of that version: a missing, unknown or mistyped field is
//!    [`FormatError::Malformed`]; so is a value the record reads in another form than the one
//!    it writes (an array for an object, an object for a name): [`read`] writes the record
//!    back and refuses any difference from what it read.
//!
//! Each format then checks its own ranges and cross-field rules. A reader never changes the
//! file: the caller keeps a file it could not read and reports it.
//!
//! A writer serializes the typed record: fields in the order the record declares them, no
//! whitespace, so writing what was read gives the same bytes.
//!
//! Steps 2 and 3 are also available alone for documents that are not files: [`parse_with`]
//! reads any JSON text under [`ShapeLimits`] (a depth and a count of values, which the plugin
//! protocol's frames bound), and [`read_value`] then [`read_record`] split [`read`] for a
//! reader that checks something of its own between the envelope and the record.
//!
//! The value a reader works on is built by this crate's own walk of the text, the same walk
//! that checks the keys, the depth and the count, so what is checked is exactly what is read:
//! every key is an ordinary key (none is treated as a marker of the JSON library), and nothing
//! below the checked depth is ever parsed.
//!
//! Pure: no I/O, no clock, no randomness.

#![forbid(unsafe_code)]

mod shape;

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use shape::{ShapeLimits, check_shape, check_shape_with, parse_with};

/// The deepest nesting of arrays and objects a file may have. No valid file comes close: the
/// deepest format nests eight levels.
pub const MAX_DEPTH: usize = 64;

/// What a format is: its `kind`, the one `version` this build reads and writes, and its size
/// limit in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// The `kind` field.
    pub kind: &'static str,
    /// The `version` field.
    pub version: u32,
    /// The largest file read, in bytes.
    pub max_bytes: usize,
}

/// Why a file was not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    /// Larger than the format's limit.
    TooLarge,
    /// An object repeats a key.
    DuplicateKey,
    /// Arrays and objects nest deeper than the limit ([`MAX_DEPTH`] for a file).
    TooDeep,
    /// More values than the limit (never for a file: [`ShapeLimits::STORED`] counts none).
    TooManyValues,
    /// Not a file of this format (`kind` is another or missing).
    WrongKind,
    /// A version of the format this build does not read, or no version.
    UnsupportedVersion,
    /// Not JSON, or not the record of its version; holds the parser's description.
    Malformed(String),
}

impl FormatError {
    /// A fixed description (diagnostics only; the interface names the file instead).
    pub fn message(&self) -> &'static str {
        match self {
            FormatError::TooLarge => "File too large",
            FormatError::DuplicateKey => "Duplicate key",
            FormatError::TooDeep => "Nested too deeply",
            FormatError::TooManyValues => "Too many values",
            FormatError::WrongKind => "Another kind of file",
            FormatError::UnsupportedVersion => "Unsupported version",
            FormatError::Malformed(_) => "Malformed file",
        }
    }
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FormatError::Malformed(detail) => write!(f, "Malformed file: {detail}"),
            other => f.write_str(other.message()),
        }
    }
}

impl std::error::Error for FormatError {}

fn malformed(error: serde_json::Error) -> FormatError {
    FormatError::Malformed(error.to_string())
}

/// Steps 1 to 3: the size, the syntax, a JSON object and the envelope. The value read, for
/// [`read_record`] or a reader's own checks before it.
pub fn read_value(text: &str, format: &Format) -> Result<Value, FormatError> {
    if text.len() > format.max_bytes {
        return Err(FormatError::TooLarge);
    }
    let value = parse_with(text, ShapeLimits::STORED)?;
    let Value::Object(object) = &value else {
        return Err(FormatError::Malformed("not a JSON object".to_owned()));
    };
    if object.get("kind").and_then(Value::as_str) != Some(format.kind) {
        return Err(FormatError::WrongKind);
    }
    if object.get("version").and_then(Value::as_u64) != Some(u64::from(format.version)) {
        return Err(FormatError::UnsupportedVersion);
    }
    Ok(value)
}

/// Step 4: the typed record `T` of a value [`read_value`] returned. The record written back
/// must be what was read: a value in another form than the record's own is refused.
pub fn read_record<T: DeserializeOwned + Serialize>(value: &Value) -> Result<T, FormatError> {
    let record = T::deserialize(value).map_err(malformed)?;
    let written = serde_json::to_value(&record).map_err(malformed)?;
    if !same(value, &written) {
        return Err(FormatError::Malformed(
            "a value is not in the form of its version".to_owned(),
        ));
    }
    Ok(record)
}

/// Two values are the same: numbers by value (an integer and the same float are equal),
/// objects member by member whatever their order, arrays item by item.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_u64(), y.as_u64()) {
            (Some(x), Some(y)) => x == y,
            _ => match (x.as_i64(), y.as_i64()) {
                (Some(x), Some(y)) => x == y,
                _ => x.as_f64() == y.as_f64(),
            },
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// Reads `text` as the current version of `format` into its typed record `T` (which holds
/// `kind` and `version`), checking in the order the crate describes: [`read_value`], then
/// [`read_record`].
pub fn read<T: DeserializeOwned + Serialize>(
    text: &str,
    format: &Format,
) -> Result<T, FormatError> {
    read_record(&read_value(text, format)?)
}

/// [`read`] for a lenient format: the same steps up to the envelope, then the record takes
/// what it knows (fields it does not know are ignored, missing ones take their defaults).
pub fn read_lenient<T: DeserializeOwned>(text: &str, format: &Format) -> Result<T, FormatError> {
    let value = read_value(text, format)?;
    T::deserialize(&value).map_err(malformed)
}

/// The bytes of a typed record: its fields in declaration order, no whitespace. The records
/// have string keys only, so this fails only if a record's own serialization does.
pub fn write<T: Serialize>(record: &T) -> Result<String, FormatError> {
    serde_json::to_string(record).map_err(|e| FormatError::Malformed(e.to_string()))
}

/// A field that must be present and may be `null`:
/// `#[serde(deserialize_with = "geppio_format::nullable")]` on an `Option` (a plain `Option`
/// field would also accept a missing one). The model names it `stored::nullable`.
pub fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// A field that may be missing but is never `null`:
/// `#[serde(default, deserialize_with = "geppio_format::present", skip_serializing_if = "Option::is_none")]`.
/// The model names it `stored::present`.
pub fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests;
