//! The read-only Explorer model: every pure rule of folder
//! navigation, so the application only adds the operating-system calls and the drawing.
//!
//! Parts:
//! - limits and node shape ([`limits`]); the names and paths it accepts are the path
//!   authority's rules (`geppio_fs::name`, `geppio_fs::path::native`).
//! - the per-window navigation grant `DirectoryStore`, its path inspection, listing and
//!   ordering ([`sort`], [`listing`], [`store`]), the native identities it compares
//!   ([`FileId`]), and the root-only copy of it that host-side owners take ([`grant`]).
//! - a folder's listing and its names, which the grant and the session share ([`Listed`],
//!   [`EntryName`]), and which folder lists a node (`places`).
//! - the shared navigation state `ExplorerSession` ([`session`]), with its tree read by index,
//!   and what a tree drawn from it shows under a folder and what changed between two of its
//!   sessions ([`shown`]).
//! - visible rows and the roving tree keyboard ([`tree`]), the name form and rename rules
//!   ([`write`]).
//! - the write target and its revalidation ([`DirectoryStore::mutation_target`]) and the
//!   receipts ([`write`]).
//! - the look at a folder that another program may have changed, which needs no grant
//!   ([`DirectoryStore::look`]), what is heard of such a folder ([`Names`]), and when a folder that
//!   shows is looked at ([`follow`]).
//!
//! No filesystem access happens here. [`store::ExplorerFs`] is the seam where the host
//! supplies `lstat`, `realpath`, directory enumeration and when a folder last changed, and
//! hears a listing's pages (it may stop one); [`session::ExplorerBridge`] sits between the
//! session and the grant. The
//! recorded-result tests (`tests/recorded/explorer/`) replay `tests/cases/explorer.json`
//! against `tests/golden/explorer.json`.

pub mod follow;
pub mod grant;
mod identity;
pub mod limits;
mod listed;
pub mod listing;
mod name;
pub mod names;
mod places;
pub mod session;
pub mod shown;
pub mod sort;
pub mod store;
pub mod tree;
pub mod write;

use geppio_i18n::{Msg, TextArg};

pub use grant::RootGrant;
pub use identity::FileId;
pub use limits::ExplorerError;
pub use listed::Listed;
pub use name::EntryName;
pub use names::Names;
pub use session::{ExplorerBridge, ExplorerSession, News};
pub use store::{
    Adopted, Authorized, Changed, DirectoryStore, ExplorerFs, Flow, Found, Look, MutationTarget,
    Refusal, Refused, Registered, Relisted, SameAs, WriteRefusal, Written,
};
pub use write::{Mutation, Outcome, Receipt};

/// An opaque node identity, valid only inside the [`DirectoryStore`] that issued it.
///
/// Ids never appear in output. The store issues ids in order of creation, so a fixture's
/// n-th id is `NodeId(n)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u64);

/// What a listed entry is (`ExplorerNode['kind']`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    Directory,
    File,
    /// A link, hardlinked file or special file: shown disabled, never traversed or opened.
    Blocked,
    /// An entry that the system gives no access to, so that nothing proves what it is: shown
    /// disabled by its name, never traversed or opened.
    Unavailable,
}

impl NodeKind {
    /// The stable spelling (`'directory' | 'file' | 'blocked' | 'unavailable'`).
    pub fn as_str(self) -> &'static str {
        match self {
            NodeKind::Directory => "directory",
            NodeKind::File => "file",
            NodeKind::Blocked => "blocked",
            NodeKind::Unavailable => "unavailable",
        }
    }
    /// The kind spelled `text`, if any.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "directory" => Some(NodeKind::Directory),
            "file" => Some(NodeKind::File),
            "blocked" => Some(NodeKind::Blocked),
            "unavailable" => Some(NodeKind::Unavailable),
            _ => None,
        }
    }
}

/// The path-free display metadata of one node (`ExplorerNode`): what the tree shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplorerNode {
    pub id: NodeId,
    /// The entry's name; empty only for the root of a volume, which has none.
    pub name: EntryName,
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
            name: name.into(),
            kind: NodeKind::Directory,
        };
        assert_eq!(node("").label().render(Locale::PtBr), "Pasta");
        assert_eq!(node("").label().render(Locale::En), "Folder");
        assert_eq!(node("src").label(), TextArg::Plain("src".to_owned()));
    }
}
