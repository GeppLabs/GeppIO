//! What a plugin asks for in its areas (`ui.render`, `ui.values`, `ui.append`, `ui.focus`, `ui.show`)
//! and what happened there (the event source `ui`): the types, the table of the events, and the strict
//! reading and writing of both. The reading, the declaration file, the tests and what the broker
//! sends go by the table.
//!
//! **A request** takes effect in the order the plugin sent it, and its `null` answer says that it
//! was accepted, not that it was drawn. A tree is the whole content of its surface: of several
//! that wait, only the latest is drawn. Only the plugin writes in its surfaces and only one
//! instance of it runs, so a tree is never too old and carries no number of its own.
//!
//! **An event** names a node by the keys the plugin gave, and a row always as `row`. The surface
//! goes on while an event waits, so [`UiHappened::fits`] says whether its latest tree still has
//! use for it. A button that now acts on something else needs another key, or a click meant for
//! the first acts on the second.
//!
//! What comes later (the pointer and the keyboard over a drawn area, a list's rows kept by the
//! host) is one more row of [`UI_EVENTS`] and one more variant of [`UiHappened`]. The broker sends
//! it only to a plugin whose level has it: writing an event asks for no level. Its names are kept
//! in [`RESERVED_EVENTS`] and [`RESERVED_MEMBERS`].

mod fit;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use serde_json::{Map, Value};

pub use fit::UiSeen;

use super::encode::Object;
use super::fields::{boolean, exactly, integer, member, string};
use super::method::MethodCall;
use super::reply::ReplyError;
use crate::bind::FieldName;
use crate::error::{ApiError, FrameProblem, Pointer, ViewProblem};
use crate::id::{Name, SurfaceName};
use crate::level::ApiLevel;
use crate::limits;
use crate::view::kind::Kind;
use crate::view::{Data, LongText, NodeKey, Target, Tree};

/// A value that a control holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiValue {
    /// A text, at most [`limits::TEXT_DATA_UNITS`] UTF-16 units.
    Text(Data),
    /// Yes or no.
    Flag(bool),
}

/// A value the plugin sets for its texts and flags to bind to.
///
/// A text shows a text and a flag takes a boolean; a value of the other type counts as not set.
/// Without a value a text shows its own `text`, or nothing, and a flag is `false`. A `richText` and
/// a `codeBlock` show all of a text, any other node its first [`limits::TEXT_DATA_UNITS`] units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceValue {
    /// A text, at most [`limits::UI_TEXT_UNITS`] UTF-16 units.
    Text(LongText),
    /// Yes or no.
    Flag(bool),
}

impl SourceValue {
    /// The text `text`, if it is not too long.
    pub fn text(text: &str) -> Option<SourceValue> {
        LongText::new(text).map(SourceValue::Text)
    }
}

/// What `ui.values` does to the fields of a source: a value sets one, `None` removes it.
pub type UiValues = BTreeMap<FieldName, Option<SourceValue>>;

/// An event of the source `ui`: something that happened in one of the plugin's surfaces, or on
/// its status item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiEvent {
    /// The widget, the panel or the status item.
    pub surface: SurfaceName,
    /// What happened.
    pub what: UiHappened,
    /// The events of this surface that were lost since its last one was told, 0 to 2^53 - 1: more
    /// waited than may, or they did not reach the host. Some may have happened after this one. One
    /// that no longer had its node is not counted: nothing was lost with it.
    pub dropped: u64,
}

/// What happened. Not `#[non_exhaustive]`: the broker and the renderer handle every kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiHappened {
    /// `activate`: a button, a row, or the status item, which has no target.
    Activate {
        /// The button or the row.
        target: Option<Target>,
    },
    /// `select`: an option, a row or a tab was chosen.
    Select {
        /// The control that holds it.
        target: Target,
        /// Its key.
        value: NodeKey,
    },
    /// `change`: what a text field, a toggle or a checkbox holds now, never the keys pressed.
    Change {
        /// The control.
        target: Target,
        /// The whole text, or on or off.
        value: UiValue,
    },
    /// `submit`: Enter in a text field.
    Submit {
        /// The text field.
        target: Target,
        /// The whole text.
        value: Data,
    },
    /// `visible`: the surface came into view, and the plugin draws it again, or it left.
    Visible {
        /// Whether it is in view.
        shown: bool,
    },
}

