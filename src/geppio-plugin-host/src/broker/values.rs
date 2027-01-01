//! The values one installation set with `ui.values` and `ui.append`, by source and field: what the texts and the
//! flags of its trees, and its status item, bind to. The host keeps them while the plugin sleeps
//! and whichever surface is open: at most [`UI_VALUES_HELD`](limits::UI_VALUES_HELD) fields and
//! [`UI_VALUES_BYTES`](limits::UI_VALUES_BYTES), the names of their sources and fields included.
//! A request that would pass either is refused whole and sets nothing.
//!
//! The interface takes only what changed since it last took, one value for each field, however
//! often the plugin set it: what waits for it is never more than what the plugin holds and what
//! the interface still has of fields that were removed.

use std::collections::BTreeMap;

use geppio_plugin_api::bind::{Binding, FieldName};
use geppio_plugin_api::protocol::{SourceValue, UiValues};
use geppio_plugin_api::view::LongText;
use geppio_plugin_api::{Name, limits};

#[derive(Debug, Default)]
struct Field {
    /// `None` once the plugin removed it, until the interface knows.
    value: Option<SourceValue>,
    /// Whether the interface holds a value for it.
    given: bool,
    /// Whether the interface has not been told how it is now.
    fresh: bool,
}

/// One installation's values.
#[derive(Debug, Default)]
pub(super) struct Values {
    sources: BTreeMap<Name, BTreeMap<FieldName, Field>>,
    /// How many fields hold a value, and the bytes of these.
    held: Held,
    /// Whether the interface has not been told of some field how it is now.
    fresh: bool,
}

/// How many fields hold a value, and the bytes of these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Held {
    fields: usize,
    bytes: usize,
}

impl Held {
    /// Whether a plugin may hold so much.
    fn is_within(self) -> bool {
        self.fields <= limits::UI_VALUES_HELD && self.bytes <= limits::UI_VALUES_BYTES
    }
}

/// Why no text comes of a piece.
pub(super) enum Ungrown {
    /// What is wrong, after the member of the request that it is in.
    Wrong(&'static str, &'static str),
    /// There is no room for the whole.
    NoRoom,
}

/// The bytes of a value without its names.
fn bytes_of(value: &SourceValue) -> usize {
    match value {
        SourceValue::Text(text) => text.raw().len(),
        SourceValue::Flag(_) => 1,
    }
}

impl Values {
    /// The value of the field `name` of `source`, if it has one.
    fn value(&self, source: &Name, name: &FieldName) -> Option<&SourceValue> {
        let field = self.sources.get(source)?.get(name)?;
        field.value.as_ref()
    }

    /// What they hold once `values` of `source` are set.
    fn after(&self, source: &Name, values: &UiValues) -> Held {
        values.iter().fold(self.held, |held, (name, value)| {
            self.after_one(held, (source, name), value.as_ref().map(bytes_of))
        })
    }

    /// What `held` is once the field `name` of `source` has a value of so many `bytes`, or none.
    fn after_one(
        &self,
        mut held: Held,
        (source, name): (&Name, &FieldName),
        bytes: Option<usize>,
    ) -> Held {
        let names = source.as_str().len() + name.as_str().len();
        if let Some(earlier) = self.value(source, name) {
            held.fields = held.fields.saturating_sub(1);
            held.bytes = held.bytes.saturating_sub(names + bytes_of(earlier));
        }
        if let Some(bytes) = bytes {
            held.fields = held.fields.saturating_add(1);
            held.bytes = held.bytes.saturating_add(names + bytes);
        }
        held
    }

