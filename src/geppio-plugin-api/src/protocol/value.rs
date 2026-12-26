//! [`Json`]: a value of a plugin, data the host never interprets.

use alloc::collections::BTreeSet;
use alloc::string::String;
use core::cmp::Ordering;

use geppio_format::{FormatError, Plain};
use serde::{Serialize, Serializer};
use serde_json::{Map, Number, Value};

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

    /// What the value costs an instance that is given it, in bytes: the length of its text, and
    /// what the plugin engine needs beside it for each of its parts ([`limits::PART_WEIGHT`]), for
    /// each that takes memory of its own ([`limits::BLOCK_WEIGHT`]), and for what is slow to read
    /// and write: some numbers ([`limits::EXPONENT_WEIGHT`], [`limits::EXTREME_WEIGHT`]) and
    /// control characters. A value of many small parts takes many times its text.
    ///
    /// Weighed at each call, part by part, and no further than the part that brings it past
    /// [`limits::VALUE_WEIGHT`]: of a heavier value this is only more than that.
    pub fn weight(&self) -> usize {
        let mut scale = Scale {
            sum: self.encoded,
            keys: BTreeSet::new(),
            sets: BTreeSet::new(),
        };
        scale.part(self.value());
        scale.sum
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

/// What a value weighs: its text, then part by part what each takes beside it.
struct Scale<'a> {
    sum: usize,
    /// The engine holds a key once for all the objects that have it, and so it does a set of keys.
    keys: BTreeSet<&'a str>,
    sets: BTreeSet<Keys<'a>>,
}

impl<'a> Scale<'a> {
    fn part(&mut self, value: &'a Value) {
        if self.sum > limits::VALUE_WEIGHT {
            return;
        }
        self.add(limits::PART_WEIGHT);
        match value {
            Value::Array(items) => {
                self.add(limits::BLOCK_WEIGHT);
                for item in items {
                    self.part(item);
                }
            }
            Value::Object(object) => {
                self.add(limits::BLOCK_WEIGHT);
                self.set(object);
                for (key, member) in object {
                    self.controls(key);
                    self.part(member);
                }
            }
            Value::String(text) => {
                self.text(text);
                self.controls(text);
            }
            Value::Number(number) => self.add(slowness(number)),
            Value::Bool(_) | Value::Null => {}
        }
    }

    /// The keys of `object`, unless an object before it has the same: each as a text, the first
    /// time, and all of them together.
    fn set(&mut self, object: &'a Map<String, Value>) {
        if object.is_empty() || !self.sets.insert(Keys(object)) {
            return;
        }
        self.add(limits::BLOCK_WEIGHT);
        for key in object.keys() {
            if self.sum > limits::VALUE_WEIGHT {
                return;
            }
            if self.keys.insert(key) {
                self.add(limits::PART_WEIGHT);
                self.text(key);
            }
        }
    }

    /// The engine holds a text in one byte for each character when none is past U+00FF, otherwise
    /// in UTF-16: what that takes beyond its length in UTF-8, and as much as two parts for having
    /// made it twice.
    fn text(&mut self, text: &str) {
        self.add(limits::BLOCK_WEIGHT);
        if text.chars().any(|character| character > '\u{ff}') {
            let units = text.encode_utf16().count();
            self.add(units.saturating_mul(2).saturating_sub(text.len()));
            self.add(2 * limits::PART_WEIGHT);
        }
    }

    /// The control characters of a text, or of a key each time it is written: each that JSON writes
    /// by its number (`\u001b`) takes a plugin as long to write as another value.
    fn controls(&mut self, text: &str) {
        let slow = |byte: &u8| matches!(byte, 0..=7 | 11 | 14..=31);
        let count = text.bytes().filter(slow).count();
        self.add(count.saturating_mul(limits::PART_WEIGHT));
    }

    fn add(&mut self, more: usize) {
        self.sum = self.sum.saturating_add(more);
    }
}

/// The keys of an object, one set of them equal to another's.
struct Keys<'a>(&'a Map<String, Value>);

impl Ord for Keys<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.keys().cmp(other.0.keys())
    }
}

impl PartialOrd for Keys<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Keys<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Keys<'_> {}

/// What `number` weighs for the time that a plugin takes to write it: more from 1e21 on and under a
/// millionth, where its text there has an exponent, and the most for the largest and the smallest.
fn slowness(number: &Number) -> usize {
    let number = number.as_f64().unwrap_or(0.0);
    let size = number.abs();
    if size >= 1e250 || number.is_subnormal() {
        limits::EXTREME_WEIGHT
    } else if size >= 1e21 || (size > 0.0 && size < 1e-6) {
        limits::EXPONENT_WEIGHT
    } else if number.fract() != 0.0 || size >= limits::LONG_NUMBER {
        limits::PART_WEIGHT
    } else {
        0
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
