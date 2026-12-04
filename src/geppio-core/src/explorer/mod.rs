//! The read-only Explorer model: every pure rule of folder
//! navigation, so the application only adds the operating-system calls and the drawing.
//!
//! Parts:
//! - limits, name rules and node shape ([`limits`], [`names`]).
//! - the per-window navigation grant `DirectoryStore`, its path inspection, listing and
//!   ordering ([`paths`], [`sort`], [`listing`], [`store`]).
//! - the shared navigation state `ExplorerSession` ([`session`]).
//! - visible rows and the roving tree keyboard ([`tree`]), the name form and rename rules
//!   ([`write`]).
//! - the write target and its revalidation ([`DirectoryStore::mutation_target`]) and the
//!   receipts ([`write`]).
//!
//! No filesystem access happens here. [`store::ExplorerFs`] is the seam where the host
//! supplies `lstat`, `realpath` and directory enumeration; [`session::ExplorerBridge`] sits
//! between the session and the grant. The differential tests in `tests/differential.rs`
//! replay `tests/fixtures/explorer.json`, the recorded expected results.

pub mod limits;
pub mod listing;
pub mod names;
pub mod paths;
pub mod session;
pub mod sort;
pub mod store;
pub mod tree;
pub mod write;

pub use limits::ExplorerError;
pub use session::{ExplorerBridge, ExplorerSession};
pub use store::{DirectoryStore, ExplorerFs, MutationTarget, WriteRefusal};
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
    pub name: String,
    pub kind: NodeKind,
}
