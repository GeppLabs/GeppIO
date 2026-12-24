//! A write through the grant: its target, resolved from held nodes ([`MutationTarget`]), the
//! checks around the write, and what a confirmed one made or renamed taking its place in the
//! grant.
//!
//! The target keeps its own copies of the paths and the chains it was resolved with, and each
//! step compares them, and the kinds its operation asks for, with what the grant then holds: a
//! grant that changed meanwhile refuses, and never redirects a write in progress.
//!
//! The folder's change time grants nothing: every path is inspected and every identity compared
//! as without it, and the write itself never replaces anything. The time only decides whether the
//! folder must be listed: before the write ([`DirectoryStore::current`]), and after it, when the
//! listing with the new row is not proven ([`Registered::proven`]). A time that is unknown, or
//! that a write did not move, always means that it must. The time a write leaves is kept although
//! it is recent: that is the limit accepted in `docs/architecture/security.md`.

use std::sync::Arc;

use geppio_fs::name as names;
use geppio_fs::path::{MAX_UNITS as PATH, native as paths};

use super::held::Holds;
use super::{DirectoryStore, Evidence, ExplorerFs, changed};
use crate::explorer::identity::{self, FileId};
use crate::explorer::limits::{DEPTH, ExplorerError};
use crate::explorer::listed::Listed;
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
/// host calls [`DirectoryStore::authorize`] before and right before the write,
/// [`Authorized::written`] right after it, then [`DirectoryStore::verify_parent`] and
/// [`DirectoryStore::register`]; the identities recorded here are compared each time.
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

    /// The receiving folder's change time now; nothing when another folder is there.
    fn changed(&self, fs: &mut impl ExplorerFs) -> Option<u64> {
        changed(&self.parent, &self.parent_chain, fs).map(|now| now.at)
    }
}

/// The receiving folder as the last check before a write found it: its change time, when the
/// listing held for it is then known to be what it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Authorized {
    as_of: Option<u64>,
}

impl Authorized {
    /// The receiving folder as the write left it, read before anything else is done. Its time
    /// must have moved: one that a write does not move tells nothing.
    pub fn written(self, target: &MutationTarget, fs: &mut impl ExplorerFs) -> Written {
        let before = self.as_of;
        Written {
            as_of: before.and_then(|before| target.changed(fs).filter(|now| *now != before)),
        }
    }
}

/// The receiving folder right after a write ([`Authorized::written`]): the change time the write
/// left, when the folder was then known to hold what was listed and what the write made.
/// Nothing is known by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Written {
    as_of: Option<u64>,
}

impl Written {
    /// The time the write left, while it is still the folder's.
    fn still(self, target: &MutationTarget, fs: &mut impl ExplorerFs) -> Option<u64> {
        self.as_of.filter(|at| target.changed(fs) == Some(*at))
    }
}

