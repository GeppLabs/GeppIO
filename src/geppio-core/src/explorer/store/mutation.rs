//! A write through the grant: its target, resolved from held nodes ([`MutationTarget`]), the
//! checks around the write, and a created file joining the grant.
//!
//! The target keeps its own copies of the paths and the chains it was resolved with, and each
//! step compares them, and the kinds its operation asks for, with what the grant then holds: a
//! grant that changed meanwhile refuses, and never redirects a write in progress.

use geppio_fs::name as names;
use geppio_fs::path::{MAX_UNITS as PATH, native as paths};

use super::held::Holds;
use super::{DirectoryStore, Evidence, ExplorerFs};
use crate::explorer::identity::{self, FileId};
use crate::explorer::limits::{DEPTH, ExplorerError};
use crate::explorer::write::Mutation;
use crate::explorer::{ExplorerNode, NodeId, NodeKind};

/// Why a write intent was refused before any write: an Explorer refusal, or a listed entry
/// that already has the name in any case (`ExplorerDestinationExists`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteRefusal {
    Explorer(ExplorerError),
    Exists,
}

impl From<ExplorerError> for WriteRefusal {
    fn from(error: ExplorerError) -> Self {
        WriteRefusal::Explorer(error)
    }
}

/// One bounded write intent resolved from held nodes: the folder that
/// receives the new name, the destination path and, for a rename, the file's evidence. The
/// host calls [`DirectoryStore::authorize`] before and right before the write and
/// [`DirectoryStore::verify_parent`] after it; the identities recorded here are compared
/// each time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MutationTarget {
    pub operation: Mutation,
    pub root: NodeId,
    /// The node the request named: the folder for creation, the file for a rename.
    pub node: NodeId,
    pub name: String,
    /// The folder that receives the name.
    pub parent_id: NodeId,
    pub parent: String,
    pub parent_chain: String,
    /// `join(parent, name)`.
    pub destination: String,
    /// The renamed file's path and frozen identity chain.
    pub source: Option<Evidence>,
}

impl MutationTarget {
    /// Whether `chain`, inspected at the destination after a rename the system confirmed, is
    /// the renamed file directly inside the receiving folder ([`FileId::renamed_from`]): its
    /// creation time may be another file's, which had the new name moments before.
    pub fn renamed_to(&self, chain: &str) -> bool {
        let source = self.source.as_ref();
        let own = source.and_then(|source| FileId::first_of(&source.chain));
        let found = identity::below(chain, &self.parent_chain);
        own.zip(found)
            .is_some_and(|(own, found)| found.renamed_from(own))
    }
}

impl DirectoryStore {
    /// Resolves a write intent: the node must be held by the current root; `name` must be a
    /// name the Explorer may create (`geppio_fs::name::created`) and every component of the
    /// node's path, which exists, a shown name (`geppio_fs::name::shown`) other than `.git`;
    /// creation starts from a folder, a rename from a file, in the held folder that lists it;
    /// that folder must be above [`DEPTH`] ([`ExplorerError::Depth`]); the destination stays a
    /// direct child of it.
    pub fn mutation_target(
        &self,
        root: NodeId,
        id: NodeId,
        operation: Mutation,
        name: &str,
    ) -> Result<MutationTarget, ExplorerError> {
        let held = self.held.root_named(root).and_then(|_| self.held.node(id));
        let held = held.ok_or(ExplorerError::Stale)?;
        let mut components = held.path()[paths::volume(held.path()).len()..]
            .split(paths::SEPARATOR)
            .filter(|part| !part.is_empty());
        // The new name follows the creation rule; the folders on the way exist already and
        // follow the shown rule, and none of them is `.git`.
        if names::created(name).is_err()
            || !components
                .all(|component| names::shown(component).is_ok() && !names::is_git(component))
        {
            return Err(ExplorerError::Unsupported);
        }
        if held.kind() != operation.source_kind() {
            return Err(ExplorerError::Unsupported);
        }
        let (parent, source) = if operation.renames() {
            let folder = held
                .parent()
                .and_then(|folder| self.held.node(folder))
                .filter(|folder| folder.kind() == NodeKind::Directory)
                .ok_or(ExplorerError::Stale)?;
            (folder, Some(held.into_evidence()))
        } else {
            (held, None)
        };
        if parent.depth() >= DEPTH {
            return Err(ExplorerError::Depth);
        }
        let destination = paths::join(parent.path(), name);
        if names::units(&destination) > PATH || paths::parent(&destination) != Some(parent.path()) {
            return Err(ExplorerError::Unsupported);
        }
        let parent_id = parent.id();
        let Evidence {
            path: parent,
            chain: parent_chain,
        } = parent.into_evidence();
        Ok(MutationTarget {
            operation,
            root,
            node: id,
            name: name.to_owned(),
            parent_id,
            parent,
            parent_chain,
            destination,
            source,
        })
    }

