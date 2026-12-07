//! The syntax step: one walk of a JSON text that checks it and builds its value.
//!
//! Every object's keys must be distinct after their escapes are decoded, containers nest at
//! most the limit's depth and the document holds at most the limit's count of values. The
//! walk refuses at the first breach, before it descends any further, so the depth limit bounds
//! the recursion of the walk itself.
//!
//! The value is built here, not by the JSON library's own `Value` deserializer: that one gives
//! a meaning to some keys (an object whose first key is the library's private raw-value marker
//! is read as the JSON text in its string), so the value it built could differ from the text
//! this walk checked, holding repeated keys or nesting the walk never saw. Here every key is an
//! ordinary key and every string an ordinary string.

use std::cell::Cell;
use std::fmt;

use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

use crate::{FormatError, MAX_DEPTH};

/// How deep and how large a document may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeLimits {
    /// The deepest nesting of arrays and objects: `[]` nests one level, `[[]]` two. Above 127
    /// the JSON parser's own limit refuses first, as [`FormatError::Malformed`].
    pub depth: usize,
    /// The most values a document may hold: every scalar, array and object counts, the
    /// document itself included; keys do not.
    pub values: usize,
}

impl ShapeLimits {
    /// The limits of stored and exchanged files: [`MAX_DEPTH`] levels, values counted by the
    /// size limit alone.
    pub const STORED: ShapeLimits = ShapeLimits {
        depth: MAX_DEPTH,
        values: usize::MAX,
    };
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

/// Reads `text` as one JSON value within `limits`: distinct keys in every object, at most
/// `limits.depth` levels and `limits.values` values, nothing after it but whitespace. The
/// value read, built by the same walk that checked it.
pub fn parse_with(text: &str, limits: ShapeLimits) -> Result<Value, FormatError> {
    let state = State {
        limits,
        values: Cell::new(0),
        found: Cell::new(None),
    };
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let walk = Walk {
        depth: 0,
        state: &state,
    };
    let parsed = walk
        .deserialize(&mut deserializer)
        .and_then(|value| deserializer.end().map(|()| value));
    match parsed {
        Ok(value) => Ok(value),
        Err(error) => Err(state
            .found
            .take()
            .unwrap_or_else(|| FormatError::Malformed(error.to_string()))),
    }
}

/// Checks the syntax of `text` within `limits` ([`parse_with`]) without keeping the value.
pub fn check_shape_with(text: &str, limits: ShapeLimits) -> Result<(), FormatError> {
    parse_with(text, limits).map(drop)
}

/// Checks the syntax of `text`: one JSON value, distinct keys in every object and at most
/// [`MAX_DEPTH`] levels.
pub fn check_shape(text: &str) -> Result<(), FormatError> {
    check_shape_with(text, ShapeLimits::STORED)
}