    /// The text of the field `name` of `source` with `piece` after it, when it ends at `at`: a
    /// field without a text has an empty one. Each piece makes the whole anew, so that there is
    /// room for it, and that it is no more than the `most` that it may have, is known before.
    pub(super) fn grown(
        &self,
        (source, name): (&Name, &FieldName),
        (at, piece): (usize, &LongText),
        most: usize,
    ) -> Result<LongText, Ungrown> {
        let none = LongText::default();
        let text = match self.value(source, name) {
            Some(SourceValue::Text(text)) => text,
            Some(SourceValue::Flag(_)) | None => &none,
        };
        if text.units() != at {
            return Err(Ungrown::Wrong("at", "Length"));
        }
        if text.units() + piece.units() > limits::UI_TEXT_UNITS {
            return Err(Ungrown::Wrong("text", "TooLong"));
        }
        let bytes = text.raw().len() + piece.raw().len();
        let after = self.after_one(self.held, (source, name), Some(bytes));
        // With nothing in the piece the text is the one that is there.
        let has_room = after.is_within() && (piece.units() == 0 || bytes <= most);
        let whole = has_room.then(|| text.then(piece)).flatten();
        whole.ok_or(Ungrown::NoRoom)
    }

    /// Whether there is none, and none the interface has to forget.
    pub(super) fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    /// Whether they stay within their limits once `values` of `source` are set.
    pub(super) fn fits(&self, source: &Name, values: &UiValues) -> bool {
        self.after(source, values).is_within()
    }

    /// Sets the fields of `source` that `values` gives and removes those it gives as `None`; the
    /// others stay.
    pub(super) fn set(&mut self, source: &Name, values: UiValues) {
        self.held = self.after(source, &values);
        let fields = self.sources.entry(source.clone()).or_default();
        for (name, value) in values {
            let field = fields.entry(name).or_default();
            if field.value != value {
                field.value = value;
                field.fresh = true;
                self.fresh = true;
            }
        }
        // A field that came and went before the interface heard of it leaves nothing.
        fields.retain(|_, field| field.value.is_some() || field.given);
        if fields.is_empty() {
            self.sources.remove(source);
        }
    }

    /// Whether [`Values::changed`] has something to give.
    pub(super) fn has_changed(&self) -> bool {
        self.fresh
    }

    /// Takes what changed since the last call, by source.
    pub(super) fn changed(&mut self) -> Vec<(Name, UiValues)> {
        let mut changed = Vec::new();
        if !std::mem::take(&mut self.fresh) {
            return changed;
        }
        for (source, fields) in &mut self.sources {
            let mut values = UiValues::new();
            for (name, field) in fields.iter_mut() {
                if std::mem::take(&mut field.fresh) {
                    field.given = field.value.is_some();
                    values.insert(name.clone(), field.value.clone());
                }
            }
            fields.retain(|_, field| field.value.is_some());
            if !values.is_empty() {
                changed.push((source.clone(), values));
            }
        }
        self.sources.retain(|_, fields| !fields.is_empty());
        changed
    }

    /// The interface forgets them all, and is to be told of each again. Whether it held any.
    pub(super) fn forgotten(&mut self) -> bool {
        let mut held = false;
        for fields in self.sources.values_mut() {
            for field in fields.values_mut() {
                held |= std::mem::take(&mut field.given);
                field.fresh = true;
            }
            fields.retain(|_, field| field.value.is_some());
        }
        self.sources.retain(|_, fields| !fields.is_empty());
        self.fresh = !self.sources.is_empty();
        held
    }

