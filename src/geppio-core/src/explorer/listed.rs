//! A folder's listing, held once: the grant, the session and the session's copies share it.
//!
//! It carries what the interface may know, ids, names and kinds, and nothing else: an identity,
//! a native path or a chain never enters it. It never changes once made: a folder listed again
//! with a difference has another listing, and how its rows changed is told from the two ([`Rows`]).

use std::ops::Deref;
use std::sync::Arc;

use super::{ExplorerNode, NodeId, NodeKind, sort};

/// The entries of a folder in display order, found by index and by id. It reads as a slice of
/// nodes.
#[derive(Debug)]
pub struct Listed {
    nodes: Box<[ExplorerNode]>,
    /// The positions in `nodes`, by ascending node id.
    by_id: Box<[u32]>,
    /// The ids it lists, exactly: the longest runs of consecutive ones, ascending, each as its
    /// first and its last id. Ids are issued in order, so they are few, and one for a folder's
    /// first listing.
    runs: Box<[(NodeId, NodeId)]>,
}

impl Listed {
    /// The listing of `nodes`, which are in display order, each with an id of its own.
    pub(super) fn new(nodes: Vec<ExplorerNode>) -> Self {
        let nodes = nodes.into_boxed_slice();
        // Far more positions than the nodes a grant may hold.
        let mut by_id: Box<[u32]> = (0..=u32::MAX).zip(nodes.iter()).map(|(at, _)| at).collect();
        by_id.sort_unstable_by_key(|&at| nodes[at as usize].id);
        let runs = runs(&nodes, &by_id);
        Self { nodes, by_id, runs }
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
        let Self {
            nodes,
            by_id,
            // Few, and not counted ([`super::limits::NODE_BYTES`]).
            runs: _,
        } = self;
        size_of_val(&**nodes) + size_of_val(&**by_id)
    }

    /// The ids it lists and `other` does not, ascending. The runs of the two are read once, side
    /// by side, and no entry is: it costs what went, whatever stays.
    pub(super) fn without(&self, other: &Self) -> Vec<NodeId> {
        let mut gone = Vec::new();
        let mut others = other.runs().peekable();
        for (first, last) in self.runs() {
            let mut at = first.0;
            loop {
                while others.next_if(|(_, end)| end.0 < at).is_some() {}
                match others.peek() {
                    // The other one lists the ids from here to the end of its run as well.
                    Some(&(from, to)) if from.0 <= at => {
                        if to >= last {
                            break;
                        }
                        at = to.0 + 1;
                    }
                    next => {
                        let end = next.map_or(last.0, |(from, _)| last.0.min(from.0 - 1));
                        gone.extend((at..=end).map(NodeId));
                        if end == last.0 {
                            break;
                        }
                        at = end + 1;
                    }
                }
            }
        }
        gone
    }

    /// The longest runs of consecutive ids it lists, ascending, each as its first and its last
    /// id.
    pub(super) fn runs(&self) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
        self.runs.iter().copied()
    }

    /// The folders it lists, which come before the files.
    pub(super) fn folders(&self) -> impl Iterator<Item = NodeId> + '_ {
        let is_folder = |node: &&ExplorerNode| node.kind == NodeKind::Directory;
        self.nodes.iter().take_while(is_folder).map(|node| node.id)
    }

    /// Moves the ids past `issued` on by `by`. They were given to entries of this listing before
    /// anybody shared it, and the grant issued the same ones to others meanwhile. Returns how many
    /// entries that is: the others are not looked at.
    pub(super) fn renumber(&mut self, issued: u64, by: u64) -> usize {
        if by == 0 {
            return 0;
        }
        let moved = &self.by_id[self.first_past(issued)..];
        for &at in moved {
            self.nodes[at as usize].id.0 += by;
        }
        // A run may go on past the last id issued: it is two from now on.
        let runs = self.runs.iter().flat_map(|&(first, last)| {
            let kept = (first.0 <= issued).then(|| (first, NodeId(last.0.min(issued))));
            let moved = |id: u64| NodeId(id + by);
            let new = (last.0 > issued).then(|| (moved(first.0.max(issued + 1)), moved(last.0)));
            kept.into_iter().chain(new)
        });
        self.runs = runs.collect();
        moved.len()
    }

    /// The places of the entries whose id is past `issued`, by ascending id.
    pub(super) fn past(&self, issued: u64) -> impl ExactSizeIterator<Item = usize> + Clone {
        let past = &self.by_id[self.first_past(issued)..];
        past.iter().map(|&at| at as usize)
    }

    /// Where in `by_id` the ids past `issued` begin.
    fn first_past(&self, issued: u64) -> usize {
        self.by_id
            .partition_point(|&at| self.nodes[at as usize].id.0 <= issued)
    }

    /// Whether it lists `name`, in any letter case.
    pub(super) fn has(&self, name: &str) -> bool {
        sort::has(&self.nodes, name)
    }
}

/// The longest runs of consecutive ids of `nodes`, whose positions by ascending id are `by_id`.
fn runs(nodes: &[ExplorerNode], by_id: &[u32]) -> Box<[(NodeId, NodeId)]> {
    let mut runs: Vec<(NodeId, NodeId)> = Vec::new();
    for &at in by_id {
        let id = nodes[at as usize].id;
        match runs.last_mut() {
            Some((_, last)) if last.0.checked_add(1) == Some(id.0) => *last = id,
            _ => runs.push((id, id)),
        }
    }
    runs.into_boxed_slice()
}

