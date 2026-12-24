//! A folder's listing, held once: the grant, the session and the session's copies share it.
//!
//! It carries what the interface may know, ids, names and kinds, and nothing else: an identity,
//! a native path or a chain never enters it. It never changes once made: a folder listed again
//! with a difference has another listing.

use std::ops::Deref;
use std::sync::Arc;

use super::{ExplorerNode, NodeId};

/// The entries of a folder in display order, found by index and by id. It reads as a slice of
/// nodes.
#[derive(Debug)]
pub struct Listed {
    nodes: Box<[ExplorerNode]>,
    /// The positions in `nodes`, by ascending node id.
    by_id: Box<[u32]>,
}

impl Listed {
    /// The listing of `nodes`, which are in display order, each with an id of its own.
    pub(super) fn new(nodes: Vec<ExplorerNode>) -> Self {
        let nodes = nodes.into_boxed_slice();
        // Far more positions than the nodes a grant may hold.
        let mut by_id: Box<[u32]> = (0..=u32::MAX).zip(nodes.iter()).map(|(at, _)| at).collect();
        by_id.sort_unstable_by_key(|&at| nodes[at as usize].id);
        Self { nodes, by_id }
    }

    /// [`Self::new`], ready to be shared.
    pub fn shared(nodes: Vec<ExplorerNode>) -> Arc<Self> {
        Arc::new(Self::new(nodes))
    }

    /// Where the folder lists `id`, if it does.
    pub fn position(&self, id: NodeId) -> Option<usize> {
        let found = self
            .by_id
            .binary_search_by_key(&id, |&at| self.nodes[at as usize].id)
            .ok()?;
        Some(self.by_id[found] as usize)
    }

    /// The bytes its entries and their positions take, without the names.
    #[cfg(test)]
    pub(super) fn fixed_bytes(&self) -> usize {
        let Self { nodes, by_id } = self;
        size_of_val(&**nodes) + size_of_val(&**by_id)
    }

    /// The ids it lists, ascending.
    fn ids(&self) -> impl Iterator<Item = NodeId> {
        self.by_id.iter().map(|&at| self.nodes[at as usize].id)
    }

    /// The ids it lists and `other` does not, ascending. Both are read once, side by side.
    pub(super) fn without(&self, other: &Self) -> impl Iterator<Item = NodeId> {
        let mut others = other.ids().peekable();
        self.ids().filter(move |id| {
            while others.next_if(|next| next < id).is_some() {}
            others.peek() != Some(id)
        })
    }

    /// The longest runs of consecutive ids it lists, ascending, each as its first and its last
    /// id. Ids are issued in order, so a folder's first listing is one run.
    pub(super) fn runs(&self) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
        let mut ids = self.ids().map(|id| id.0).peekable();
        std::iter::from_fn(move || {
            let first = ids.next()?;
            let mut last = first;
            while let Some(next) = ids.next_if(|&next| Some(next) == last.checked_add(1)) {
                last = next;
            }
            Some((NodeId(first), NodeId(last)))
        })
    }
}

impl Deref for Listed {
    type Target = [ExplorerNode];
    fn deref(&self) -> &[ExplorerNode] {
        &self.nodes
    }
}

/// The same entries, with the same ids, in the same order.
impl PartialEq for Listed {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes
    }
}

impl Eq for Listed {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explorer::NodeKind;

    fn listed(ids: &[u64]) -> Listed {
        let node = |id: &u64| ExplorerNode {
            id: NodeId(*id),
            name: format!("f{id}").into(),
            kind: NodeKind::File,
        };
        Listed::new(ids.iter().map(node).collect())
    }

    #[test]
    fn every_id_is_found_at_its_place_and_no_other_is() {
        let listing = listed(&[9, 3, 4, 12, 5]);
        for (at, node) in listing.iter().enumerate() {
            assert_eq!(listing.position(node.id), Some(at));
        }
        for absent in [0, 1, 2, 6, 8, 10, 11, 13, u64::MAX] {
            assert_eq!(listing.position(NodeId(absent)), None, "{absent}");
        }
        assert_eq!(listed(&[]).position(NodeId(1)), None);
    }

    #[test]
    fn what_another_listing_lacks_is_found_whatever_the_display_order() {
        let without = |ids: &[u64], other: &[u64]| -> Vec<u64> {
            let (listing, other) = (listed(ids), listed(other));
            listing.without(&other).map(|id| id.0).collect()
        };
        assert_eq!(without(&[9, 3, 12, 5, 4], &[4, 20, 9, 1]), [3, 5, 12]);
        assert_eq!(without(&[2, 1], &[]), [1, 2]);
        assert!(without(&[2, 1], &[1, 2, 3]).is_empty());
        assert!(without(&[5], &[1, 2, 5]).is_empty());
        assert!(without(&[], &[1]).is_empty());
    }

    #[test]
    fn runs_are_the_longest_ones_whatever_the_display_order() {
        let runs = |ids: &[u64]| -> Vec<(u64, u64)> {
            listed(ids).runs().map(|(a, b)| (a.0, b.0)).collect()
        };
        assert!(runs(&[]).is_empty());
        assert_eq!(runs(&[7]), [(7, 7)]);
        assert_eq!(runs(&[4, 2, 3, 5]), [(2, 5)]);
        assert_eq!(runs(&[9, 3, 4, 12, 5]), [(3, 5), (9, 9), (12, 12)]);
        assert_eq!(runs(&[u64::MAX, u64::MAX - 1]), [(u64::MAX - 1, u64::MAX)]);
    }
}