/// A kind of event, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiEventKind {
    /// `activate`.
    Activate,
    /// `select`.
    Select,
    /// `change`.
    Change,
    /// `submit`.
    Submit,
    /// `visible`.
    Visible,
}

/// What a member of an event holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiShape {
    /// The key of a node, an option, a row or a tab.
    Key,
    /// A text.
    Text,
    /// `true` or `false`.
    Flag,
    /// A text, or `true` or `false`.
    Value,
}

/// A member of an event besides those every one has: `event`, `surface` and `dropped`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiMember {
    /// Its name.
    pub name: &'static str,
    /// The minor that introduced it.
    pub since: u16,
    /// What it holds.
    pub shape: UiShape,
    /// Whether every event of the kind has it.
    pub required: bool,
}

/// An event's row of the vocabulary.
#[derive(Clone, Copy, Debug)]
pub struct UiEventSpec {
    /// The kind.
    pub kind: UiEventKind,
    /// Its name in a frame.
    pub name: &'static str,
    /// The minor that introduced it.
    pub since: u16,
    /// Its members, in the order they are written.
    pub members: &'static [UiMember],
    /// The kinds of node that give it.
    pub from: &'static [Kind],
    /// Whether the person did it: `ui.focus` and `ui.show` are accepted while the plugin handles
    /// it, less than [`limits::UI_ACT_MS`] after the person did it. The frame does not say so, and
    /// a plugin decides nothing with it. A value that a tree or `ui.values` sets is nothing the
    /// person did, and gives no event.
    pub by_person: bool,
    /// Whether it says how something is now, so only the latest one matters.
    pub latest: bool,
}

const fn required(name: &'static str, shape: UiShape) -> UiMember {
    UiMember {
        name,
        since: 1,
        shape,
        required: true,
    }
}

const fn optional(name: &'static str) -> UiMember {
    UiMember {
        name,
        since: 1,
        shape: UiShape::Key,
        required: false,
    }
}

const LIST: UiMember = optional("list");
const ROW: UiMember = optional("row");
const KEY: UiMember = required("key", UiShape::Key);

/// Every event's row, in the order the declaration file lists them.
pub const UI_EVENTS: &[UiEventSpec] = &SPECS;

/// The rows, in the order of [`UiEventKind`].
const SPECS: [UiEventSpec; 5] = [
    UiEventSpec {
        kind: UiEventKind::Activate,
        name: "activate",
        since: 1,
        members: &[LIST, ROW, optional("key")],
        from: &[Kind::Button, Kind::ListItem],
        by_person: true,
        latest: false,
    },
    UiEventSpec {
        kind: UiEventKind::Select,
        name: "select",
        since: 1,
        members: &[LIST, ROW, KEY, required("value", UiShape::Key)],
        from: &[Kind::Select, Kind::Segmented, Kind::List, Kind::Tabs],
        by_person: true,
        latest: true,
    },
    UiEventSpec {
        kind: UiEventKind::Change,
        name: "change",
        since: 1,
        members: &[LIST, ROW, KEY, required("value", UiShape::Value)],
        from: &[Kind::TextField, Kind::Toggle, Kind::Checkbox],
        by_person: true,
        latest: true,
    },
    UiEventSpec {
        kind: UiEventKind::Submit,
        name: "submit",
        since: 1,
        members: &[LIST, ROW, KEY, required("value", UiShape::Text)],
        from: &[Kind::TextField],
        by_person: true,
        latest: false,
    },
    UiEventSpec {
        kind: UiEventKind::Visible,
        name: "visible",
        since: 1,
        members: &[required("shown", UiShape::Flag)],
        from: &[],
        by_person: false,
        latest: true,
    },
];

