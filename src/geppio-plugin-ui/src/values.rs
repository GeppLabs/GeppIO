//! What a plugin set for its texts and flags to bind to (`ui.values`), as its areas draw it.
//!
//! The thread that hears of a change makes the next [`Values`] and hands it over; what draws from
//! one never sees it change. Each text is worked out when it is set, in the two forms a place may
//! ask for, so a change costs one text whatever the size of the trees that show it. A text that a tree
//! shows as a formatted one is read besides, in turns ([`crate::written`]).

use std::collections::BTreeMap;
use std::iter::zip;
use std::sync::Arc;

use geppio_plugin_api::bind::{Binding, FieldName};
use geppio_plugin_api::id::Name;
use geppio_plugin_api::protocol::{SourceValue, UiValues};
use geppio_plugin_api::view::{Lines, LongText};

use crate::words::Words;
use crate::written::{Place, Read, Reads};

/// The fields of one source, shared by every [`Values`] made since they last changed: what a place
/// shows of each, and the whole of a text.
type Fields = Arc<BTreeMap<FieldName, (Value, Option<LongText>)>>;

/// The values of a plugin's sources.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Values {
    sources: BTreeMap<Name, Fields>,
    read: BTreeMap<Place, Arc<Read>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Flag(bool),
    Text { one: Words, many: Words },
}

impl Value {
    fn of(value: &SourceValue) -> (Value, Option<LongText>) {
        match value {
            SourceValue::Flag(on) => (Value::Flag(*on), None),
            SourceValue::Text(text) => {
                let many = Words::set(text, Lines::Many);
                // Only a line feed tells the two apart.
                let one = if many.text().contains('\n') {
                    Words::set(text, Lines::One)
                } else {
                    many.clone()
                };
                (Value::Text { one, many }, Some(text.clone()))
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

    /// The whole of the text bound to `bind`, as it was written.
    pub(crate) fn raw(&self, bind: &Binding) -> Option<&Arc<str>> {
        let fields = self.sources.get(bind.source())?;
        fields.get(bind.field())?.1.as_ref().map(LongText::raw)
    }

    /// What was read of the text at `place`.
    pub(crate) fn read(&self, place: &Place) -> Option<&Arc<Read>> {
        self.read.get(place)
    }

    /// These with `read`; none when they have it already.
    pub(crate) fn with_read(&self, read: BTreeMap<Place, Arc<Read>>) -> Option<Values> {
        let same = self.read.len() == read.len()
            && zip(&self.read, &read)
                .all(|((had, was), (own, is))| had == own && Arc::ptr_eq(was, is));
        (!same).then(|| Values {
            sources: self.sources.clone(),
            read,
        })
    }

    /// Whether any of `reads` has another value in `other`, or another thing was read of one of
    /// `written`. A source that nothing was set in since is the same one in both, and its fields are not
    /// looked at.
    pub(crate) fn differs(&self, other: &Values, reads: &[Binding], written: &Reads) -> bool {
        let read = |values: &Values, place| values.read(place).map(Arc::as_ptr);
        let mut written = written.iter();
        if written.any(|place| read(self, place) != read(other, place)) {
            return true;
        }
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
    source?.get(field).map(|(value, _)| value)
}

#[cfg(test)]
mod tests;