    /// The receiving folder is still the held, revalidated node: a folder with the path and
    /// the chain the target recorded.
    pub fn verify_parent(
        &self,
        target: &MutationTarget,
        fs: &mut impl ExplorerFs,
    ) -> Result<(), ExplorerError> {
        let held = self.target(target.root, target.parent_id, fs)?;
        if held.is(&target.parent, &target.parent_chain, NodeKind::Directory) {
            Ok(())
        } else {
            Err(ExplorerError::Stale)
        }
    }

    /// `authorize`: the folder is verified and listed again; no listed entry may already
    /// have the name in any case; a creation must leave room for one more node of that name
    /// under the ceiling ([`ExplorerError::Limit`]) and the byte budget
    /// ([`ExplorerError::Size`]), before anything is written; a renamed file must
    /// still be the held one; then the folder is verified again.
    pub fn authorize(
        &mut self,
        target: &MutationTarget,
        fs: &mut impl ExplorerFs,
    ) -> Result<(), WriteRefusal> {
        self.verify_parent(target, fs)?;
        let children = self.list(target.root, target.parent_id, fs)?;
        let folded = target.name.to_lowercase();
        if children
            .iter()
            .any(|entry| entry.name.to_lowercase() == folded)
        {
            return Err(WriteRefusal::Exists);
        }
        if !target.operation.renames()
            && let Some(refusal) = self.past(self.held.total().and(Holds::one(&target.name)))
        {
            return Err(refusal.into());
        }
        if let Some(source) = &target.source {
            let held = self.target(target.root, target.node, fs)?;
            if !held.is(&source.path, &source.chain, NodeKind::File) {
                return Err(ExplorerError::Stale.into());
            }
        }
        self.verify_parent(target, fs)?;
        Ok(())
    }

    /// After a confirmed creation, the new file joins the grant, at its place in the folder's
    /// listing, with the identity witnessed at creation, unless the folder changed, `chain`
    /// is not one identity followed by the folder's chain, or the grant would pass its ceiling
    /// ([`TOTAL`](crate::explorer::limits::TOTAL)) or its byte budget
    /// ([`HELD_BYTES`](crate::explorer::limits::HELD_BYTES)). A node already held under that
    /// name is reused only when it is that same file. Only the folder's own children are looked
    /// at.
    pub fn register_file(&mut self, target: &MutationTarget, chain: &str) -> Option<NodeId> {
        let folder = target.parent_id;
        if target.operation != Mutation::CreateFile
            || !self.held.node(folder).is_some_and(|held| {
                held.is(&target.parent, &target.parent_chain, NodeKind::Directory)
            })
        {
            return None;
        }
        let identity = identity::below(chain, &target.parent_chain)?;
        let mut visited = 0;
        let known = self
            .held
            .children(folder)
            .find(|(node, _)| {
                visited += 1;
                node.name == target.name
            })
            .map(|(node, frozen)| (frozen == identity && node.kind == NodeKind::File, node.id));
        self.visit(visited);
        if let Some((same, known)) = known {
            return same.then_some(known);
        }
        if self
            .past(self.held.total().and(Holds::one(&target.name)))
            .is_some()
        {
            return None;
        }
        let node = ExplorerNode {
            id: self.issue(),
            name: target.name.as_str().into(),
            kind: NodeKind::File,
        };
        let id = node.id;
        self.held.insert(folder, node, identity);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A renamed file is known by its volume and its index, in the folder that received it.
    #[test]
    fn a_renamed_file_is_known_by_its_volume_and_index() {
        let folder = "7:2:2000/7:1:1000";
        let source = |chain: &str| Evidence {
            path: r"C:\p\a.txt".to_owned(),
            chain: format!("{chain}/{folder}"),
        };
        let mut target = MutationTarget {
            operation: Mutation::RenameFile,
            root: NodeId(1),
            node: NodeId(2),
            name: "b.txt".to_owned(),
            parent_id: NodeId(1),
            parent: r"C:\p".to_owned(),
            parent_chain: folder.to_owned(),
            destination: r"C:\p\b.txt".to_owned(),
            source: Some(source("7:3:3000")),
        };
        let found = |own: &str| format!("{own}/{folder}");
        assert!(target.renamed_to(&found("7:3:3000")));
        assert!(target.renamed_to(&found("7:3:1000")), "another's creation");
        for (why, chain) in [
            ("another file", found("7:4:3000")),
            ("another volume", found("8:3:3000")),
            ("another folder", "7:3:3000/7:9:2000/7:1:1000".to_owned()),
            ("a folder more", found("7:3:3000/7:5:5000")),
            ("the folder itself", folder.to_owned()),
            ("nothing", String::new()),
        ] {
            assert!(!target.renamed_to(&chain), "{why}");
        }
        target.source = None;
        assert!(!target.renamed_to(&found("7:3:3000")), "not a rename");
    }
}
