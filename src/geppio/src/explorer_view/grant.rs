//! The navigation grant between two operations: the open root, which the window's other
//! features revalidate, and the files the application itself replaced, which the grant then
//! holds as the files they are now. While an operation holds the grant only the project's folder
//! is known, to name what is inside it.
//!
//! A write that ends while an operation holds the grant waits here, in order, and the grant
//! hears of it before its next operation. The operation in flight may have listed the new file
//! already: the grant then holds no file as the write found it, and nothing changes.
//!
//! What another program changed comes here too, between two operations: the grant takes it first
//! ([`ExplorerUi::adopt`]), then what shows it ([`super::disk`]).

use geppio_core::explorer::follow::Millis;
use geppio_core::explorer::{Adopted, Found, NodeId, RootGrant};

use super::ExplorerUi;
use crate::document_fs::Evidence;
use crate::explorer_fs::Held;
use crate::explorer_took::Part;
use crate::workbench::Workbench;

/// A file the application put in the place of another: its path, and the identity chains of
/// the one it replaced and of the one there now.
#[derive(Debug)]
pub(super) struct Replaced {
    path: String,
    before: String,
    after: String,
}

impl ExplorerUi {
    /// The navigation grant and the memory, while no operation holds them.
    pub(crate) fn held(&self) -> Option<&Held> {
        self.held.as_ref()
    }

    /// The grant and the memory for an operation, unless one holds them. The grant has heard of
    /// every file replaced until now, and its project's folder stays known without it.
    pub(super) fn take_held(&mut self) -> Option<Held> {
        self.tell_replaced();
        let held = self.held.take()?;
        self.away = descriptor_of(&held);
        Some(held)
    }

    /// Tells the grant, if no operation holds it, of the files replaced since it last heard.
    fn tell_replaced(&mut self) {
        let Some(held) = self.held.as_mut() else {
            return;
        };
        for file in self.replaced.drain(..) {
            held.store
                .file_replaced(&file.path, &file.before, &file.after);
        }
    }

    /// The selected root's native folder, while no operation holds the grant.
    pub fn root_folder(&self) -> Option<String> {
        Some(self.root_descriptor()?.0)
    }

    /// The open project's id and folder, also while an operation holds the grant. It only says
    /// whether a file the application wrote is inside the project; it opens nothing.
    pub(crate) fn project_place(&self) -> Option<(NodeId, String)> {
        let (root, folder, _) = self.project_known()?;
        Some((root, folder))
    }

    /// [`Self::project_place`] with the folder's frozen identity chain, which says which folder is
    /// to be watched.
    pub(crate) fn project_known(&self) -> Option<(NodeId, String, String)> {
        let root = self.session.root()?.id;
        let place = match &self.held {
            Some(held) => descriptor_of(held),
            None => self.away.clone(),
        };
        let (folder, chain) = place?;
        Some((root, folder, chain))
    }

    /// The grant takes what looks `found`, with the time each took, and says what came of it
    /// ([`geppio_core::explorer::DirectoryStore::adopt`]). While an operation holds the grant
    /// nothing is taken.
    pub(crate) fn adopt(&mut self, found: &mut Vec<(Found, Millis)>) -> Vec<(Adopted, Millis)> {
        let Some(held) = self.held.as_mut() else {
            return Vec::new();
        };
        let found = found.drain(..);
        let adopted = found.map(|(found, took)| (held.store.adopt(found), took));
        self.tree.took().time(Part::Found, || adopted.collect())
    }

    /// The selected root's native folder and frozen identity chain, while no operation
    /// holds the grant (the Git operations revalidate both).
    pub fn root_descriptor(&self) -> Option<(String, String)> {
        self.held.as_ref().and_then(descriptor_of)
    }

    /// What the terminal's start, search, Quick Open and the reports revalidate
    /// (`startupDirectory`): `None` while an operation holds the grant; otherwise the open
    /// root, if any, as its id and a copy of the grant that carries the root only, with the
    /// grant's generation, to revalidate the folder off the UI thread.
    pub fn terminal_grant(&self) -> Option<Option<(NodeId, RootGrant)>> {
        let held = self.held.as_ref()?;
        Some(
            self.session
                .root()
                .map(|root| (root.id, held.store.root_grant())),
        )
    }
}

/// The native folder and the frozen identity chain of the root that `held` has, if any.
fn descriptor_of(held: &Held) -> Option<(String, String)> {
    let (path, chain) = held.store.descriptor()?;
    Some((path.to_owned(), chain.to_owned()))
}

impl Workbench {
    /// A confirmed write left the file `now` in the place of the one whose identity chain was
    /// `before` (`None`: there was none, or none the write knew). The tree keeps the file's row
    /// and opens it as before; no folder is listed.
    pub(crate) fn explorer_file_replaced(&mut self, before: Option<&str>, now: &Evidence) {
        let Some(before) = before else {
            return;
        };
        self.explorer.replaced.push(Replaced {
            path: now.path.clone(),
            before: before.to_owned(),
            after: now.chain.clone(),
        });
        // Told now when it can be, so the files that wait are never more than the saves made
        // during one operation.
        self.explorer.tell_replaced();
    }
}
