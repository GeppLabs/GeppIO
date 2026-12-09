//! `RootGrant`: the copy of the navigation grant that host-side owners take on the
//! interface's thread and use off it when they revalidate the project folder and need nothing below it
//! (the project search, Quick Open, the terminal's start folder, the project reports).
//!
//! It holds the selected root's node alone, with the grant's generation, and answers through
//! the grant's own checks ([`DirectoryStore::folder`], [`DirectoryStore::descriptor`]), so
//! the root's answers are the whole grant's: the same identity chain revalidated, the same
//! refusals. Any other node id is stale. It lists, opens and writes nothing, and it never
//! grows: no call of it adds a node.

use super::NodeId;
use super::limits::ExplorerError;
use super::store::{DirectoryStore, ExplorerFs};

/// A copy of the grant that carries the selected root only; see the module documentation.
/// Made by [`DirectoryStore::root_grant`].
#[derive(Clone, Debug)]
pub struct RootGrant(DirectoryStore);

impl RootGrant {
    /// Wraps a grant that holds at most its root's node.
    pub(super) fn new(root_only: DirectoryStore) -> Self {
        debug_assert!(
            root_only.retained() <= usize::from(root_only.snapshot().is_some()),
            "a root-only grant holds its root's node, or nothing without a root"
        );
        Self(root_only)
    }

    /// The revalidated native path of the selected root (`folder`), exactly as the whole
    /// grant answers it; another id is stale.
    pub fn folder(&self, root: NodeId, fs: &mut impl ExplorerFs) -> Result<String, ExplorerError> {
        self.0.folder(root, fs)
    }

    /// The selected root's path and identity chain (`descriptor`): a restoration witness,
    /// never an authorization by itself.
    pub fn descriptor(&self) -> Option<(&str, &str)> {
        self.0.descriptor()
    }

    /// The generation of the grant this copy was taken from.
    pub fn generation(&self) -> u64 {
        self.0.generation()
    }
}

#[cfg(test)]
mod tests;
