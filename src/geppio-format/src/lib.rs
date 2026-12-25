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
//!    [`MAX_DEPTH`] levels ([`FormatError::TooDeep`]); and, for a format whose reader gives a
//!    limit ([`read_value_within`]), the number of values ([`FormatError::TooManyValues`]);
//! 3. the envelope: another `kind` is [`FormatError::WrongKind`], a `version` this build does
//!    not read (or none) is [`FormatError::UnsupportedVersion`];
//! 4. the typed record of that version: a missing, unknown or mistyped field is
//!    [`FormatError::Malformed`]; so is a value the record reads in another form than the one
//!    it writes (an array for an object, an object for a name): [`read_record`] writes the
//!    record back and refuses any difference from what it read.
//!
//! Each format then checks its own ranges and cross-field rules. A reader never changes the
//! file: the caller keeps a file it could not read and reports it. A [`Format`] is read
//! strictly ([`read`]); a [`LenientFormat`] takes what its record knows ([`read_lenient`]):
//! the kind of reading belongs to the format's definition, so a strict format cannot be read
//! leniently by mistake.
//!
//! The forms that texts of more than one format have are here too ([`lower_hex`], [`uuid_v4`]).
//!
//! A writer serializes the typed record: fields in the order the record declares them, no
//! whitespace, so writing what was read gives the same bytes ([`write`]).
//!
//! Steps 1 and 2 are also available alone for documents that are not files: [`parse_with`]
//! reads any JSON text under [`ShapeLimits`] (a size, a depth and a count of values, which the
//! plugin protocol's frames bound) into a [`Document`]; [`read_value`] adds step 3 and gives a
//! [`FileDocument`], the only thing [`read_record`] reads a record from. Neither can be built
//! or changed outside this crate, so a record is only ever read from a value that passed the
//! checks, as it passed them.
//!
//! The value a reader works on is built by this crate's own walk of the text, the same walk
//! that checks the size, the keys, the depth and the count, so what is checked is exactly what
//! is read: every key is an ordinary key (none is treated as a marker of the JSON library),
//! and nothing below the checked depth is ever parsed. A record never holds a value type of
//! the JSON library (`Value`, `Map`, `Number` or a raw value): the library's own `Value`
//! deserializer reads its private raw-value marker as JSON text to parse again, without the
//! duplicate-key check. A record that needs any JSON holds a [`Plain`], read by the same walk
//! and written canonically; `xtask check policy` refuses the library's value types in record
//! types.
//!
//! Pure and deterministic: no I/O and no clock (outside its tests the crate does not link
//! `std` at all, only `core` and `alloc`), and nothing it returns depends on randomness. The
//! JSON library's object map is ordered by key, or, when another crate of the build turns on
//! the library's `preserve_order`, ordered by insertion with a hasher the standard library
//! seeds at random for each process against crafted keys; iteration then follows insertion,
//! never the hashes, and a lookup finds the same member whatever the seed. What this crate
//! writes never depends on that order: a [`Plain`] writes object members sorted by their
//! bytes, a record writes its fields in declaration order.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod document;
mod forms;
mod plain;
mod shape;
mod write;

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::{String, ToString};
use core::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use document::{Document, FileDocument};
pub use forms::{lower_hex, uuid_v4};
pub use plain::Plain;
pub use shape::{ShapeLimits, check_shape_with, parse_with};
pub use write::write;

/// The deepest nesting of arrays and objects a file may have. No valid file comes close: the
/// deepest format nests eight levels.
pub const MAX_DEPTH: usize = 64;

/// The longest description a [`FormatError::Malformed`] keeps, in bytes, before `...`.
pub const DETAIL_BYTES: usize = 160;

/// A format read strictly: its `kind`, the one `version` this build reads and writes, and its
/// size limit in bytes. Read with [`read`] (or [`read_value`] then [`read_record`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// The `kind` field.
    pub kind: &'static str,
    /// The `version` field.
    pub version: u32,
    /// The largest file read, in bytes.
    pub max_bytes: usize,
}

/// A format read leniently, within its version: fields its record does not know are ignored
/// and missing ones take their defaults. Read only with [`read_lenient`], which takes no
/// strict [`Format`]:
///
/// ```
/// #[derive(serde::Deserialize)]
/// struct Loose { #[serde(default)] zoom: u32 }
/// let format = geppio_format::LenientFormat { kind: "a", version: 1, max_bytes: 64 };
/// let text = r#"{"kind":"a","version":1,"later":true}"#;
/// let loose: Loose = geppio_format::read_lenient(text, &format).unwrap();
/// assert_eq!(loose.zoom, 0);
/// ```
///
/// ```compile_fail
/// #[derive(serde::Deserialize)]
/// struct Loose { #[serde(default)] zoom: u32 }
/// let strict = geppio_format::Format { kind: "a", version: 1, max_bytes: 64 };
/// let text = r#"{"kind":"a","version":1,"later":true}"#;
/// let loose: Loose = geppio_format::read_lenient(text, &strict).unwrap();
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LenientFormat {
    /// The `kind` field.
    pub kind: &'static str,
    /// The `version` field.
    pub version: u32,
    /// The largest file read, in bytes.
    pub max_bytes: usize,
}

