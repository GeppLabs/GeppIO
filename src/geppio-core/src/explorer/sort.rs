//! Node order: folders first, then the names in the order of user-visible lists
//! ([`crate::order`]). Files and blocked entries share a group.

use std::cmp::Ordering;

use super::{ExplorerNode, NodeKind};
use crate::order::{compare_names, name_key};

/// The comparator for two `(name, kind)` pairs.
pub fn compare(a: (&str, NodeKind), b: (&str, NodeKind)) -> Ordering {
    let folder = |kind| kind == NodeKind::Directory;
    folder(b.1)
        .cmp(&folder(a.1))
        .then_with(|| compare_names(a.0, b.0))
}

/// Sorts `items` stably by [`compare`] of their `(name, kind)`.
pub fn sort_by_name<T>(items: &mut [T], key: impl Fn(&T) -> (&str, NodeKind)) {
    items.sort_by_cached_key(|item| {
        let (name, kind) = key(item);
        (kind != NodeKind::Directory, name_key(name))
    });
}

/// Sorts display nodes by [`compare`].
pub fn sort_nodes(nodes: &mut [ExplorerNode]) {
    sort_by_name(nodes, |node| (node.name.as_str(), node.kind));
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
}
