//! The read-only Explorer model: every pure rule of folder
//! navigation, so the application only adds the operating-system calls and the drawing.
//!
//! Parts:
//! - limits and node shape ([`limits`]); the names and paths it accepts are the path
//!   authority's rules (`geppio_fs::name`, `geppio_fs::path::native`).
//! - the per-window navigation grant `DirectoryStore`, its path inspection, listing and
//!   ordering ([`sort`], [`listing`], [`store`]), and the root-only copy of it that host-side
//!   owners take ([`grant`]).
//! - the shared navigation state `ExplorerSession` ([`session`]), with its tree read by index,
//!   and what a tree drawn from it shows under a folder and what changed between two of its
//!   sessions ([`shown`]).
//! - visible rows and the roving tree keyboard ([`tree`]), the name form and rename rules
//!   ([`write`]).
//! - the write target and its revalidation ([`DirectoryStore::mutation_target`]) and the
//!   receipts ([`write`]).
//!
//! No filesystem access happens here. [`store::ExplorerFs`] is the seam where the host
//! supplies `lstat`, `realpath` and directory enumeration, and hears a listing's pages (it
//! may stop one); [`session::ExplorerBridge`] sits between the session and the grant. The differential tests in `tests/differential.rs`
//! replay `tests/fixtures/explorer.json`, the recorded expected results.

pub mod grant;
pub mod limits;
pub mod listing;
pub mod session;
pub mod shown;
pub mod sort;
pub mod store;
pub mod tree;
pub mod write;

use geppio_i18n::{Msg, TextArg};

pub use grant::RootGrant;
pub use limits::ExplorerError;
pub use session::{ExplorerBridge, ExplorerSession};
pub use store::{DirectoryStore, ExplorerFs, Flow, MutationTarget, WriteRefusal};
pub use write::{Mutation, Outcome, Receipt};

/// An opaque node identity, valid only inside the [`DirectoryStore`] that issued it.
///
/// Ids are UUID strings; they never appear in output except
/// through the serialized-children byte budget, which counts every id as
/// [`limits::ID_LENGTH`] characters. The store issues ids in order of
/// creation, so a fixture's n-th UUID is `NodeId(n)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u64);

/// What a listed entry is (`ExplorerNode['kind']`). `Blocked` is a link, hardlinked file or
/// special file: shown disabled, never traversed or opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    Directory,
    File,
    Blocked,
}

impl NodeKind {
    /// The stable spelling (`'directory' | 'file' | 'blocked'`).
    pub fn as_str(self) -> &'static str {
        match self {
            NodeKind::Directory => "directory",
            NodeKind::File => "file",
            NodeKind::Blocked => "blocked",
        }
    }
    /// The kind spelled `text`, if any.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "directory" => Some(NodeKind::Directory),
            "file" => Some(NodeKind::File),
            "blocked" => Some(NodeKind::Blocked),
            _ => None,
        }
    }
}

/// The path-free display metadata of one node (`ExplorerNode`): what the tree shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplorerNode {
    pub id: NodeId,
    /// The entry's name; empty only for the root of a volume, which has none.
    pub name: String,
    pub kind: NodeKind,
}

impl ExplorerNode {
    /// The name the Explorer shows: the entry's own name, or a generic folder name for the
    /// root of a volume.
    pub fn label(&self) -> TextArg {
        if self.name.is_empty() {
            Msg::ExplorerVolumeRoot.into()
        } else {
            self.name.as_str().into()
        }
    }
}

#[cfg(test)]
mod tests {
    use geppio_i18n::Locale;

    use super::*;

    #[test]
    fn a_volume_root_shows_a_folder_name() {
        let node = |name: &str| ExplorerNode {
            id: NodeId(1),
            name: name.to_owned(),
            kind: NodeKind::Directory,
        };
        assert_eq!(node("").label().render(Locale::PtBr), "Pasta");
        assert_eq!(node("").label().render(Locale::En), "Folder");
        assert_eq!(node("src").label(), TextArg::Plain("src".to_owned()));
    }
}
