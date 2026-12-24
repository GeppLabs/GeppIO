//! What a tree drawn from an [`ExplorerSession`] shows under a folder besides the session's
//! own rows, and what changed between two sessions, folder by folder: pure reads for a view
//! that updates its tree in place instead of building it again.
//!
//! Every read walks the session's sorted maps side by side: its cost is per listed folder,
//! plus the entries of a listing whose copy differs.

use std::collections::HashMap;

use super::limits::ExplorerError;
use super::listed::rows;
use super::session::ExplorerSession;
use super::{ExplorerNode, NodeId};

pub use super::listed::Rows;

/// A line shown first under an unfolded folder, before its listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inline {
    /// The folder is listed and holds nothing.
    Empty,
    /// The folder's last listing was refused: its message and a retry. The listing before
    /// it, if any, stays below.
    Refused(ExplorerError),
}

/// What shows under unfolded folder `id`: a line of its own first, if any, then its cached
/// listing.
pub fn below(s: &ExplorerSession, id: NodeId) -> (Option<Inline>, &[ExplorerNode]) {
    let listed = s.children(id);
    let inline = match s.error_of(id) {
        Some(error) => Some(Inline::Refused(error)),
        None if listed.is_some_and(<[_]>::is_empty) => Some(Inline::Empty),
        None => None,
    };
    (inline, listed.unwrap_or_default())
}

/// What changed between two sessions of one root, folder by folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The folders folded (`false`) or unfolded (`true`), ascending.
    pub folds: Vec<(NodeId, bool)>,
    /// The folders whose rows below them differ, ascending, and how: another listing (its copy
    /// and its entries), or a refusal that came or went. A folder just unfolded is not among
    /// them: unfolding it reads its rows.
    pub relisted: Vec<(NodeId, Rows)>,
}

impl Changes {
    /// How many times the rows below the changed ones move when the folders change one by one:
    /// twice where one row goes and another comes, and not for the listing of a folder that
    /// folds, whose rows go with the fold.
    pub fn moves(&self) -> usize {
        let folds = |id: NodeId| self.folds.binary_search_by_key(&id, |fold| fold.0).is_ok();
        let relisted = self.relisted.iter().map(|&(id, rows)| match rows {
            _ if folds(id) => 0,
            Rows::One {
                gone: Some(_),
                come: Some(_),
            } => 2,
            _ => 1,
        });
        self.folds.len() + relisted.sum::<usize>()
    }

    /// Nothing changed.
    pub fn is_empty(&self) -> bool {
        self.folds.is_empty() && self.relisted.is_empty()
    }
}

/// Whether `new` shows what `old` showed: the same root, revision, unfolded folders and
/// refused folders. Only the listings of folders nobody sees may then differ.
pub fn same_view(old: &ExplorerSession, new: &ExplorerSession) -> bool {
    old.root().map(|root| root.id) == new.root().map(|root| root.id)
        && old.revision() == new.revision()
        && old.expanded().eq(new.expanded())
        && old
            .errors()
            .map(|(id, _)| id)
            .eq(new.errors().map(|(id, _)| id))
}

/// What changed from `old` to `new` (both of one root). How the rows of some folders changed may
/// be `known` already, each between the very listings that the two sessions have: those are not
/// compared again.
pub fn changes(
    old: &ExplorerSession,
    new: &ExplorerSession,
    known: &HashMap<NodeId, Rows>,
) -> Changes {
    let folds: Vec<(NodeId, bool)> = union(old.expanded(), new.expanded())
        .filter(|(_, before, after)| before != after)
        .map(|(id, _, after)| (id, after))
        .collect();
    let listed = union(
        old.listings().map(|(id, _)| id),
        new.listings().map(|(id, _)| id),
    )
    .map(|(id, _, _)| id);
    let refused = union(
        old.errors().map(|(id, _)| id),
        new.errors().map(|(id, _)| id),
    )
    .map(|(id, _, _)| id);
    let relisted = union(listed, refused)
        .map(|(id, _, _)| id)
        .filter(|id| folds.binary_search(&(*id, true)).is_err())
        .filter_map(|id| Some((id, relisted(old, new, id, known.get(&id).copied())?)))
        .collect();
    Changes { folds, relisted }
}

/// How folder `id`'s rows below it differ between two sessions; nothing when they do not. They
/// do when it is `known` how.
fn relisted(
    old: &ExplorerSession,
    new: &ExplorerSession,
    id: NodeId,
    known: Option<Rows>,
) -> Option<Rows> {
    let same = match (old.children(id), new.children(id)) {
        _ if known.is_some() => false,
        (Some(a), Some(b)) => std::ptr::eq(a, b) || a == b,
        (a, b) => a.is_none() && b.is_none(),
    };
    if same && old.error_of(id).is_some() == new.error_of(id).is_some() {
        return None;
    }
    // A line of its own before the listing comes, goes or moves the rows' places.
    let ((None, before), (None, after)) = (below(old, id), below(new, id)) else {
        return Some(Rows::Many);
    };
    Some(known.unwrap_or_else(|| rows(before, after)))
}

/// The ids of two ascending sequences, each once and ascending, with whether the first and
/// the second hold it.
fn union(
    a: impl Iterator<Item = NodeId>,
    b: impl Iterator<Item = NodeId>,
) -> impl Iterator<Item = (NodeId, bool, bool)> {
    let (mut a, mut b) = (a.peekable(), b.peekable());
    std::iter::from_fn(move || match (a.peek().copied(), b.peek().copied()) {
        (None, None) => None,
        (Some(x), Some(y)) if x == y => {
            a.next();
            b.next();
            Some((x, true, true))
        }
        (Some(x), Some(y)) if y < x => {
            b.next();
            Some((y, false, true))
        }
        (Some(x), _) => {
            a.next();
            Some((x, true, false))
        }
        (None, Some(y)) => {
            b.next();
            Some((y, false, true))
        }
    })
}

#[cfg(test)]
mod tests;
