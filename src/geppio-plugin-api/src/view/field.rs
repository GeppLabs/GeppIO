//! The members of a node, and the strict reading of one value each: of its shape, inside its
//! limit, or refused at its place.

use alloc::string::String;
use alloc::vec::Vec;

use serde_json::{Map, Value};

use super::at::At;
use super::kind::{ColorToken, Field, Kind, RESERVED_IN_TEXT, RESERVED_KINDS};
use super::value::{Color, Data, Flag, Language, Length, NodeKey, Text, Written};
use crate::bind::Binding;
use crate::error::{ApiError, GrammarProblem, ViewProblem};
use crate::icon::{Icon, RESERVED_ICONS};
use crate::level::{self, ApiLevel, available};
use crate::limits;
use crate::table::TextKey;

/// The members of a node or of an option, and where it is.
pub(super) struct Fields<'v, 'a> {
    pub(super) members: &'v Map<String, Value>,
    pub(super) at: &'a At<'a>,
}

impl<'v> Fields<'v, '_> {
    /// The member `name`, read by `read`; without it the node is malformed there.
    pub(super) fn required<T>(
        &self,
        name: &'static str,
        read: impl FnOnce(&'v Value, &At<'_>) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let at = self.at.member(name);
        match self.members.get(name) {
            Some(value) => read(value, &at),
            None => Err(at.refuse(ViewProblem::Malformed)),
        }
    }

    /// The member `name`, if it is there, read by `read`.
    pub(super) fn optional<T>(
        &self,
        name: &'static str,
        read: impl FnOnce(&'v Value, &At<'_>) -> Result<T, ApiError>,
    ) -> Result<Option<T>, ApiError> {
        match self.members.get(name) {
            Some(value) => read(value, &self.at.member(name)).map(Some),
            None => Ok(None),
        }
    }

    /// The member `name`, or the default it stands for when it is left out.
    pub(super) fn or<T>(
        &self,
        name: &'static str,
        read: impl FnOnce(&'v Value, &At<'_>) -> Result<T, ApiError>,
        default: T,
    ) -> Result<T, ApiError> {
        Ok(self.optional(name, read)?.unwrap_or(default))
    }

    /// No member outside `own` and `fields`: reported here, without its name. Then none newer
    /// than `level`.
    pub(super) fn check(
        &self,
        own: &[&str],
        fields: &[Field],
        level: ApiLevel,
    ) -> Result<(), ApiError> {
        let known =
            |name: &str| own.contains(&name) || fields.iter().any(|field| field.name == name);
        if !self.members.keys().all(|name| known(name)) {
            return Err(self.at.refuse(ViewProblem::Unknown));
        }
        let newer = fields
            .iter()
            .find(|f| !available(f.since, level) && self.members.contains_key(f.name));
        match newer {
            Some(field) => Err(self
                .at
                .member(field.name)
                .refuse(ViewProblem::NotInApi { since: field.since })),
            None => Ok(()),
        }
    }
}

/// A string.
fn string<'v>(value: &'v Value, at: &At<'_>) -> Result<&'v str, ApiError> {
    value
        .as_str()
        .ok_or_else(|| at.refuse(ViewProblem::Malformed))
}

/// The problem of a value outside its grammar.
fn grammar(at: &At<'_>) -> impl Fn(GrammarProblem) -> ApiError {
    move |problem| at.refuse(problem.into())
}

/// A word of a closed set, in a tree of `level`.
fn known<T: Copy>(
    value: &Value,
    at: &At<'_>,
    level: ApiLevel,
    parse: fn(&str) -> Option<T>,
    since: fn(T) -> u16,
    reserved: &[&str],
) -> Result<T, ApiError> {
    level::word(string(value, at)?, level, parse, since, reserved)
        .map_err(|problem| at.refuse(problem.into()))
}

/// A node's kind, in a tree of `level`.
pub(super) fn kind(value: &Value, at: &At<'_>, level: ApiLevel) -> Result<Kind, ApiError> {
    known(value, at, level, Kind::parse, Kind::since, RESERVED_KINDS)
}

/// The reader of a word of a closed set that reserves none, in a tree of `level`.
pub(super) fn word<T: Copy>(
    level: ApiLevel,
    parse: fn(&str) -> Option<T>,
    since: fn(T) -> u16,
) -> impl Fn(&Value, &At<'_>) -> Result<T, ApiError> {
    move |value: &Value, at: &At<'_>| known(value, at, level, parse, since, &[])
}

/// The reader of an icon, in a tree of `level`.
pub(super) fn icon(level: ApiLevel) -> impl Fn(&Value, &At<'_>) -> Result<Icon, ApiError> {
    move |value: &Value, at: &At<'_>| {
        known(value, at, level, Icon::parse, Icon::since, RESERVED_ICONS)
    }
}