/// What a confirmed write is in the grant ([`DirectoryStore::register`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registered {
    /// The node: a new one, or the renamed file's own.
    pub id: NodeId,
    /// The folder's listing with it, as the grant now holds it.
    pub listing: Arc<Listed>,
    /// Whether that listing is known to be all that the folder holds. Otherwise the folder is to
    /// be listed again, where the node keeps its id.
    pub proven: bool,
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

    /// Whether the listing held for the receiving folder is still what the folder holds: the
    /// folder's change time is the one the listing is known as of. The folder is verified before
    /// it is asked for its time ([`Self::verify_parent`]), which would be asked through a link
    /// above it. Otherwise, a folder never listed, one that is refused and a file system without
    /// such times included, the host lists the folder before [`Self::authorize`], so that the
    /// write is checked against what is there now.
    pub fn current(&self, target: &MutationTarget, fs: &mut impl ExplorerFs) -> bool {
        self.verify_parent(target, fs).is_ok() && self.known(target, fs).is_some()
    }

    /// The receiving folder's change time now, when the listing held for it is known as of that
    /// very time.
    fn known(&self, target: &MutationTarget, fs: &mut impl ExplorerFs) -> Option<u64> {
        let as_of = self.held.listed(target.parent_id)?.as_of()?;
        target.changed(fs).filter(|now| *now == as_of)
    }

    /// `authorize`: the folder is verified; it must be listed ([`ExplorerError::Stale`]
    /// otherwise: this lists nothing, see [`Self::current`]); no listed entry may already
    /// have the name in any case; a renamed file must still be the held one; what the write
    /// makes must fit under the ceiling ([`ExplorerError::Limit`]) and the byte budget
    /// ([`ExplorerError::Size`]) before anything is written ([`Self::after`]); then the folder
    /// is verified again and its change time read.
    pub fn authorize(
        &self,
        target: &MutationTarget,
        fs: &mut impl ExplorerFs,
    ) -> Result<Authorized, WriteRefusal> {
        self.verify_parent(target, fs)?;
        let children = self.held.listing(target.parent_id);
        let children = children.ok_or(ExplorerError::Stale)?;
        let folded = target.name.to_lowercase();
        if children
            .iter()
            .any(|entry| entry.name.to_lowercase() == folded)
        {
            return Err(WriteRefusal::Exists);
        }
        if let Some(source) = &target.source {
            let held = self.target(target.root, target.node, fs)?;
            if !held.is(&source.path, &source.chain, NodeKind::File) {
                return Err(ExplorerError::Stale.into());
            }
        }
        if let Some(refusal) = self.limits().past(self.after(target)) {
            return Err(refusal.into());
        }
        self.verify_parent(target, fs)?;
        Ok(Authorized {
            as_of: self.known(target, fs),
        })
    }

    /// What the grant holds once `target` is written: one node more, or, for the held file a
    /// rename names, its new name in the place of the one it leaves.
    fn after(&self, target: &MutationTarget) -> Holds {
        let left = match &target.source {
            Some(source) => Holds::one(paths::basename(&source.path)),
            None => Holds::default(),
        };
        let total = self.held.total().without(left);
        total.and(Holds::one(&target.name))
    }

    /// After a confirmed write, what it made joins the grant at its place in the folder's
    /// listing, under a new id, and a file it renamed moves to its new place there under its
    /// own id: each with the identity witnessed at the destination (`chain`). Only the folder's
    /// own children are looked at.
    ///
    /// Nothing changes when the grant no longer holds the folder as the target recorded it, or
    /// never listed it; when `chain` is not one
    /// identity followed by the folder's chain; when the grant would pass its ceiling
    /// ([`TOTAL`](crate::explorer::limits::TOTAL)) or its byte budget
    /// ([`HELD_BYTES`](crate::explorer::limits::HELD_BYTES)); when the renamed file is not held
    /// any more as the target recorded it, or `chain` is another file's
    /// ([`MutationTarget::renamed_to`]); or when a node is held under the new name, unless it is
    /// the very thing a creation made, which is then the answer.
    ///
    /// The folder's new listing is proven ([`Registered::proven`]) when the time the write left
    /// (`written`) is known and is still the folder's.
    pub fn register(
        &mut self,
        target: &MutationTarget,
        chain: &str,
        written: Written,
        fs: &mut impl ExplorerFs,
    ) -> Option<Registered> {
        let folder = target.parent_id;
        let parent = self.held.node(folder)?;
        if !parent.is(&target.parent, &target.parent_chain, NodeKind::Directory) {
            return None;
        }
        let identity = identity::below(chain, &target.parent_chain)?;
        let kind = target.operation.made_kind();
        // A rename: the grant must hold the very file.
        if target.operation.renames() {
            let source = target.source.as_ref()?;
            let held = self.held.node(target.node)?;
            let same = held.is(&source.path, &source.chain, NodeKind::File);
            if !same || held.parent() != Some(folder) || !target.renamed_to(chain) {
                return None;
            }
        }
        let mut visited = 0;
        let known = self
            .held
            .children(folder)
            .find(|(node, _)| {
                visited += 1;
                node.name == target.name
            })
            .map(|(node, frozen)| (frozen == identity && node.kind == kind, node.id));
        self.visit(visited);
        if let Some((same, id)) = known {
            let made = same && !target.operation.renames();
            let listing = self.held.listing(folder)?.clone();
            return made.then_some(Registered {
                id,
                listing,
                proven: false,
            });
        }
        if self.limits().past(self.after(target)).is_some() {
            return None;
        }
        let id = if target.operation.renames() {
            target.node
        } else {
            self.issue()
        };
        let node = ExplorerNode {
            id,
            name: target.name.as_str().into(),
            kind,
        };
        let as_of = written.still(target, fs);
        let listing = self.held.place(folder, node, identity, as_of)?;
        Some(Registered {
            id,
            listing,
            proven: as_of.is_some(),
        })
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
