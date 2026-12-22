//! Which folder lists a node, without an entry per node: ids are issued in order, so the ids a
//! folder lists form few runs of consecutive numbers, and [`Places`] keeps one entry per run.
//!
//! A run is a hint: it says where to look, and only the folder's own listing
//! ([`Listed::position`]) says that it lists the node, which is what [`Places::find`] asks. So
//! a wrong run could make a node unknown, never place it where it is not listed. No two folders
//! list one id: an id is issued once, for an entry of one folder.

use std::collections::BTreeMap;

use super::NodeId;
use super::listed::Listed;

/// The last id of a run, whose first is its key in [`Places`], and the folder that lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    last: NodeId,
    folder: NodeId,
}

/// The folder of every listed node, by runs of ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Places(BTreeMap<NodeId, Run>);

impl Places {
    /// The folder that lists `id`, its listing, which `listing_of` gives, and the node's place
    /// there.
    pub(super) fn find<'a>(
        &self,
        id: NodeId,
        listing_of: impl FnOnce(NodeId) -> Option<&'a Listed>,
    ) -> Option<(NodeId, &'a Listed, usize)> {
        let folder = self.folder_of(id)?;
        let listing = listing_of(folder)?;
        Some((folder, listing, listing.position(id)?))
    }

    /// The folder that may list `id`; no other one does.
    fn folder_of(&self, id: NodeId) -> Option<NodeId> {
        let (_, run) = self.0.range(..=id).next_back()?;
        (id <= run.last).then_some(run.folder)
    }

    /// Places the nodes of `listing`, which `folder` now lists.
    pub(super) fn insert(&mut self, folder: NodeId, listing: &Listed) {
        for (first, last) in listing.runs() {
            debug_assert!(
                self.0
                    .range(..=last)
                    .next_back()
                    .is_none_or(|(_, run)| run.last < first),
                "no two folders list one id"
            );
            self.0.insert(first, Run { last, folder });
        }
    }

    /// Forgets the nodes of `listing`, the one `folder` had when they were placed.
    pub(super) fn remove(&mut self, folder: NodeId, listing: &Listed) {
        for (first, _) in listing.runs() {
            if self.0.get(&first).is_some_and(|run| run.folder == folder) {
                self.0.remove(&first);
            }
        }
    }

    /// How many ids the runs cover (the `test-support` feature).
    #[cfg(feature = "test-support")]
    pub(super) fn covered(&self) -> usize {
        let ids = |(first, run): (&NodeId, &Run)| run.last.0 - first.0 + 1;
        self.0.iter().map(ids).sum::<u64>() as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explorer::{ExplorerNode, NodeKind};

    fn listed(ids: impl IntoIterator<Item = u64>) -> Listed {
        let node = |id: u64| ExplorerNode {
            id: NodeId(id),
            name: format!("f{id}").into(),
            kind: NodeKind::File,
        };
        Listed::new(ids.into_iter().map(node).collect())
    }

    /// The folder of each id from 0 to 20.
    fn folders(places: &Places) -> Vec<Option<u64>> {
        (0..=20)
            .map(|id| places.folder_of(NodeId(id)).map(|folder| folder.0))
            .collect()
    }

    /// What [`folders`] should answer: each folder with the ids it lists.
    fn expected(listings: &[(u64, &[u64])]) -> Vec<Option<u64>> {
        (0..=20)
            .map(|id| {
                let mut lists = listings.iter().filter(|(_, ids)| ids.contains(&id));
                lists.next().map(|(folder, _)| *folder)
            })
            .collect()
    }

    /// A listing that loses entries in its middle splits its run; one that gets new entries
    /// takes a run of its own for them; ids between two runs of a folder may be another's.
    #[test]
    fn runs_split_and_join_as_the_listing_changes() {
        let mut places = Places::default();
        let root = NodeId(1);
        let first = listed(2..=8);
        places.insert(root, &first);
        assert_eq!(places.0.len(), 1, "a first listing is one run");
        assert_eq!(folders(&places), expected(&[(1, &[2, 3, 4, 5, 6, 7, 8])]));
        // Folder 3 lists 9 to 11.
        let inner = listed(9..=11);
        places.insert(NodeId(3), &inner);
        // The root loses 4 and 7 and gets 13 and 14: four runs of its own.
        places.remove(root, &first);
        let second = listed([2, 3, 5, 6, 8, 13, 14]);
        places.insert(root, &second);
        assert_eq!(places.0.len(), 1 + 4);
        let both: &[(u64, &[u64])] = &[(1, &[2, 3, 5, 6, 8, 13, 14]), (3, &[9, 10, 11])];
        assert_eq!(folders(&places), expected(both));
        // Folder 3 goes, then the root's nodes.
        places.remove(NodeId(3), &inner);
        assert_eq!(folders(&places), expected(&both[..1]));
        places.remove(root, &second);
        assert_eq!(places, Places::default());
    }

    /// A run alone answers nothing: the folder it names must have a listing, and the listing
    /// the node.
    #[test]
    fn a_node_is_found_only_where_its_folder_lists_it() {
        let mut places = Places::default();
        places.insert(NodeId(1), &listed(2..=4));
        let (whole, without) = (listed(2..=4), listed([2, 4]));
        let find = |listing: Option<&Listed>, id| {
            let found = places.find(NodeId(id), |folder| listing.filter(|_| folder == NodeId(1)));
            found.map(|(folder, _, at)| (folder.0, at))
        };
        assert_eq!(find(Some(&whole), 3), Some((1, 1)));
        assert_eq!(find(Some(&without), 3), None, "its folder lists it no more");
        assert_eq!(find(None, 3), None, "its folder has no listing");
        assert_eq!(find(Some(&whole), 5), None, "no run has it");
    }

    /// Forgetting a listing touches its own folder's runs alone.
    #[test]
    fn another_folder_s_run_is_left_alone() {
        let mut places = Places::default();
        places.insert(NodeId(1), &listed(2..=4));
        let before = places.clone();
        places.remove(NodeId(9), &listed(2..=4));
        assert_eq!(places, before);
    }
}
