//! The window's project: the one grant on its open folder, and what the parts of the window ask
//! about both.
//!
//! - **The grant is lent, never shared.** An operation of the Explorer takes it away
//!   ([`Project::lend`]) and brings it back ([`Project::give_back`]). Until then there is nothing
//!   here to copy, so nobody else gets one. What stays opens nothing: the folder's path, which says
//!   whether a file is inside it, and its identities, for the watch ([`Project::folder`]).
//! - **Who asks gets a copy that holds the folder alone** ([`Project::grant`]), with the id that
//!   the grant itself has for it: a folder that is opened again has another id. The copy looks at
//!   the folder on the disk at each use.
//! - **Who waits for it is woken when it is back** ([`wait()`]), and looks again.
//! - **Nothing comes back in silence.** What an operation leaves, and a file that was written
//!   outside one, is a [`Told`], which the window tells its parts at once.
//! - **A project of the list is a matter of its own.** The folder is open before it is registered,
//!   and it may never be, so [`Project::id`] can be asked and nobody waits for it.
//!
//! This is plain state that the window owns: whoever is told something is a part of the window, and
//! hears of it in the same update.
use std::mem;

use geppio_core::explorer::store::Released;
use geppio_core::explorer::{DirectoryStore, ExplorerNode, NodeId, RootGrant};
use geppio_core::projects::ProjectId;
use geppio_fs::path::native::names_below;

mod disk;
mod wait;

pub use disk::DiskChange;
pub use wait::wait;

/// What the window tells its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "the parts of the window wait to be told"]
pub enum Told {
    /// An operation of the Explorer ended and the grant is back.
    Settled {
        /// It wrote in the project.
        mutation: bool,
        /// What it changed on the disk, for Git.
        disk: Option<DiskChange>,
    },
    /// A file was written outside an operation; `None`: outside the project.
    DiskChanged(Option<DiskChange>),
}

/// The open folder. It opens nothing.
#[derive(Clone, Copy)]
pub struct Folder<'a> {
    pub root: &'a ExplorerNode,
    pub path: &'a str,
    /// The identities of the folder and of those above it, as it was opened.
    pub chain: &'a str,
}

/// A file that the application put in the place of another, by the identities of both.
struct Replaced {
    path: String,
    before: String,
    now: String,
}

enum Grant {
    Here(DirectoryStore),
    /// An operation has it; the folder that was open when it began, with its path and identities.
    Lent(Option<(ExplorerNode, String, String)>),
}

/// The project of one window.
pub struct Project {
    grant: Grant,
    /// The files that were replaced since the grant last heard, in order. The operation that has it
    /// may have listed a new file already: the grant then holds no file as the write found it, and
    /// nothing changes.
    replaced: Vec<Replaced>,
    /// The id in the list of projects of the folder that was last registered.
    registered: Option<(NodeId, ProjectId)>,
    waiting: wait::Waiting,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            grant: Grant::Here(DirectoryStore::new()),
            replaced: Vec::new(),
            registered: None,
            waiting: wait::Waiting::default(),
        }
    }
}

impl Project {
    /// The grant itself, for the Explorer; `None` while an operation has it.
    pub fn store(&self) -> Option<&DirectoryStore> {
        match &self.grant {
            Grant::Here(store) => Some(store),
            Grant::Lent(_) => None,
        }
    }

    /// [`Self::store`], for what the Explorer changes at once, without the disk.
    pub fn store_mut(&mut self) -> Option<&mut DirectoryStore> {
        match &mut self.grant {
            Grant::Here(store) => Some(store),
            Grant::Lent(_) => None,
        }
    }

    /// Whether an operation has the grant.
    pub fn is_lent(&self) -> bool {
        matches!(self.grant, Grant::Lent(_))
    }

    /// The grant for an operation, unless another one has it. It has heard of every file replaced
    /// until now.
    pub fn lend(&mut self) -> Option<DirectoryStore> {
        self.tell_replaced();
        let folder = self.folder();
        let folder = folder.map(|it| (it.root.clone(), it.path.to_owned(), it.chain.to_owned()));
        match mem::replace(&mut self.grant, Grant::Lent(folder)) {
            Grant::Here(store) => Some(store),
            Grant::Lent(_) => None,
        }
    }

    /// The operation ended: the grant is as it left it. `written` are the files it wrote in the
    /// project, if it wrote at all, by their names from the folder; `refreshed`: it listed the
    /// folders again.
    pub fn give_back(
        &mut self,
        store: DirectoryStore,
        written: Option<Vec<String>>,
        refreshed: bool,
    ) -> Told {
        self.back(store);
        Told::Settled {
            mutation: written.is_some(),
            disk: DiskChange::by_explorer(written, refreshed),
        }
    }