/// Why a file was not read, or a record not written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    /// Larger than the limit.
    TooLarge,
    /// An object repeats a key.
    DuplicateKey,
    /// Arrays and objects nest deeper than the limit ([`MAX_DEPTH`] for a file).
    TooDeep,
    /// More values than the limit, which a file has only when its reader gives one
    /// ([`read_value_within`]).
    TooManyValues,
    /// Not a file of this format (`kind` is another or missing).
    WrongKind,
    /// A version of the format this build does not read, or no version.
    UnsupportedVersion,
    /// A record to write holds a number that is not finite, which JSON cannot hold.
    NotFinite,
    /// Not JSON, or not the record of its version. Holds the parser's description, which can
    /// quote the input (an unknown field's name, a string of the wrong type): it is cut to
    /// [`DETAIL_BYTES`] and every character outside printable ASCII is escaped, so it carries
    /// no control, direction or invisible character. A diagnostic only, never shown as text.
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
            FormatError::NotFinite => "Number not finite",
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

impl core::error::Error for FormatError {}

/// A description as [`FormatError::Malformed`] keeps it: printable ASCII as it is, any other
/// character as `\u{…}`, at most [`DETAIL_BYTES`] bytes and then `...`.
pub(crate) fn detail(message: &str) -> String {
    let mut out = String::new();
    for character in message.chars() {
        let piece = if (' '..='~').contains(&character) {
            character.to_string()
        } else {
            format!("{}u{{{:x}}}", '\\', u32::from(character))
        };
        if out.len() + piece.len() > DETAIL_BYTES {
            out.push_str("...");
            break;
        }
        out.push_str(&piece);
    }
    out
}

pub(crate) fn malformed(error: &impl fmt::Display) -> FormatError {
    FormatError::Malformed(detail(&error.to_string()))
}

/// Step 3 on a parsed document: a JSON object whose `kind` and `version` are the format's.
fn envelope(document: &Document, kind: &str, version: u32) -> Result<(), FormatError> {
    let Value::Object(object) = document.value() else {
        return Err(FormatError::Malformed("not a JSON object".to_owned()));
    };
    if object.get("kind").and_then(Value::as_str) != Some(kind) {
        return Err(FormatError::WrongKind);
    }
    if object.get("version").and_then(Value::as_u64) != Some(u64::from(version)) {
        return Err(FormatError::UnsupportedVersion);
    }
    Ok(())
}

/// Steps 1 to 3: the size, the syntax, a JSON object and the envelope of a strict format. The
/// document read, for [`read_record`] or a reader's own checks before it.
pub fn read_value(text: &str, format: &Format) -> Result<FileDocument, FormatError> {
    read_value_within(text, format, usize::MAX)
}

/// [`read_value`] of a file that holds at most `values` values, counted as [`ShapeLimits`] counts
/// them. For a format whose valid files hold few values for their size, so that one made of
/// nothing but values is refused before all of them are built.
pub fn read_value_within(
    text: &str,
    format: &Format,
    values: usize,
) -> Result<FileDocument, FormatError> {
    let limits = ShapeLimits {
        values,
        ..ShapeLimits::file(format.max_bytes)
    };
    let document = parse_with(text, limits)?;
    envelope(&document, format.kind, format.version)?;
    Ok(FileDocument::new(document, *format))
}

/// Step 4: the typed record `T` of a document [`read_value`] returned. The record written
/// back must be what was read: a value in another form than the record's own is refused.
///
/// `T` holds no value type of the JSON library (`Value`, `Map`, `Number`, a raw value): a
/// field that holds any JSON is a [`Plain`].
pub fn read_record<T: DeserializeOwned + Serialize>(file: &FileDocument) -> Result<T, FormatError> {
    let value = file.value();
    let record = T::deserialize(value).map_err(|e| malformed(&e))?;
    let written = serde_json::to_value(&record).map_err(|e| malformed(&e))?;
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

/// Reads `text` as the current version of the strict `format` into its typed record `T`
/// (which holds `kind` and `version`): [`read_value`], then [`read_record`].
pub fn read<T: DeserializeOwned + Serialize>(
    text: &str,
    format: &Format,
) -> Result<T, FormatError> {
    read_record(&read_value(text, format)?)
}

/// Reads `text` as the current version of the lenient `format`: the same steps up to the
/// envelope, then the record takes what it knows (fields it does not know are ignored, missing
/// ones take their defaults). There is no read-back, so `T` must hold no value type of the
/// JSON library (`Value`, `Map`, `Number`, a raw value), which would read the library's
/// marker again: a field that holds any JSON is a [`Plain`].
pub fn read_lenient<T: DeserializeOwned>(
    text: &str,
    format: &LenientFormat,
) -> Result<T, FormatError> {
    let document = parse_with(text, ShapeLimits::file(format.max_bytes))?;
    envelope(&document, format.kind, format.version)?;
    T::deserialize(document.value()).map_err(|e| malformed(&e))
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
/// The model names it `stored::present`. On a [`Plain`] field, `null` is a value like any
/// other: the field's own check refuses it.
pub fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests;
