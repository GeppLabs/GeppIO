//! The values the checks hand out: a [`Document`] passed the syntax step, a [`FileDocument`]
//! the envelope step of a strict format too. Only this crate builds them and nothing changes
//! them afterwards, so holding one proves the checks ran on exactly what it holds.

use serde_json::Value;

use crate::Format;

/// A JSON text that passed [`parse_with`](crate::parse_with): within its limits of size, depth
/// and values, no object repeating a key. Read-only: no constructor outside this crate and no
/// mutable access.
///
/// A document cannot be built or changed elsewhere:
///
/// ```compile_fail
/// let document = geppio_format::Document { value: serde_json::Value::Null };
/// ```
///
/// ```compile_fail
/// let limits = geppio_format::ShapeLimits::file(64);
/// let mut document = geppio_format::parse_with("{}", limits).unwrap();
/// *document.value_mut() = serde_json::json!({"forged": true});
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    value: Value,
}

impl Document {
    pub(crate) fn new(value: Value) -> Document {
        Document { value }
    }

    /// The value read.
    pub fn value(&self) -> &Value {
        &self.value
    }
}

/// A document that also passed the envelope of a strict [`Format`]
/// ([`read_value`](crate::read_value)): within the format's size, a JSON object whose `kind`
/// and `version` are the format's. The only value [`read_record`](crate::read_record) reads a
/// record from.
///
/// A record is read from one:
///
/// ```
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Record { kind: String, version: u32 }
/// let format = geppio_format::Format { kind: "a", version: 1, max_bytes: 64 };
/// let file = geppio_format::read_value(r#"{"kind":"a","version":1}"#, &format).unwrap();
/// let record: Record = geppio_format::read_record(&file).unwrap();
/// assert_eq!(record.kind, "a");
/// ```
///
/// A bare document, whose envelope was never checked, is not one:
///
/// ```compile_fail
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct Record { kind: String, version: u32 }
/// let limits = geppio_format::ShapeLimits::file(64);
/// let document = geppio_format::parse_with(r#"{"kind":"a","version":1}"#, limits).unwrap();
/// let record: Record = geppio_format::read_record(&document).unwrap();
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct FileDocument {
    document: Document,
    format: Format,
}

impl FileDocument {
    pub(crate) fn new(document: Document, format: Format) -> FileDocument {
        FileDocument { document, format }
    }

    /// The value read.
    pub fn value(&self) -> &Value {
        self.document.value()
    }

    /// The format whose envelope it has.
    pub fn format(&self) -> &Format {
        &self.format
    }
}
