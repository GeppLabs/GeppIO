//! [`Plain`]: any JSON a record holds, read by the checked walk and written canonically.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::shape::{ShapeLimits, walk};
use crate::{FormatError, MAX_DEPTH, malformed};

/// The limits a plain value is read within: [`MAX_DEPTH`] levels; its size is the size of
/// whatever holds it.
const PLAIN: ShapeLimits = ShapeLimits {
    bytes: usize::MAX,
    depth: MAX_DEPTH,
    values: usize::MAX,
};

/// Any JSON value, as a record holds it: a scope, a payload, a plugin's stored data. It is
/// read by the same walk as a whole document (keys compared after their escapes are decoded,
/// no key with a meaning of its own, at most [`MAX_DEPTH`] levels), never by the JSON
/// library's own value deserializer, and written canonically: compact, object members sorted
/// by the bytes of their keys, whatever order they were read in.
///
/// Its value can be read, not changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Plain(Value);

impl Plain {
    /// `null`.
    pub fn null() -> Plain {
        Plain(Value::Null)
    }

    /// A value the host built itself, once the walk accepts it (at most [`MAX_DEPTH`] levels).
    ///
    /// For values the host made, never for text it received: a value the JSON library's own
    /// parser built may already have read the library's raw-value marker as JSON. Text from
    /// outside is read with [`parse_with`](crate::parse_with) or as a record field, whose
    /// `Deserialize` is the walk itself.
    pub fn from_host_value(value: Value) -> Result<Plain, FormatError> {
        walk(value, PLAIN)
            .map(Plain)
            .map_err(|(error, found)| found.unwrap_or_else(|| malformed(&error)))
    }

    /// The value.
    pub fn value(&self) -> &Value {
        &self.0
    }

    /// The canonical text: compact, object members sorted by their keys' bytes.
    pub fn to_json(&self) -> String {
        // Writing a value of the library's own type cannot fail: its numbers are finite.
        serde_json::to_string(self).unwrap_or_default()
    }
}

impl<'de> Deserialize<'de> for Plain {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Plain, D::Error> {
        walk(deserializer, PLAIN)
            .map(Plain)
            .map_err(|(error, _)| error)
    }
}

impl Serialize for Plain {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Canonical(&self.0).serialize(serializer)
    }
}

impl fmt::Display for Plain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_json())
    }
}

/// A value written with object members in the byte order of their keys.
struct Canonical<'a>(&'a Value);

impl Serialize for Canonical<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Value::Null => serializer.serialize_unit(),
            Value::Bool(value) => serializer.serialize_bool(*value),
            Value::Number(number) => number.serialize(serializer),
            Value::String(text) => serializer.serialize_str(text),
            Value::Array(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(&Canonical(item))?;
                }
                seq.end()
            }
            Value::Object(object) => {
                let mut members: Vec<(&String, &Value)> = object.iter().collect();
                members.sort_by(|a, b| a.0.cmp(b.0));
                let mut map = serializer.serialize_map(Some(members.len()))?;
                for (key, value) in members {
                    map.serialize_entry(key, &Canonical(value))?;
                }
                map.end()
            }
        }
    }
}
