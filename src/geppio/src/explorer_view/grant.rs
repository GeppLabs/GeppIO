//! What an operation of the Explorer takes with it: the grant, which the window's project has
//! ([`geppio_app_core::project`]), and the Explorer's memory of the remembered project.
//!
//! What another program changed comes here too, between two operations: the grant takes it first
//! ([`ExplorerUi::adopt`]), then what shows it ([`super::disk`]).

use geppio_app_core::project::Project;
use geppio_core::explorer::follow::Millis;
use geppio_core::explorer::{Adopted, Found};

use super::ExplorerUi;
use crate::explorer_fs::Held;
use crate::explorer_took::Part;

impl ExplorerUi {
    /// The grant of `project` and the memory for an operation, unless another one has the grant.
    pub(super) fn take(&self, project: &mut Project) -> Option<Held> {
        let store = project.lend()?;
        let memory = self.memory.clone();
        Some(Held { store, memory })
    }

    /// The grant of `project` takes what looks `found`, with the time each took, and says what came
    /// of it ([`geppio_core::explorer::DirectoryStore::adopt`]). While an operation has the grant
    /// nothing is taken.
    pub(crate) fn adopt(
        &mut self,
        project: &mut Project,
        found: &mut Vec<(Found, Millis)>,
    ) -> Vec<(Adopted, Millis)> {
        let Some(store) = project.store_mut() else {
            return Vec::new();
        };
        let found = found.drain(..);
        let adopted = found.map(|(found, took)| (store.adopt(found), took));
        self.tree.took().time(Part::Found, || adopted.collect())
    }
}