/// Events kept for later, for this minor while it stays open or for another one: `pointer` and
/// `keyboard`, what a drawn area that asks for them receives; `resize`, its size; `expand`, a row
/// opened or closed; `menu`, a row's menu; `fetch`, the rows of a source the host does not have;
/// `command`, a command of the plugin; `language`, the interface's language changed while the
/// plugin runs. The second is not called `key`, which is the member that names a node.
pub const RESERVED_EVENTS: &[&str] = &[
    "command", "expand", "fetch", "keyboard", "language", "menu", "pointer", "resize",
];

/// Members kept for later in these methods and events: `copy`, which copy of a widget shown in
/// several places; `project`, the project it shows; `region`, a part of a drawn area.
pub const RESERVED_MEMBERS: &[&str] = &["copy", "project", "region"];

impl UiEventKind {
    /// Its row of the vocabulary.
    pub fn spec(self) -> &'static UiEventSpec {
        match self {
            UiEventKind::Activate => &SPECS[0],
            UiEventKind::Select => &SPECS[1],
            UiEventKind::Change => &SPECS[2],
            UiEventKind::Submit => &SPECS[3],
            UiEventKind::Visible => &SPECS[4],
        }
    }

    /// The kind named `name`.
    pub fn parse(name: &str) -> Option<UiEventKind> {
        let mut rows = UI_EVENTS.iter();
        rows.find(|spec| spec.name == name).map(|spec| spec.kind)
    }
}

impl UiHappened {
    /// Its kind.
    pub fn kind(&self) -> UiEventKind {
        match self {
            UiHappened::Activate { .. } => UiEventKind::Activate,
            UiHappened::Select { .. } => UiEventKind::Select,
            UiHappened::Change { .. } => UiEventKind::Change,
            UiHappened::Submit { .. } => UiEventKind::Submit,
            UiHappened::Visible { .. } => UiEventKind::Visible,
        }
    }

    /// The node it is about, if it is about one.
    pub fn target(&self) -> Option<&Target> {
        match self {
            UiHappened::Activate { target } => target.as_ref(),
            UiHappened::Select { target, .. }
            | UiHappened::Change { target, .. }
            | UiHappened::Submit { target, .. } => Some(target),
            UiHappened::Visible { .. } => None,
        }
    }

    /// Whether the person did it ([`UiEventSpec::by_person`]). A question of the event and not of
    /// its kind, since a pointer that only passes over a drawn area is no such act.
    pub fn by_person(&self) -> bool {
        self.kind().spec().by_person
    }
}

/// The node these members name: a row by `list` and `row`, so that `key` never means one; a node
/// in a row by the three; any other by `key`. The error is the member that is missing.
fn place(
    list: Option<NodeKey>,
    row: Option<NodeKey>,
    key: Option<NodeKey>,
) -> Result<Target, &'static str> {
    match (list, row, key) {
        (None, None, Some(key)) => Ok(Target::node(key)),
        (Some(list), Some(row), None) => Ok(Target::row_of(list, row)),
        (Some(list), Some(row), Some(key)) => Ok(Target::in_row(list, row, key)),
        (None, Some(_), _) => Err("list"),
        (Some(_), None, _) => Err("row"),
        (None, None, None) => Err("key"),
    }
}

/// What a source is given: a text within its limit, or a boolean.
fn source_value(value: &Value) -> Option<SourceValue> {
    match value {
        Value::String(text) => SourceValue::text(text),
        Value::Bool(flag) => Some(SourceValue::Flag(*flag)),
        _ => None,
    }
}

/// What a control holds: a text within its limit, or a boolean.
fn value(value: &Value) -> Option<UiValue> {
    match value {
        Value::String(text) => Data::new(text).map(UiValue::Text),
        Value::Bool(flag) => Some(UiValue::Flag(*flag)),
        _ => None,
    }
}

// ---- Requests: the members are known and the required ones present (`method::read`) ---------

/// The string `name` of `params`, read by its grammar.
fn param<T>(
    params: &Map<String, Value>,
    name: &str,
    read: impl FnOnce(&str) -> Option<T>,
) -> Result<T, ReplyError> {
    let text = params.get(name).and_then(Value::as_str);
    text.and_then(read)
        .ok_or_else(|| ReplyError::invalid_params(name))
}

