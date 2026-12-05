//! The rules every stored or exchanged file follows (`docs/architecture/data.md`).
//!
//! A file is one JSON object in UTF-8 with the fields `kind`, the name of its format, and
//! `version`, the integer version of that format (a writer puts them first). A reader checks,
//! in order:
//!
//! 1. the size, against the format's limit ([`FormatError::TooLarge`]);
//! 2. the syntax, that no object repeats a key ([`FormatError::DuplicateKey`]) and that
//!    containers nest at most [`MAX_DEPTH`] levels ([`FormatError::TooDeep`]);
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

use std::cell::Cell;
use std::collections::HashSet;
use std::fmt;

use serde::de::{DeserializeOwned, DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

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
    /// Arrays and objects nest deeper than [`MAX_DEPTH`].
    TooDeep,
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

/// Walks a document once without keeping it: every object's keys must be distinct and the
/// nesting stays within [`MAX_DEPTH`]. The reason of a refusal is left in `found`.
#[derive(Clone, Copy)]
struct Shape<'a> {
    depth: usize,
    found: &'a Cell<Option<FormatError>>,
}

impl<'a> Shape<'a> {
    fn enter<E: serde::de::Error>(self) -> Result<Shape<'a>, E> {
        if self.depth >= MAX_DEPTH {
            self.found.set(Some(FormatError::TooDeep));
            return Err(E::custom("nested too deeply"));
        }
        Ok(Shape {
            depth: self.depth + 1,
            found: self.found,
        })
    }
}

impl<'de> DeserializeSeed<'de> for Shape<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Shape<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let inner = self.enter()?;
        while seq.next_element_seed(inner)?.is_some() {}
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let inner = self.enter()?;
        let mut keys: HashSet<String> = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key) {
                self.found.set(Some(FormatError::DuplicateKey));
                return Err(A::Error::custom("duplicate key"));
            }
            map.next_value_seed(inner)?;
        }
        Ok(())
    }
}

/// Checks the syntax of `text`: one JSON value, distinct keys in every object and at most
/// [`MAX_DEPTH`] levels.
pub fn check_shape(text: &str) -> Result<(), FormatError> {
    let found = Cell::new(None);
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let shape = Shape {
        depth: 0,
        found: &found,
    };
    let checked = shape
        .deserialize(&mut deserializer)
        .and_then(|()| deserializer.end());
    match checked {
        Ok(()) => Ok(()),
        Err(error) => Err(found
            .take()
            .unwrap_or_else(|| FormatError::Malformed(error.to_string()))),
    }
}

/// The two fields every file holds; any others are read by the typed record.
#[derive(Deserialize)]
struct Envelope {
    kind: Option<serde_json::Value>,
    version: Option<serde_json::Value>,
}

fn malformed(error: serde_json::Error) -> FormatError {
    FormatError::Malformed(error.to_string())
}

/// Steps 1 to 3: the size, the syntax, a JSON object and the envelope. The value read.
fn envelope(text: &str, format: &Format) -> Result<serde_json::Value, FormatError> {
    if text.len() > format.max_bytes {
        return Err(FormatError::TooLarge);
    }
    check_shape(text)?;
    let value: serde_json::Value = serde_json::from_str(text).map_err(malformed)?;
    if !value.is_object() {
        return Err(FormatError::Malformed("not a JSON object".to_owned()));
    }
    let envelope = Envelope::deserialize(&value).map_err(malformed)?;
    if envelope.kind.as_ref().and_then(|k| k.as_str()) != Some(format.kind) {
        return Err(FormatError::WrongKind);
    }
    if envelope.version.as_ref().and_then(|v| v.as_u64()) != Some(u64::from(format.version)) {
        return Err(FormatError::UnsupportedVersion);
    }
    Ok(value)
}

/// Two values are the same: numbers by value (an integer and the same float are equal),
/// objects member by member whatever their order, arrays item by item.
fn same(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value;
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
/// `kind` and `version`), checking in the order the module describes. The record written back
/// must be what was read: a value in another form than the record's own is refused.
pub fn read<T: DeserializeOwned + Serialize>(
    text: &str,
    format: &Format,
) -> Result<T, FormatError> {
    let value = envelope(text, format)?;
    let record = T::deserialize(&value).map_err(malformed)?;
    let written = serde_json::to_value(&record).map_err(malformed)?;
    if !same(&value, &written) {
        return Err(FormatError::Malformed(
            "a value is not in the form of its version".to_owned(),
        ));
    }
    Ok(record)
}

/// [`read`] for a lenient format: the same steps up to the envelope, then the record takes
/// what it knows (fields it does not know are ignored, missing ones take their defaults).
pub fn read_lenient<T: DeserializeOwned>(text: &str, format: &Format) -> Result<T, FormatError> {
    let value = envelope(text, format)?;
    T::deserialize(&value).map_err(malformed)
}

/// The bytes of a typed record: its fields in declaration order, no whitespace. The records
/// have string keys only, so this fails only if a record's own serialization does.
pub fn write<T: Serialize>(record: &T) -> Result<String, FormatError> {
    serde_json::to_string(record).map_err(|e| FormatError::Malformed(e.to_string()))
}

/// A field that must be present and may be `null`:
/// `#[serde(deserialize_with = "stored::nullable")]` on an `Option` (a plain `Option` field
/// would also accept a missing one).
pub fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// A field that may be missing but is never `null`:
/// `#[serde(default, deserialize_with = "stored::present", skip_serializing_if = "Option::is_none")]`.
pub fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests;