/// The reader of a colour, in a tree of `level`: a literal, which is of every level, or a token.
pub(super) fn color(level: ApiLevel) -> impl Fn(&Value, &At<'_>) -> Result<Color, ApiError> {
    let token = word(level, ColorToken::parse, ColorToken::since);
    move |value: &Value, at: &At<'_>| match string(value, at)?.strip_prefix('#') {
        Some(digits) => Color::literal(digits).map_err(grammar(at)),
        None => token(value, at).map(Color::Token),
    }
}

pub(super) fn node_key(value: &Value, at: &At<'_>) -> Result<NodeKey, ApiError> {
    NodeKey::parse(string(value, at)?).map_err(grammar(at))
}

fn text_key(value: &Value, at: &At<'_>) -> Result<TextKey, ApiError> {
    TextKey::parse(string(value, at)?).map_err(grammar(at))
}

fn binding(value: &Value, at: &At<'_>) -> Result<Binding, ApiError> {
    Binding::parse(string(value, at)?).map_err(grammar(at))
}

pub(super) fn boolean(value: &Value, at: &At<'_>) -> Result<bool, ApiError> {
    value
        .as_bool()
        .ok_or_else(|| at.refuse(ViewProblem::Malformed))
}

pub(super) fn data(value: &Value, at: &At<'_>) -> Result<Data, ApiError> {
    let max = limits::TEXT_DATA_UNITS;
    Data::new(string(value, at)?).ok_or_else(|| at.refuse(ViewProblem::TooLong { max }))
}

/// A number, or the node is malformed; `None` is a number out of range.
fn number<T>(value: &Value, at: &At<'_>, read: Option<T>) -> Result<T, ApiError> {
    read.ok_or_else(|| {
        at.refuse(if value.is_number() {
            ViewProblem::Range
        } else {
            ViewProblem::Malformed
        })
    })
}

pub(super) fn length(value: &Value, at: &At<'_>) -> Result<Length, ApiError> {
    number(value, at, value.as_f64().and_then(Length::new))
}

pub(super) fn revision(value: &Value, at: &At<'_>) -> Result<u64, ApiError> {
    let read = value.as_u64().filter(|n| *n <= limits::REVISION_MAX);
    number(value, at, read)
}

/// `true`, `false` or `{"bind": …}`.
pub(super) fn flag(value: &Value, at: &At<'_>) -> Result<Flag, ApiError> {
    let Value::Object(members) = value else {
        return boolean(value, at).map(Flag::Fixed);
    };
    let fields = Fields { members, at };
    let bind = fields.required("bind", binding)?;
    alone(&fields, &["bind"])?;
    Ok(Flag::Bound(bind))
}

/// One of the three spellings of a text, told apart by the member each one has.
pub(super) fn text(value: &Value, at: &At<'_>) -> Result<Text, ApiError> {
    let members = value
        .as_object()
        .ok_or_else(|| at.refuse(ViewProblem::Malformed))?;
    let fields = Fields { members, at };
    let has = |name: &str| members.contains_key(name);
    if let Some(name) = RESERVED_IN_TEXT.iter().find(|name| has(name)) {
        return Err(at.member(name).refuse(ViewProblem::Reserved));
    }
    if has("bind") {
        alone(&fields, &["bind", "text"])?;
        Ok(Text::Bound {
            bind: fields.required("bind", binding)?,
            text: fields.optional("text", text_key)?,
        })
    } else if has("data") {
        alone(&fields, &["data"])?;
        fields.required("data", data).map(Text::Data)
    } else {
        alone(&fields, &["text", "args"])?;
        Ok(Text::Key {
            key: fields.required("text", text_key)?,
            args: fields.or("args", arguments, Vec::new())?,
        })
    }
}

/// One of the two spellings of a text that is read. A member of the others is no member of this one.
pub(super) fn written(value: &Value, at: &At<'_>) -> Result<Written, ApiError> {
    let members = value
        .as_object()
        .ok_or_else(|| at.refuse(ViewProblem::Malformed))?;
    let fields = Fields { members, at };
    if members.contains_key("bind") {
        alone(&fields, &["bind"])?;
        fields.required("bind", binding).map(Written::Bound)
    } else {
        alone(&fields, &["data"])?;
        fields.required("data", data).map(Written::Data)
    }
}

pub(super) fn language(value: &Value, at: &At<'_>) -> Result<Language, ApiError> {
    Language::parse(string(value, at)?).map_err(grammar(at))
}

/// No member but these.
fn alone(fields: &Fields<'_, '_>, names: &[&str]) -> Result<(), ApiError> {
    if fields
        .members
        .keys()
        .all(|key| names.contains(&key.as_str()))
    {
        return Ok(());
    }
    Err(fields.at.refuse(ViewProblem::Unknown))
}

fn arguments(value: &Value, at: &At<'_>) -> Result<Vec<Data>, ApiError> {
    let items = value
        .as_array()
        .ok_or_else(|| at.refuse(ViewProblem::Malformed))?;
    if items.len() > limits::TEXT_ARGS {
        let max = limits::TEXT_ARGS;
        return Err(at.refuse(ViewProblem::TooMany { max }));
    }
    items
        .iter()
        .enumerate()
        .map(|(index, item)| data(item, &at.item(index)))
        .collect()
}
