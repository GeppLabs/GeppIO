//! GeppIO's own table of plugins ([`Pinned`]): the ids it publishes itself, and the one place
//! where the publisher `official` comes from. What a plugin writes, a folder's name or a stored
//! file never makes a plugin official; a file that names one is held against this table.
//!
//! What only a plugin of the table may write is in
//! [`parse_pinned`](crate::manifest::parse_pinned).

use alloc::borrow::ToOwned;

use crate::error::GrammarProblem;
use crate::id::{OFFICIAL_ID_PREFIX, PluginId, PluginRef, Publisher};

/// The ids of the plugins GeppIO publishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pinned(&'static [&'static str]);

impl Pinned {
    /// GeppIO's own table, the only one of a shipped build: no plugin is official yet.
    pub const GEPPIO: Pinned = Pinned(&[]);

    /// A table of a test. No other build can make one.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn testing(ids: &'static [&'static str]) -> Pinned {
        Pinned(ids)
    }

    /// The plugin `id` of this table. [`GrammarProblem::Form`] outside the grammar of an id,
    /// [`GrammarProblem::Reserved`] when its first segment is not `gepplabs` or the table does
    /// not have it.
    pub fn plugin(self, id: &str) -> Result<PluginRef, GrammarProblem> {
        PluginId::form(id)?;
        if id.split('.').next() != Some(OFFICIAL_ID_PREFIX) || !self.0.contains(&id) {
            return Err(GrammarProblem::Reserved);
        }
        Ok(PluginRef {
            publisher: Publisher::Official,
            id: PluginId::pinned(id.to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: Pinned = Pinned::testing(&["gepplabs.agents", "acme.agents", "geppio.core"]);

    #[test]
    fn only_an_id_of_the_table_is_official() {
        let plugin = TABLE.plugin("gepplabs.agents").unwrap();
        assert!(plugin.publisher.is_official());
        assert_eq!(plugin.publisher.to_string(), "official");
        assert_eq!(plugin.id.as_str(), "gepplabs.agents");
        for refused in ["gepplabs.other", "acme.agents", "geppio.core", "acme.other"] {
            let answer = TABLE.plugin(refused);
            assert_eq!(answer, Err(GrammarProblem::Reserved), "{refused}");
        }
        for malformed in ["", "gepplabs", "gepplabs.Agents", "gepplabs..agents"] {
            let answer = TABLE.plugin(malformed);
            assert_eq!(answer, Err(GrammarProblem::Form), "{malformed:?}");
        }
    }

    /// GeppIO's own table is empty until it ships a plugin of its own.
    #[test]
    fn no_plugin_is_official_yet() {
        let answer = Pinned::GEPPIO.plugin("gepplabs.agents");
        assert_eq!(answer, Err(GrammarProblem::Reserved));
        assert_eq!(Pinned::GEPPIO, Pinned(&[]));
    }
}
