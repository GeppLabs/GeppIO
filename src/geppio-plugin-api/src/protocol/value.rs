//! [`Json`]: a value of a plugin, data the host never interprets.

use alloc::string::String;

use geppio_format::{FormatError, Plain};
use serde::{Serialize, Serializer};
use serde_json::Value;

use crate::error::GrammarProblem;
use crate::limits;

/// A value a plugin sends or receives: any JSON within [`limits::VALUE_DEPTH`] levels, its
/// numbers finite, held as a [`Plain`]. The host re-encodes it before it reaches another
/// instance: compact, object members in the bytes' order of their keys, so the order of an
/// object's members does not cross the boundary; numbers keep their value. A key that names
/// something elsewhere (`caller`, `__proto__`, the JSON library's raw-value marker) is data.
#[derive(Clone, Debug, PartialEq)]
pub struct Json {
    plain: Plain,
    encoded: usize,
}

impl Json {
    /// `value` once it is within the depth of a plugin value.
    ///
    /// For values the host holds: built by itself, or by the strict reader
    /// ([`geppio_format::parse_with`], a record's field). Never for a value the JSON library's
    /// own parser built from text received (see [`Plain::from_host_value`]); a frame of an
    /// instance is read only by [`Channel::receive`](super::Channel::receive).
    pub fn from_host_value(value: Value) -> Result<Json, GrammarProblem> {
        let plain = Plain::from_host_value(value).map_err(|error| match error {
            FormatError::TooDeep => GrammarProblem::TooDeep,
            _ => GrammarProblem::Form,
        })?;
        Json::from_plain(plain)
    }

    /// A value a record held, once it is within the depth of a plugin value.
    pub fn from_plain(plain: Plain) -> Result<Json, GrammarProblem> {
        if depth(plain.value()) > limits::VALUE_DEPTH {
            return Err(GrammarProblem::TooDeep);
        }
        let encoded = plain.to_json().len();
        Ok(Json { plain, encoded })
    }

    /// `null`.
    pub fn null() -> Json {
        Json {
            plain: Plain::null(),
            encoded: 4,
        }
    }

    /// The value.
    pub fn value(&self) -> &Value {
        self.plain.value()
    }

    /// The value as a record holds it.
    pub fn plain(&self) -> &Plain {
        &self.plain
    }

    /// The length of [`Json::encode`], in bytes.
    pub fn encoded_len(&self) -> usize {
        self.encoded
    }

    /// The host's encoding: compact, object members sorted by their keys' bytes.
    pub fn encode(&self) -> String {
        self.plain.to_json()
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.plain.serialize(serializer)
    }
}

/// The levels of arrays and objects in `value`: a scalar has none, `[]` one.
pub(crate) fn depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(depth).max().unwrap_or(0),
        Value::Object(object) => 1 + object.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}