    /// Whether `bind` is on: a flag counts as off without a value, and with a text.
    pub(super) fn is_on(&self, bind: &Binding) -> bool {
        self.value(bind.source(), bind.field()) == Some(&SourceValue::Flag(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(name: &str) -> Name {
        Name::parse_endpoint(name).unwrap()
    }

    fn field(name: &str) -> FieldName {
        FieldName::parse(name).unwrap()
    }

    fn text(value: &str) -> Option<SourceValue> {
        Some(SourceValue::text(value).unwrap())
    }

    fn one(name: &str, value: Option<SourceValue>) -> UiValues {
        UiValues::from([(field(name), value)])
    }

    /// What `values` hold, counted again field by field.
    fn counted(values: &Values) -> Held {
        let mut held = Held::default();
        for (source, fields) in &values.sources {
            for (name, field) in fields {
                if let Some(value) = &field.value {
                    held.fields += 1;
                    held.bytes += source.as_str().len() + name.as_str().len() + bytes_of(value);
                }
            }
        }
        held
    }

    #[test]
    fn what_is_held_is_counted_as_it_changes() {
        let (agents, other) = (source("agents"), source("other"));
        let mut values = Values::default();
        let steps = [
            (&agents, one("count", text("3 agents"))),
            (&agents, one("count", text("no agent"))),
            (&other, one("count", text("another source"))),
            (&agents, one("busy", Some(SourceValue::Flag(true)))),
            (&agents, one("count", None)),
            (&agents, one("never", None)),
            (&other, one("count", Some(SourceValue::Flag(false)))),
        ];
        for (source, set) in steps {
            assert!(values.fits(source, &set));
            values.set(source, set);
            assert_eq!(values.held, counted(&values));
        }
        let held = Held {
            fields: 2,
            bytes: "agentsbusy".len() + 1 + "othercount".len() + 1,
        };
        assert_eq!(values.held, held);
    }

    #[test]
    fn the_interface_takes_what_changed_once_and_one_value_a_field() {
        let agents = source("agents");
        let mut values = Values::default();
        assert!(values.changed().is_empty());
        values.set(&agents, one("count", text("1")));
        values.set(&agents, one("count", text("2")));
        assert_eq!(
            values.changed(),
            [(agents.clone(), one("count", text("2")))]
        );
        assert!(values.changed().is_empty(), "taken");
        values.set(&agents, one("count", text("2")));
        assert!(values.changed().is_empty(), "the same value is no change");
        values.set(&agents, one("count", None));
        assert_eq!(values.changed(), [(agents.clone(), one("count", None))]);
        assert!(
            values.changed().is_empty(),
            "it is told once that it is gone"
        );
        assert!(values.sources.is_empty(), "nothing is kept of it");
    }

    #[test]
    fn a_field_that_came_and_went_before_the_interface_heard_leaves_nothing() {
        let agents = source("agents");
        let mut values = Values::default();
        values.set(&agents, one("count", text("1")));
        values.set(&agents, one("count", None));
        assert!(values.sources.is_empty());
        assert!(values.changed().is_empty());
        // One the interface has is told, though it came back and went meanwhile.
        values.set(&agents, one("count", text("1")));
        assert_eq!(values.changed().len(), 1);
        values.set(&agents, one("count", None));
        values.set(&agents, one("count", text("2")));
        values.set(&agents, one("count", None));
        assert_eq!(values.changed(), [(agents, one("count", None))]);
    }

    #[test]
    fn what_the_interface_forgets_is_told_again_but_what_was_removed() {
        let agents = source("agents");
        let mut values = Values::default();
        assert!(!values.forgotten(), "it holds nothing");
        values.set(&agents, one("count", text("1")));
        assert!(!values.forgotten(), "it has not heard of it");
        values.set(&agents, one("note", text("x")));
        assert_eq!(values.changed().len(), 1);
        values.set(&agents, one("note", None));
        assert!(values.forgotten());
        assert_eq!(values.changed(), [(agents, one("count", text("1")))]);
        assert_eq!(values.held, counted(&values));
    }

    #[test]
    fn a_flag_is_on_only_with_yes() {
        let agents = source("agents");
        let bind = Binding::parse("agents.busy").unwrap();
        let mut values = Values::default();
        assert!(!values.is_on(&bind), "no value");
        for (value, on) in [
            (Some(SourceValue::Flag(true)), true),
            (Some(SourceValue::Flag(false)), false),
            (text("true"), false),
            (None, false),
        ] {
            values.set(&agents, one("busy", value));
            assert_eq!(values.is_on(&bind), on);
        }
    }
}
