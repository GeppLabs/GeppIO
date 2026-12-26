//! What a plugin set for its texts and flags to bind to (`ui.values`), as its areas draw it.
//!
//! The thread that hears of a change makes the next [`Values`] and hands it over; what draws from
//! one never sees it change. Each text is worked out when it is set, in the two forms a place may
//! ask for, so a change costs one text whatever the size of the trees that show it.

use std::collections::BTreeMap;
use std::sync::Arc;

use geppio_plugin_api::bind::{Binding, FieldName};
use geppio_plugin_api::id::Name;
use geppio_plugin_api::protocol::{UiValue, UiValues};
use geppio_plugin_api::view::Lines;

use crate::words::Words;

/// The fields of one source, shared by every [`Values`] made since they last changed.
type Fields = Arc<BTreeMap<FieldName, Value>>;

/// The values of a plugin's sources.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Values {
    sources: BTreeMap<Name, Fields>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Flag(bool),
    Text { one: Words, many: Words },
}

impl Value {
    fn of(value: &UiValue) -> Value {
        match value {
            UiValue::Flag(on) => Value::Flag(*on),
            UiValue::Text(data) => {
                let many = Words::data(data, Lines::Many);
                // Only a line feed tells the two apart.
                let one = if many.text().contains('\n') {
                    Words::data(data, Lines::One)
                } else {
                    many.clone()
                };
                Value::Text { one, many }
            }
        }
    }
}

impl Values {
    /// These, after `changes` to the fields of each source.
    #[must_use]
    pub fn with(&self, changes: &BTreeMap<Name, UiValues>) -> Values {
        let mut next = self.clone();
        for (source, changes) in changes {
            let fields = next.sources.entry(source.clone()).or_default();
            let held = Arc::make_mut(fields);
            for (field, value) in changes {
                match value {
                    Some(value) => drop(held.insert(field.clone(), Value::of(value))),
                    None => drop(held.remove(field)),
                }
            }
            if held.is_empty() {
                next.sources.remove(source);
            }
        }
        next
    }

    /// Whether the flag bound to `bind` is on. One that was not set, or was set to a text, is off.
    pub(crate) fn flag(&self, bind: &Binding) -> bool {
        matches!(self.value(bind), Some(Value::Flag(true)))
    }

    /// The text bound to `bind`, for a place of so many lines. One that was not set, or was set to
    /// a flag, is none.
    pub(crate) fn text(&self, bind: &Binding, lines: Lines) -> Option<&Words> {
        match (self.value(bind)?, lines) {
            (Value::Text { one, .. }, Lines::One) => Some(one),
            (Value::Text { many, .. }, Lines::Many) => Some(many),
            (Value::Flag(_), _) => None,
        }
    }

    /// Whether any of `reads` has another value in `other`. A source that nothing was set in since
    /// is the same one in both, and its fields are not looked at.
    pub(crate) fn differs(&self, other: &Values, reads: &[Binding]) -> bool {
        reads
            .chunk_by(|one, next| one.source() == next.source())
            .any(|of_one| {
                let Some(source) = of_one.first().map(Binding::source) else {
                    return false;
                };
                let (own, next) = (self.sources.get(source), other.sources.get(source));
                if own.map(Arc::as_ptr) == next.map(Arc::as_ptr) {
                    return false;
                }
                let mut fields = of_one.iter().map(Binding::field);
                fields.any(|field| value(own, field) != value(next, field))
            })
    }

    fn value(&self, bind: &Binding) -> Option<&Value> {
        value(self.sources.get(bind.source()), bind.field())
    }
}

fn value<'a>(source: Option<&'a Fields>, field: &FieldName) -> Option<&'a Value> {
    source?.get(field)
}

#[cfg(test)]
mod tests;