/// The surface a request is about.
pub(super) fn surface(params: &Map<String, Value>) -> Result<SurfaceName, ReplyError> {
    param(params, "surface", |text| SurfaceName::parse(text).ok())
}

/// The tree of a `ui.render`. A fault in it is answered with the pointer to its node, in the
/// params, so the plugin goes on. One deep enough for its frame to pass [`limits::FRAME_DEPTH`]
/// never comes here: the channel cannot read such a frame, and it ends the instance.
pub(super) fn tree(
    tree: &Value,
    level: ApiLevel,
) -> Result<Tree, (ReplyError, Option<ViewProblem>)> {
    let read = Tree::read(tree, level, &Pointer::root().key("tree"));
    read.map_err(|error| match error {
        ApiError::View { path, problem } => (ReplyError::invalid_at(path), Some(problem)),
        _ => (ReplyError::invalid_params("tree"), None),
    })
}

/// `ui.values`. A name outside its grammar is refused at `/values` and not named; the value of
/// one within it is refused at `/values/<field>`.
pub(super) fn values(params: &Map<String, Value>) -> Result<MethodCall, ReplyError> {
    let source = param(params, "source", |text| Name::parse_endpoint(text).ok())?;
    let refused = || ReplyError::invalid_params("values");
    let object = params.get("values").and_then(Value::as_object);
    let object = object.ok_or_else(refused)?;
    if !limits::UI_VALUES.contains(&object.len()) {
        return Err(refused());
    }
    let mut fields = BTreeMap::new();
    for (name, value) in object {
        fields.insert(FieldName::parse(name).map_err(|_| refused())?, value);
    }
    let mut values = UiValues::new();
    for (name, given) in fields {
        let set = match given {
            Value::Null => None,
            given => Some(source_value(given).ok_or_else(|| {
                let at = Pointer::root().key("values").key(name.as_str());
                ReplyError::invalid_at(at)
            })?),
        };
        values.insert(name, set);
    }
    Ok(MethodCall::UiValues { source, values })
}

/// `ui.append`.
pub(super) fn append(params: &Map<String, Value>) -> Result<MethodCall, ReplyError> {
    let at = |value: &Value| {
        let at = usize::try_from(value.as_u64()?).ok()?;
        (at <= limits::UI_TEXT_UNITS).then_some(at)
    };
    Ok(MethodCall::UiAppend {
        source: param(params, "source", |text| Name::parse_endpoint(text).ok())?,
        field: param(params, "field", |text| FieldName::parse(text).ok())?,
        at: params
            .get("at")
            .and_then(at)
            .ok_or_else(|| ReplyError::invalid_params("at"))?,
        text: param(params, "text", LongText::new)?,
    })
}

/// `ui.focus`.
pub(super) fn focus(params: &Map<String, Value>) -> Result<MethodCall, ReplyError> {
    let key = |name: &str| param(params, name, |text| NodeKey::parse(text).ok());
    let optional = |name: &str| {
        let given = params.contains_key(name);
        given.then(|| key(name)).transpose()
    };
    let surface = surface(params)?;
    let (list, row) = (optional("list")?, optional("row")?);
    let target = place(list, row, optional("key")?).map_err(ReplyError::invalid_params)?;
    Ok(MethodCall::UiFocus { surface, target })
}

/// `object` with the members that name `target`, from the outside in ([`place`]).
pub(super) fn with_target(object: Object, target: &Target) -> Object {
    let own = Some(target.key());
    let (row, key) = match (target.list(), target.row()) {
        (Some(_), None) => (own, None),
        (_, row) => (row, own),
    };
    let keys = [("list", target.list()), ("row", row), ("key", key)];
    let given = keys
        .into_iter()
        .filter_map(|(name, key)| Some((name, key?)));
    given.fold(object, |object, (name, key)| {
        object.text(name, key.as_str())
    })
}