/// How a folder's rows below it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    /// One row, the others being the same in the same order: the row `gone` went, then one
    /// came at `come`, its index in the new listing; at least one of the two. Both for a row
    /// that moved or that changed where it is, as a renamed file's does.
    One {
        gone: Option<NodeId>,
        come: Option<usize>,
    },
    /// Anything else: the folder's rows are to be read again.
    Many,
}

/// How the rows of the listing `before` became those of `after`, which differs.
pub(super) fn rows(before: &[ExplorerNode], after: &[ExplorerNode]) -> Rows {
    let head = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let (gone, come) = (&before[head..], &after[head..]);
    let tail = gone.iter().rev().zip(come.iter().rev());
    let tail = tail.take_while(|(a, b)| a == b).count();
    let (gone, come) = (&gone[..gone.len() - tail], &come[..come.len() - tail]);
    let last = head + come.len().saturating_sub(1);
    match (gone, come) {
        ([], [_]) => Rows::One {
            gone: None,
            come: Some(head),
        },
        ([row], []) => Rows::One {
            gone: Some(row.id),
            come: None,
        },
        // The first of the rows that differ went to the end of them, or changed.
        ([row, rest @ ..], [others @ .., _]) if rest == others => Rows::One {
            gone: Some(row.id),
            come: Some(last),
        },
        // Or the last of them went to their start.
        ([rest @ .., row], [_, others @ ..]) if rest == others => Rows::One {
            gone: Some(row.id),
            come: Some(head),
        },
        _ => Rows::Many,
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
            listing.without(&other).iter().map(|id| id.0).collect()
        };
        assert_eq!(without(&[9, 3, 12, 5, 4], &[4, 20, 9, 1]), [3, 5, 12]);
        assert_eq!(without(&[2, 1], &[]), [1, 2]);
        assert!(without(&[2, 1], &[1, 2, 3]).is_empty());
        assert!(without(&[5], &[1, 2, 5]).is_empty());
        assert!(without(&[], &[1]).is_empty());
        const MAX: u64 = u64::MAX;
        assert_eq!(without(&[MAX, MAX - 1, 1], &[MAX - 1]), [1, MAX]);
        assert_eq!(without(&[MAX, MAX - 1, 1], &[]), [1, MAX - 1, MAX]);
        // Every pair of sets of the ids 1 to 6, each listed in one order and in the other.
        let set = |bits: u64| (1..=6).filter(move |id| bits & (1 << id) != 0);
        for (a, b) in (0..128 * 128)
            .step_by(2)
            .map(|pair| (pair / 128, pair % 128))
        {
            let (up, down): (Vec<u64>, Vec<u64>) = (set(a).collect(), set(b).rev().collect());
            let left: Vec<u64> = set(a & !b).collect();
            assert_eq!(without(&up, &down), left, "{up:?} without {down:?}");
        }
    }

    /// The ids that are kept stay, the others move together, and every reading by id follows.
    #[test]
    fn the_ids_nobody_had_yet_move_past_those_issued_meanwhile() {
        // 7 was the last id issued: 8, 9 and 10 are this listing's own guess.
        let mut listing = listed(&[9, 3, 7, 10, 8, 4]);
        assert_eq!(listing.renumber(7, 5), 3);
        let ids: Vec<u64> = listing.iter().map(|node| node.id.0).collect();
        assert_eq!(ids, [14, 3, 7, 15, 13, 4], "each entry stays in its place");
        for (at, node) in listing.iter().enumerate() {
            assert_eq!(listing.position(node.id), Some(at));
        }
        let runs: Vec<_> = listing.runs().map(|(a, b)| (a.0, b.0)).collect();
        assert_eq!(runs, [(3, 4), (7, 7), (13, 15)]);
        assert_eq!(listing.position(NodeId(8)), None);
        // Whatever ids it has, the runs are the ones of the ids that it ends with.
        for ids in [
            &[2, 3][..],
            &[8, 9],
            &[7, 8],
            &[1, 3, 5, 9],
            &[5, 6, 7, 8, 12],
            &[],
        ] {
            let past = ids.iter().filter(|id| **id > 7).count();
            for by in 1..3 {
                let mut listing = listed(ids);
                assert_eq!(listing.renumber(7, by), past, "{ids:?}");
                let expected = super::runs(&listing.nodes, &listing.by_id);
                assert_eq!(listing.runs, expected, "{ids:?} by {by}");
            }
        }
        assert_eq!(listed(&[8]).renumber(7, 0), 0, "nothing was issued");
    }

    /// A name is found in any case, a folder's and a file's, and no other one is.
    #[test]
    fn a_name_is_found_in_any_case_among_folders_and_files() {
        let node = |(id, name, kind): (u64, &str, NodeKind)| ExplorerNode {
            id: NodeId(id),
            name: name.into(),
            kind,
        };
        let listing = Listed::new(
            [
                (2, "Docs", NodeKind::Directory),
                (7, "src", NodeKind::Directory),
                (5, "a.txt", NodeKind::File),
                (3, "B.txt", NodeKind::Blocked),
                (4, "b.txt", NodeKind::File),
                (6, "\u{c9}.md", NodeKind::Unavailable),
            ]
            .map(node)
            .to_vec(),
        );
        for there in [
            "docs",
            "DOCS",
            "Src",
            "A.TXT",
            "b.txt",
            "B.TXT",
            "\u{e9}.md",
        ] {
            assert!(listing.has(there), "{there}");
        }
        for absent in [
            "", "doc", "docs.", "a", "c.txt", "z", "..", r"src\x", "e.md",
        ] {
            assert!(!listing.has(absent), "{absent}");
        }
        assert!(!listed(&[]).has("a"));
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
