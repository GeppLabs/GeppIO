//! The files a project remembers, found again under the current root.

use std::collections::HashMap;
use std::sync::Arc;

use geppio_fs::name as names;

use super::DirectoryStore;
use super::inspect::ExplorerFs;
use crate::explorer::limits::{DEPTH, ExplorerError};
use crate::explorer::listed::Listed;
use crate::explorer::{ExplorerNode, NodeId, NodeKind};

/// The folders listed while the files of one project are looked for: each is listed once,
/// whatever the number of files in it, and one that could not be is not asked for again.
#[derive(Debug, Default)]
pub struct Lists(HashMap<NodeId, Option<Arc<Listed>>>);

impl DirectoryStore {
    /// The lists to look for a project's files with, right after `root` was selected: that
    /// listing is one of them.
    pub fn lists(&self, root: NodeId) -> Lists {
        let selected = self.listing(root, root);
        Lists(
            selected
                .map(|listed| (root, Some(listed)))
                .into_iter()
                .collect(),
        )
    }

    /// A remembered file found again under the current root by listing each folder through
    /// [`Self::list`] (so every listing check applies), but for the folders of `lists`, listed a
    /// moment before for another file: 1 to [`DEPTH`] safe names, none of them `.git`; at each
    /// level the child with the exact name, else the only one whose case-folded name matches;
    /// every level but the last a folder and the last a file. The node's id; anything else is
    /// refused (`invalid`, `unavailable` for a listing that failed, `stale` for a name that no
    /// longer matches).
    pub fn resolve_file(
        &mut self,
        root: NodeId,
        names: &[String],
        lists: &mut Lists,
        fs: &mut impl ExplorerFs,
    ) -> Result<NodeId, ExplorerError> {
        if names.is_empty()
            || names.len() > DEPTH
            || !names
                .iter()
                .all(|name| names::shown(name).is_ok() && !names::is_git(name))
        {
            return Err(ExplorerError::Invalid);
        }
        let mut at = root;
        for (level, name) in names.iter().enumerate() {
            let listed = lists.0.entry(at);
            let children = listed.or_insert_with(|| self.list(root, at, fs).ok());
            let children = children.as_deref().ok_or(ExplorerError::Unavailable)?;
            let exact = children.iter().find(|node| node.name == *name);
            let node = exact.or_else(|| {
                let folded = name.to_lowercase();
                let same = |node: &&ExplorerNode| node.name.to_lowercase() == folded;
                let mut matching = children.iter().filter(same);
                matching.next().filter(|_| matching.next().is_none())
            });
            let expected = if level + 1 == names.len() {
                NodeKind::File
            } else {
                NodeKind::Directory
            };
            let node = node.filter(|node| node.kind == expected);
            at = node.ok_or(ExplorerError::Stale)?.id;
        }
        Ok(at)
    }
}
