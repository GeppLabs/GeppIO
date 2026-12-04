//! Node order: folders first, then the lowercase names, then the exact names, both
//! compared as UTF-16 code units (`<` on strings). Files and blocked entries share a group.

use std::cmp::Ordering;

use super::{ExplorerNode, NodeKind};
use crate::js::cmp_utf16;

/// The comparator for two `(name, kind)` pairs.
pub fn compare(a: (&str, NodeKind), b: (&str, NodeKind)) -> Ordering {
    let folder = |kind| kind == NodeKind::Directory;
    folder(b.1)
        .cmp(&folder(a.1))
        .then_with(|| cmp_utf16(&a.0.to_lowercase(), &b.0.to_lowercase()))
        .then_with(|| cmp_utf16(a.0, b.0))
}

/// Sorts `items` stably by [`compare`] of their `(name, kind)` (`Array.prototype.sort`).
pub fn sort_by_name<T>(items: &mut [T], key: impl Fn(&T) -> (&str, NodeKind)) {
    // Lexicographic `Vec<u16>` order is UTF-16 code unit order; the cached sort is stable.
    items.sort_by_cached_key(|item| {
        let (name, kind) = key(item);
        (
            kind != NodeKind::Directory,
            name.to_lowercase().encode_utf16().collect::<Vec<u16>>(),
            name.encode_utf16().collect::<Vec<u16>>(),
        )
    });
}

/// Sorts display nodes like `children.sort(orderExplorerNodes)`.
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
            ("\u{ff5a}", NodeKind::File),
            ("😀", NodeKind::File),
        ];
        sort_by_name(&mut names, |&(name, kind)| (name, kind));
        let order: Vec<_> = names.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            order,
            [
                "a-folder", "z-folder", "A.ts", "a.ts", "b.txt", "😀", "\u{ff5a}"
            ]
        );
        assert_eq!(
            compare(("a", NodeKind::File), ("B", NodeKind::Blocked)),
            Ordering::Less
        );
    }
}
