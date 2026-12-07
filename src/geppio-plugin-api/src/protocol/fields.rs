//! Reading a frame's fields by hand: exactly the members of its type, each of its type, with
//! no help from the parser's messages. Every failure is a [`FrameProblem`].

use alloc::string::String;

use serde_json::{Map, Value};

use crate::endpoint::{EndpointKey, EndpointKind};
use crate::error::FrameProblem;
use crate::id::{Name, PluginId, PluginRef, Publisher};
use crate::level::EndpointVersion;
use crate::limits;
use crate::text::PluginText;

/// The object holds exactly `required` and at most `optional` besides.
pub(crate) fn exactly(
    object: &Map<String, Value>,
    required: &[&str],
    optional: &[&str],
) -> Result<(), FrameProblem> {
    let known = |key: &str| required.contains(&key) || optional.contains(&key);
    if !required.iter().all(|key| object.contains_key(*key)) || !object.keys().all(|k| known(k)) {
        return Err(FrameProblem::Shape);
    }
    Ok(())
}

/// The member `key`, present.
pub(crate) fn member<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a Value, FrameProblem> {
    object.get(key).ok_or(FrameProblem::Shape)
}

/// An object.
pub(crate) fn object(value: &Value) -> Result<&Map<String, Value>, FrameProblem> {
    value.as_object().ok_or(FrameProblem::Shape)
}

/// A string.
pub(crate) fn string(value: &Value) -> Result<&str, FrameProblem> {
    value.as_str().ok_or(FrameProblem::Shape)
}

/// A free text of a plugin, a string of at most `max` UTF-16 units.
pub(crate) fn text(value: &Value, max: usize) -> Result<PluginText, FrameProblem> {
    PluginText::new(string(value)?, max).ok_or(FrameProblem::Text)
}

/// An integer written as one (`1.0` is not), in `range`.
pub(crate) fn integer(
    value: &Value,
    range: &core::ops::RangeInclusive<u64>,
) -> Result<u64, FrameProblem> {
    match value {
        Value::Number(number) if !number.is_f64() => number
            .as_u64()
            .filter(|n| range.contains(n))
            .ok_or(FrameProblem::Shape),
        _ => Err(FrameProblem::Shape),
    }
}

/// A protocol id: an integer from 1 to 2^53 - 1.
pub(crate) fn id(value: &Value) -> Result<u64, FrameProblem> {
    integer(value, &(1..=limits::ID_MAX))
}

/// A boolean.
pub(crate) fn boolean(value: &Value) -> Result<bool, FrameProblem> {
    value.as_bool().ok_or(FrameProblem::Shape)
}

/// `{"publisher", "id"}`.
pub(crate) fn plugin_ref(value: &Value) -> Result<PluginRef, FrameProblem> {
    let object = object(value)?;
    exactly(object, &["publisher", "id"], &[])?;
    let publisher =
        Publisher::parse(string(member(object, "publisher")?)?).map_err(|_| FrameProblem::Shape)?;
    let id = PluginId::parse(string(member(object, "id")?)?).map_err(|_| FrameProblem::Shape)?;
    Ok(PluginRef { publisher, id })
}

/// An endpoint's name.
pub(crate) fn endpoint_name(value: &Value) -> Result<Name, FrameProblem> {
    Name::parse_endpoint(string(value)?).map_err(|_| FrameProblem::Shape)
}

/// An endpoint's version.
pub(crate) fn version(value: &Value) -> Result<EndpointVersion, FrameProblem> {
    EndpointVersion::new(integer(value, &limits::ENDPOINT_VERSIONS)?)
        .map_err(|_| FrameProblem::Shape)
}

/// The members `kind`, `name` and `version` of the object (the caller checks its others).
pub(crate) fn endpoint_key(object: &Map<String, Value>) -> Result<EndpointKey, FrameProblem> {
    let kind = string(member(object, "kind")?)?;
    let kind = EndpointKind::ALL
        .iter()
        .copied()
        .find(|k| k.name() == kind)
        .ok_or(FrameProblem::Shape)?;
    Ok(EndpointKey {
        kind,
        name: endpoint_name(member(object, "name")?)?,
        version: version(member(object, "version")?)?,
    })
}
