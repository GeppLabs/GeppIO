//! Node order: folders first, then the names in the order of user-visible lists
//! ([`crate::order`]). Everything but a folder is in one group.

use std::borrow::Cow;
use std::cmp::Ordering;

use super::{ExplorerNode, NodeKind};
use crate::order::{compare_names, folded};

/// The comparator for two `(name, kind)` pairs.
pub fn compare(a: (&str, NodeKind), b: (&str, NodeKind)) -> Ordering {
    let folder = |kind| kind == NodeKind::Directory;
    folder(b.1)
        .cmp(&folder(a.1))
        .then_with(|| compare_names(a.0, b.0))
}

/// What a name is found by in this order: its group, folders first, and its folded text.
fn place(name: &str, kind: NodeKind) -> (bool, Cow<'_, str>) {
    (kind != NodeKind::Directory, folded(name))
}

/// Whether one of `nodes`, which are in this order, has `name`, in any letter case.
pub(super) fn has(nodes: &[ExplorerNode], name: &str) -> bool {
    [NodeKind::Directory, NodeKind::File]
        .into_iter()
        .any(|kind| {
            let wanted = place(name, kind);
            let at = nodes.partition_point(|node| place(&node.name, node.kind) < wanted);
            nodes
                .get(at)
                .is_some_and(|node| place(&node.name, node.kind) == wanted)
        })
}

/// Sorts `items` stably by [`compare`] of their `(name, kind)`. Each name is folded once, and
/// copied only when that changes it: a folder may hold very many.
pub fn sort_by_name<T>(items: &mut [T], key: impl Fn(&T) -> (&str, NodeKind)) {
    let keys: Vec<((bool, Cow<'_, str>), &str)> = items
        .iter()
        .map(|item| {
            let (name, kind) = key(item);
            (place(name, kind), name)
        })
        .collect();
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by(|&a, &b| keys[a].cmp(&keys[b]));
    drop(keys);
    let mut places = vec![0; order.len()];
    for (place, item) in order.into_iter().enumerate() {
        places[item] = place;
    }
    // Each swap puts one item in its place, where it stays.
    for at in 0..places.len() {
        while places[at] != at {
            let place = places[at];
            items.swap(at, place);
            places.swap(at, place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_first_then_folded_then_exact() {
        let mut names = vec![
            ("b.txt", NodeKind::File),
            ("A.ts", NodeKind::File),
            ("z-folder", NodeKind::Directory),
            ("a-folder", NodeKind::Directory),
            ("a.ts", NodeKind::Blocked),
            ("😀", NodeKind::File),
            ("\u{ff5a}", NodeKind::File),
        ];
        sort_by_name(&mut names, |&(name, kind)| (name, kind));
        let order: Vec<_> = names.iter().map(|(name, _)| *name).collect();
        // Code point order: U+FF5A before the astral U+1F600.
        assert_eq!(
            order,
            [
                "a-folder", "z-folder", "A.ts", "a.ts", "b.txt", "\u{ff5a}", "😀"
            ]
        );
        assert_eq!(
            compare(("a", NodeKind::File), ("B", NodeKind::Blocked)),
            Ordering::Less
        );
    }

    /// Every item goes to its place, whatever the places they had, and items that tie keep the
    /// order they came in.
    #[test]
    fn many_items_sort_like_the_comparator_and_ties_stay_in_order() {
        const PARTS: [&str; 6] = ["a", "B", "b", "\u{e9}", "Z", "0"];
        let mut items: Vec<(String, NodeKind, usize)> = (0..600)
            .map(|n| {
                // A walk over the pairs of parts that comes back to each of them many times.
                let (first, second) = (PARTS[n * 7 % 6], PARTS[n / 5 % 6]);
                let kind = if n % 11 == 0 {
                    NodeKind::Directory
                } else {
                    NodeKind::File
                };
                (format!("{first}{second}"), kind, n)
            })
            .collect();
        let mut expected = items.clone();
        expected.sort_by(|a, b| compare((&a.0, a.1), (&b.0, b.1)));
        sort_by_name(&mut items, |(name, kind, _)| (name, *kind));
        assert_eq!(items, expected);
        sort_by_name(&mut Vec::<(String, NodeKind)>::new(), |(name, kind)| {
            (name, *kind)
        });
    }
}
