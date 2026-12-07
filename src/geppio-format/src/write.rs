//! [`write`]: a typed record's bytes, refusing a number JSON cannot hold.
//!
//! The JSON library writes a number that is not finite (NaN, an infinity) as `null`, which
//! would read back as another value or not at all. A first pass over the record, [`Finite`],
//! finds such a number before anything is written.

use alloc::string::String;
use core::fmt;

use serde::Serialize;
use serde::ser::{self, Serializer};

use crate::{FormatError, malformed};

/// The bytes of a typed record: its fields in declaration order, no whitespace.
/// [`FormatError::NotFinite`] when it holds a number that is not finite; otherwise it fails
/// only if the record's own serialization does.
pub fn write<T: Serialize>(record: &T) -> Result<String, FormatError> {
    match record.serialize(Finite) {
        Ok(()) => {}
        Err(Probe::NotFinite) => return Err(FormatError::NotFinite),
        Err(Probe::Other) => {}
    }
    serde_json::to_string(record).map_err(|e| malformed(&e))
}

/// Why the probe stopped: a number that is not finite, or the record's own error (left for
/// the real write to report).
#[derive(Debug)]
enum Probe {
    NotFinite,
    Other,
}

impl fmt::Display for Probe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Probe::NotFinite => "number not finite",
            Probe::Other => "record error",
        })
    }
}

impl core::error::Error for Probe {}

impl ser::Error for Probe {
    fn custom<T: fmt::Display>(_: T) -> Probe {
        Probe::Other
    }
}

/// A serializer that writes nothing and stops at the first number that is not finite.
struct Finite;

fn finite(value: f64) -> Result<(), Probe> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(Probe::NotFinite)
    }
}

impl Serializer for Finite {
    type Ok = ();
    type Error = Probe;
    type SerializeSeq = Finite;
    type SerializeTuple = Finite;
    type SerializeTupleStruct = Finite;
    type SerializeTupleVariant = Finite;
    type SerializeMap = Finite;
    type SerializeStruct = Finite;
    type SerializeStructVariant = Finite;

    fn serialize_bool(self, _: bool) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_i8(self, _: i8) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_i16(self, _: i16) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_i32(self, _: i32) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_i64(self, _: i64) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_i128(self, _: i128) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_u8(self, _: u8) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_u16(self, _: u16) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_u32(self, _: u32) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_u64(self, _: u64) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_u128(self, _: u128) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_f32(self, value: f32) -> Result<(), Probe> {
        finite(f64::from(value))
    }
    fn serialize_f64(self, value: f64) -> Result<(), Probe> {
        finite(value)
    }
    fn serialize_char(self, _: char) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_str(self, _: &str) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_bytes(self, _: &[u8]) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_none(self) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn serialize_unit(self) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, _: &'static str) -> Result<(), Probe> {
        Ok(())
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        value: &T,
    ) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Finite, Probe> {
        Ok(Finite)
    }
    fn serialize_tuple(self, _: usize) -> Result<Finite, Probe> {
        Ok(Finite)
    }
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Finite, Probe> {
        Ok(Finite)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Finite, Probe> {
        Ok(Finite)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Finite, Probe> {
        Ok(Finite)
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Finite, Probe> {
        Ok(Finite)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Finite, Probe> {
        Ok(Finite)
    }
    fn collect_str<T: ?Sized + fmt::Display>(self, _: &T) -> Result<(), Probe> {
        Ok(())
    }
}

impl ser::SerializeSeq for Finite {
    type Ok = ();
    type Error = Probe;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn end(self) -> Result<(), Probe> {
        Ok(())
    }
}

impl ser::SerializeTuple for Finite {
    type Ok = ();
    type Error = Probe;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn end(self) -> Result<(), Probe> {
        Ok(())
    }
}

impl ser::SerializeTupleStruct for Finite {
    type Ok = ();
    type Error = Probe;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn end(self) -> Result<(), Probe> {
        Ok(())
    }
}

impl ser::SerializeTupleVariant for Finite {
    type Ok = ();
    type Error = Probe;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn end(self) -> Result<(), Probe> {
        Ok(())
    }
}

impl ser::SerializeMap for Finite {
    type Ok = ();
    type Error = Probe;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Probe> {
        key.serialize(Finite)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn end(self) -> Result<(), Probe> {
        Ok(())
    }
}

impl ser::SerializeStruct for Finite {
    type Ok = ();
    type Error = Probe;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn end(self) -> Result<(), Probe> {
        Ok(())
    }
}

impl ser::SerializeStructVariant for Finite {
    type Ok = ();
    type Error = Probe;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Probe> {
        value.serialize(Finite)
    }
    fn end(self) -> Result<(), Probe> {
        Ok(())
    }
}
