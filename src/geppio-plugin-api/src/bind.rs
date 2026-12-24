//! Where a value the plugin sets while it runs is shown: a [`Binding`] names a field of one of
//! the plugin's own sources, `"<source>.<field>"`.

use alloc::borrow::ToOwned;
use alloc::string::String;
use core::fmt;

use serde::{Serialize, Serializer};

use crate::error::GrammarProblem;
use crate::id::{Name, segment};

/// A field of a source: one segment, 1 to 32 bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldName(String);

impl FieldName {
    /// Reads a field's name.
    pub fn parse(text: &str) -> Result<FieldName, GrammarProblem> {
        if !segment(text) {
            return Err(GrammarProblem::Form);
        }
        Ok(FieldName(text.to_owned()))
    }

    /// The name's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A field of one of the plugin's own sources. The source follows the grammar of an endpoint's
/// name, so none is ever named `geppio` or `geppio.*`: that prefix is where sources of the
/// host's own will live.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Binding {
    source: Name,
    field: FieldName,
}

impl Binding {
    /// Reads `<source>.<field>`, split at the last dot.
    pub fn parse(text: &str) -> Result<Binding, GrammarProblem> {
        let (source, field) = text.rsplit_once('.').ok_or(GrammarProblem::Form)?;
        Ok(Binding {
            field: FieldName::parse(field)?,
            source: Name::parse_endpoint(source)?,
        })
    }

    /// The source.
    pub fn source(&self) -> &Name {
        &self.source
    }

    /// The field.
    pub fn field(&self) -> &FieldName {
        &self.field
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.source, self.field.0)
    }
}

impl Serialize for Binding {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests;
