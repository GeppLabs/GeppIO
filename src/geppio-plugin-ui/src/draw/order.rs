//! Where a node comes in a frame.
//!
//! What scrolls asks for what is in view of it once it has its place: a `scroll` that is laid flat for
//! its parts, and a list for its rows. So these come after the rest of the area, one `scroll` or list
//! after the other as the tree has them, and the lists in such a `scroll` after its parts. A list is in
//! no other one, and such a `scroll` neither in another one nor in a list.

use geppio_plugin_api::view::kind::Kind;

use crate::prepared::{Piece, Prepared};

/// What asks for what is drawn now: the `scroll` that is laid flat or the list, and then the list in
/// that `scroll`. Each is one more than its place in the tree, and zero is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Within(u32, u32);

impl Within {
    /// What `own` asks for, and what is in it but for what something else in it asks for.
    pub(crate) fn of(tree: &Prepared, own: &Piece) -> Within {
        let mut within = Within::default();
        let mut next = Some(own);
        while let Some(piece) = next {
            if piece.is_long() || piece.kind() == Kind::List {
                within = Within(piece.place() + 1, within.0);
            }
            next = tree.around(piece);
        }
        within
    }
}

/// Where a node comes: by what asks for it, and then as the tree has it. A block of a written text
/// comes by its number in that.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Order(Within, u32, u64);

impl Order {
    /// That of `own`, which is drawn `within` this.
    pub(super) fn at(within: Within, own: &Piece) -> Order {
        Order(within, own.place(), 0)
    }

    /// The same of the block of this number in it.
    pub(super) fn block(self, number: u64) -> Order {
        Order(self.0, self.1, number)
    }

    /// The same of `other`, in the block that this one is of.
    pub(super) fn moved_to(self, other: Order) -> Order {
        other.block(self.2)
    }

    /// That of `own`, a node of `tree`.
    pub(super) fn of(tree: &Prepared, own: &Piece) -> Order {
        let around = tree.around(own);
        let within = around.map_or_else(Within::default, |own| Within::of(tree, own));
        Order::at(within, own)
    }
}

#[cfg(test)]
mod tests {
    use super::Order;
    use crate::testkit::{column, list, prepared, scroll, text};

    /// The nodes of a tree come as a frame draws them.
    #[test]
    fn what_scrolls_comes_after_the_rest() {
        let one = |key: &str| text(key, "x", "");
        let many: Vec<String> = (0..70).map(|n| one(&format!("m{n}"))).collect();
        let inner = list("inner", &[("r", "", &[&one("in")])], "");
        let mut held: Vec<&str> = many.iter().map(String::as_str).collect();
        let below = one("below");
        held.extend([inner.as_str(), below.as_str()]);
        let rows = |key: &str, own: &str| list(key, &[("r", "", &[&one(own)])], "");
        let (first, last) = (rows("first", "a"), rows("last", "z"));
        let (short, long) = (scroll("short", &[&one("s")]), scroll("long", &held));
        let tree = prepared(&column("", &[&first, &long, &short, &last, &one("under")]));
        let mut all: Vec<_> = tree.nodes().collect();
        all.sort_by_key(|own| Order::of(&tree, own));
        let ids = all.iter().map(|own| own.id().to_string());
        let texts = ids.filter(|id| !id.contains("-m") || id.ends_with("-m0"));
        let named: Vec<String> = texts.collect();
        assert_eq!(
            named[named.len() - 14..],
            [
                "area-long",
                "area-short",
                "area-s",
                "area-last",
                "area-under",
                "area-first-r",
                "area-first-r-a",
                "area-m0",
                "area-inner",
                "area-below",
                "area-inner-r",
                "area-inner-r-in",
                "area-last-r",
                "area-last-r-z",
            ]
        );
    }
}