    /// The same for an operation that another one took the place of: no folder is open then. What
    /// the grant held is for the caller to drop off the interface's thread. While the grant is here
    /// it is another one, and stays.
    pub fn give_up(&mut self, mut store: DirectoryStore) -> (Released, Told) {
        let released = store.revoke_releasing();
        self.back(store);
        let told = Told::Settled {
            mutation: false,
            disk: None,
        };
        (released, told)
    }

    /// The grant is here again. What comes while one is here was not lent: it ends here, and the
    /// one that is here stays.
    fn back(&mut self, store: DirectoryStore) {
        if self.is_lent() {
            self.grant = Grant::Here(store);
            self.look_again();
        }
    }

    /// Who waits for the grant looks again: it is back, or the window changed in a way that ends
    /// what they wait for.
    pub fn look_again(&self) {
        self.waiting.wake();
    }

    /// What a part of the window revalidates off the interface's thread: `None` while an operation
    /// has the grant; otherwise the open folder, if any, by its id, with a copy of the grant that
    /// holds that folder alone.
    pub fn grant(&self) -> Option<Option<(NodeId, RootGrant)>> {
        let store = self.store()?;
        Some(store.snapshot().map(|root| (root.id, store.root_grant())))
    }

    /// The open folder's path and identities, while no operation has the grant.
    pub fn descriptor(&self) -> Option<(String, String)> {
        let (path, chain) = self.store()?.descriptor()?;
        Some((path.to_owned(), chain.to_owned()))
    }

    /// The open folder, also while an operation has the grant: to say which files are inside it,
    /// and which folder is to be watched.
    pub fn folder(&self) -> Option<Folder<'_>> {
        match &self.grant {
            Grant::Here(store) => {
                let (path, chain) = store.descriptor()?;
                let root = store.snapshot()?;
                Some(Folder { root, path, chain })
            }
            Grant::Lent(folder) => {
                let (root, path, chain) = folder.as_ref()?;
                Some(Folder { root, path, chain })
            }
        }
    }

    /// The open folder's id and the names from it to the file at `path`, when it is inside.
    pub fn inside(&self, path: &str) -> Option<(NodeId, Vec<String>)> {
        let folder = self.folder()?;
        Some((folder.root.id, names_below(folder.path, path)?))
    }

    /// A confirmed write left the file at `path`, with the identities `now`, in the place of the
    /// one with `before` (`None`: there was none, or none the write knew). The grant hears of it
    /// now, or before its next operation; no folder is listed.
    pub fn file_written(&mut self, path: &str, before: Option<&str>, now: &str) -> Told {
        if let Some(before) = before {
            self.replaced.push(Replaced {
                path: path.to_owned(),
                before: before.to_owned(),
                now: now.to_owned(),
            });
            // Told now when it can be, so the files that wait are never more than the writes made
            // during one operation.
            self.tell_replaced();
        }
        self.disk_changed(path)
    }

    /// What a write to the file at `path` changed, one whose outcome nobody knows included.
    pub fn disk_changed(&self, path: &str) -> Told {
        Told::DiskChanged(self.inside(path).map(|(_, names)| DiskChange::Paths {
            names: vec![names.join("/")],
            written: false,
        }))
    }

    fn tell_replaced(&mut self) {
        let Grant::Here(store) = &mut self.grant else {
            return;
        };
        for file in self.replaced.drain(..) {
            store.file_replaced(&file.path, &file.before, &file.now);
        }
    }

    /// The registration of the folder `root` ended, which gave the window the project `id`, if any.
    /// It says nothing of a folder that was opened since.
    pub fn registered(&mut self, root: NodeId, id: Option<ProjectId>) {
        if self.folder().is_some_and(|folder| folder.root.id == root) {
            self.registered = id.map(|id| (root, id));
        }
    }

    /// The open folder's project in the list; `None` while it is not registered.
    pub fn id(&self) -> Option<&ProjectId> {
        let open = self.folder()?.root.id;
        let registered = self.registered.as_ref();
        registered.and_then(|(root, id)| (*root == open).then_some(id))
    }

    /// The project's name, as written: that of its folder.
    pub fn name(&self) -> Option<&str> {
        Some(self.folder()?.root.name.as_str())
    }
}

#[cfg(test)]
mod tests;
