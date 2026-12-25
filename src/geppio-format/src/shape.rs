//! The syntax step: one walk of a JSON text that checks it and builds its value.
//!
//! The size comes first, before any byte is parsed. Then every object's keys must be distinct
//! after their escapes are decoded, containers nest at most the limit's depth and the document
//! holds at most the limit's count of values. The walk refuses at the first breach, before it
//! descends any further, so the depth limit bounds the recursion of the walk itself.
//!
//! The value is built here, not by the JSON library's own `Value` deserializer: that one gives
//! a meaning to some keys (an object whose first key is the library's private raw-value marker
//! is read as the JSON text in its string), so the value it built could differ from the text
//! this walk checked, holding repeated keys or nesting the walk never saw. Here every key is an
//! ordinary key and every string an ordinary string.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;
use core::fmt;

use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

use crate::document::Document;
use crate::{FormatError, MAX_DEPTH, malformed};

/// How large, how deep and how full a document may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeLimits {
    /// The most bytes of text, checked before anything else.
    pub bytes: usize,
    /// The deepest nesting of arrays and objects: `[]` nests one level, `[[]]` two. Above 127
    /// the JSON parser's own limit refuses first, as [`FormatError::Malformed`].
    pub depth: usize,
    /// The most values a document may hold: every scalar, array and object counts, the
    /// document itself included; keys do not.
    pub values: usize,
}

impl ShapeLimits {
    /// The limits of a stored or exchanged file of at most `max_bytes`: [`MAX_DEPTH`] levels,
    /// values bounded by the size alone, unless its reader bounds them too
    /// ([`read_value_within`](crate::read_value_within)).
    pub const fn file(max_bytes: usize) -> ShapeLimits {
        ShapeLimits {
            bytes: max_bytes,
            depth: MAX_DEPTH,
            values: usize::MAX,
        }
    }
}

/// What the walk found: the values counted so far and the reason of a refusal, which the
/// parser's error then carries out of the walk.
struct State {
    limits: ShapeLimits,
    values: Cell<usize>,
    found: Cell<Option<FormatError>>,
}

/// One position of the walk: its depth and the shared state.
#[derive(Clone, Copy)]
struct Walk<'a> {
    depth: usize,
    state: &'a State,
}

impl<'a> Walk<'a> {
    fn refuse<E: serde::de::Error>(self, reason: FormatError) -> E {
        let error = E::custom(reason.message());
        self.state.found.set(Some(reason));
        error
    }

    /// Counts one more value.
    fn count<E: serde::de::Error>(self) -> Result<(), E> {
        let values = self.state.values.get().saturating_add(1);
        if values > self.state.limits.values {
            return Err(self.refuse(FormatError::TooManyValues));
        }
        self.state.values.set(values);
        Ok(())
    }

    /// Counts a container and goes one level into it.
    fn enter<E: serde::de::Error>(self) -> Result<Walk<'a>, E> {
        if self.depth >= self.state.limits.depth {
            return Err(self.refuse(FormatError::TooDeep));
        }
        self.count()?;
        Ok(Walk {
            depth: self.depth + 1,
            state: self.state,
        })
    }

    /// Counts a scalar and returns it.
    fn scalar<E: serde::de::Error>(self, value: Value) -> Result<Value, E> {
        self.count()?;
        Ok(value)
    }
}

impl<'de> DeserializeSeed<'de> for Walk<'_> {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Walk<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Value, E> {
        self.scalar(Value::Bool(value))
    }
    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Value, E> {
        self.scalar(Value::Number(value.into()))
    }
    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Value, E> {
        self.scalar(Value::Number(value.into()))
    }
    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Value, E> {
        // The parser refuses a number out of range before it comes here; a value that is not
        // finite is refused all the same rather than turned into anything else.
        let number = Number::from_f64(value).ok_or_else(|| E::custom("number out of range"))?;
        self.scalar(Value::Number(number))
    }
    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Value, E> {
        self.scalar(Value::String(value.to_owned()))
    }
    fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Value, E> {
        self.scalar(Value::String(value))
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<Value, E> {
        self.scalar(Value::Null)
    }
    fn visit_none<E: serde::de::Error>(self) -> Result<Value, E> {
        self.scalar(Value::Null)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let inner = self.enter()?;
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(inner)? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let inner = self.enter()?;
        let mut object = Map::new();
        // A key is read as a plain string, escapes decoded: no key has a meaning of its own.
        while let Some(key) = map.next_key::<String>()? {
            if object.contains_key(&key) {
                return Err(inner.refuse(FormatError::DuplicateKey));
            }
            let value = map.next_value_seed(inner)?;
            object.insert(key, value);
        }
        Ok(Value::Object(object))
    }
}

/// Walks whatever `deserializer` holds within `depth` and `values` (the size is the caller's).
/// The value, or the deserializer's error and the walk's own reason when it refused.
pub(crate) fn walk<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
    limits: ShapeLimits,
) -> Result<Value, (D::Error, Option<FormatError>)> {
    let state = State {
        limits,
        values: Cell::new(0),
        found: Cell::new(None),
    };
    let walk = Walk {
        depth: 0,
        state: &state,
    };
    walk.deserialize(deserializer)
        .map_err(|error| (error, state.found.take()))
}

/// Reads `text` as one JSON value within `limits`: at most `limits.bytes` bytes (checked
/// first), distinct keys in every object, at most `limits.depth` levels and `limits.values`
/// values, nothing after it but whitespace. The document read, built by the same walk that
/// checked it.
pub fn parse_with(text: &str, limits: ShapeLimits) -> Result<Document, FormatError> {
    if text.len() > limits.bytes {
        return Err(FormatError::TooLarge);
    }
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let value = walk(&mut deserializer, limits)
        .map_err(|(error, found)| found.unwrap_or_else(|| malformed(&error)))?;
    deserializer.end().map_err(|error| malformed(&error))?;
    Ok(Document::new(value))
}

/// Checks the syntax of `text` within `limits` ([`parse_with`]) without keeping the value.
pub fn check_shape_with(text: &str, limits: ShapeLimits) -> Result<(), FormatError> {
    parse_with(text, limits).map(drop)
}