/// The values of a request, in the bytes' order of their names.
pub(super) fn write_values(values: &UiValues) -> String {
    let fields = values.iter();
    let object = fields.fold(Object::new(), |object, (name, value)| match value {
        Some(SourceValue::Text(text)) => object.text(name.as_str(), text.raw()),
        Some(SourceValue::Flag(flag)) => object.boolean(name.as_str(), *flag),
        None => object.raw(name.as_str(), "null"),
    });
    object.end()
}

// ---- Events ---------------------------------------------------------------------------------

/// The members of a frame every event of this source has.
const EVERY_EVENT: [&str; 5] = ["type", "source", "event", "surface", "dropped"];

/// The event of a frame, exactly the members of its row.
pub(super) fn read_event(frame: &Map<String, Value>) -> Result<UiEvent, FrameProblem> {
    let kind = UiEventKind::parse(string(member(frame, "event")?)?).ok_or(FrameProblem::Shape)?;
    let mut required = Vec::from(EVERY_EVENT);
    let mut optional = vec![];
    for member in kind.spec().members {
        if member.required {
            required.push(member.name);
        } else {
            optional.push(member.name);
        }
    }
    exactly(frame, &required, &optional)?;
    let held = || value(member(frame, "value")?).ok_or(FrameProblem::Shape);
    let what = match kind {
        UiEventKind::Activate => UiHappened::Activate {
            target: target(frame)?,
        },
        UiEventKind::Select => UiHappened::Select {
            target: node(frame)?,
            value: key(member(frame, "value")?)?,
        },
        UiEventKind::Change => UiHappened::Change {
            target: node(frame)?,
            value: held()?,
        },
        UiEventKind::Submit => match held()? {
            UiValue::Text(value) => UiHappened::Submit {
                target: node(frame)?,
                value,
            },
            UiValue::Flag(_) => return Err(FrameProblem::Shape),
        },
        UiEventKind::Visible => UiHappened::Visible {
            shown: boolean(member(frame, "shown")?)?,
        },
    };
    let surface = string(member(frame, "surface")?)?;
    Ok(UiEvent {
        surface: SurfaceName::parse(surface).map_err(|_| FrameProblem::Shape)?,
        what,
        dropped: integer(member(frame, "dropped")?, &(0..=limits::DROPPED_MAX))?,
    })
}

fn key(value: &Value) -> Result<NodeKey, FrameProblem> {
    NodeKey::parse(string(value)?).map_err(|_| FrameProblem::Shape)
}

/// The node a frame names, if it names one.
fn target(frame: &Map<String, Value>) -> Result<Option<Target>, FrameProblem> {
    let optional = |name: &str| frame.get(name).map(key).transpose();
    let (list, row, key) = (optional("list")?, optional("row")?, optional("key")?);
    if list.is_none() && row.is_none() && key.is_none() {
        return Ok(None);
    }
    let named = place(list, row, key).map_err(|_| FrameProblem::Shape)?;
    Ok(Some(named))
}

/// The node of an event that always names one.
fn node(frame: &Map<String, Value>) -> Result<Target, FrameProblem> {
    target(frame)?.ok_or(FrameProblem::Shape)
}

/// `object`, a frame of this source, with the event's members.
pub(super) fn write_event(object: Object, event: &UiEvent) -> Object {
    let object = object
        .text("event", event.what.kind().spec().name)
        .text("surface", event.surface.as_str());
    let object = match event.what.target() {
        Some(target) => with_target(object, target),
        None => object,
    };
    let object = match &event.what {
        UiHappened::Activate { .. } => object,
        UiHappened::Select { value, .. } => object.text("value", value.as_str()),
        UiHappened::Change { value, .. } => match value {
            UiValue::Text(text) => object.text("value", text.raw()),
            UiValue::Flag(flag) => object.boolean("value", *flag),
        },
        UiHappened::Submit { value, .. } => object.text("value", value.raw()),
        UiHappened::Visible { shown } => object.boolean("shown", *shown),
    };
    object.number("dropped", event.dropped.min(limits::DROPPED_MAX))
}

#[cfg(test)]
mod tests;
