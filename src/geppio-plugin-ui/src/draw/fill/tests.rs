use std::sync::Arc;

use gpui::px;

use super::{DRAW_COST, FRAMES, Fill, Looks, NEW_COST, PATIENCE, Taken};
use crate::draw::Within;
use crate::prepared::{Piece, Prepared};
use crate::testkit::{button, column, list, piece, prepared};
use crate::values::Values;

fn looks() -> Looks {
    Looks {
        css: px(1.0),
        scale: 1.0,
        fonts: ["one".into(), "other".into()],
    }
}

/// Begins another frame in which nothing in view waits, and tells whether something past the edge
/// comes that takes so much of what is for what is new.
fn past(fill: &mut Fill, cost: usize) -> bool {
    fill.begin(looks(), Taken::No);
    comes(fill, cost)
}

fn comes(fill: &mut Fill, cost: usize) -> bool {
    let is_paid = fill.is_paid_past(0, cost);
    if is_paid {
        fill.goes_past(true);
        fill.draws(cost);
        fill.goes_past(false);
    }
    is_paid
}

/// What finds too little past the edge comes in the next frame when something came before it, and only
/// then: the first frame that adds nothing is the last.
#[test]
fn past_the_edge_goes_on_while_something_comes() {
    let mut fill = Fill::default();
    assert!(past(&mut fill, NEW_COST));
    assert!(!fill.asks(), "nothing found too little");
    assert!(past(&mut fill, NEW_COST) && !comes(&mut fill, DRAW_COST));
    assert!(fill.asks() && !fill.waits());
    assert!(!past(&mut fill, DRAW_COST + 1));
    assert!(!fill.asks(), "a whole frame was not enough");
}

/// Those frames count among the most that go on without a change.
#[test]
fn past_the_edge_does_not_go_on_for_ever() {
    let mut fill = Fill::default();
    let mut frames = 0;
    loop {
        assert!(past(&mut fill, NEW_COST) && !comes(&mut fill, DRAW_COST));
        if !fill.asks() {
            break;
        }
        frames += 1;
        assert!(frames <= FRAMES, "{frames}");
    }
    assert_eq!(frames, FRAMES);
    // Another place in view is a change.
    fill.moved();
    assert!(!past(&mut fill, DRAW_COST + 1) && past(&mut fill, NEW_COST));
    assert!(!comes(&mut fill, DRAW_COST) && fill.asks());
}

/// A tree of ten nodes and its root.
fn tree() -> Arc<Prepared> {
    let all: Vec<String> = (0..10).map(|n| button(&format!("b{n}"), "")).collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    prepared(&column("", &all))
}

fn node(tree: &Prepared, n: usize) -> &Piece {
    piece(tree, &format!("area-b{n}"))
}

/// Whether something new has its turn once the frame comes to the node `n`.
fn has_a_turn_at(fill: &mut Fill, tree: &Prepared, n: usize) -> bool {
    fill.comes_to(node(tree, n));
    fill.turn().is_some()
}

/// A fill that waited long enough goes on in another tree where it was: from that node on, new or not,
/// or from the first one after it when that one does not show.
#[test]
fn a_fill_goes_on_from_the_node_that_waits() {
    let (tree, values) = (tree(), Values::default());
    let mut fill = Fill::default();
    for shows in [true, false] {
        fill.begin(looks(), Taken::Now(&tree, &values));
        assert!(has_a_turn_at(&mut fill, &tree, 0));
        assert!(fill.leaves(node(&tree, 5)) && fill.leaves(node(&tree, 6)));
        fill.begin(looks(), Taken::AtLast(&tree, &values));
        assert!(!has_a_turn_at(&mut fill, &tree, 0) && !has_a_turn_at(&mut fill, &tree, 4));
        assert!(has_a_turn_at(&mut fill, &tree, if shows { 5 } else { 6 }));
    }
    // One that the tree does not have any more: from the top.
    let other = prepared(&column("", &[&button("c", "")]));
    fill.begin(looks(), Taken::Now(&tree, &values));
    assert!(fill.leaves(node(&tree, 5)));
    fill.begin(looks(), Taken::AtLast(&other, &values));
    assert!(fill.turn().is_some());
}

/// The rows of lists come after all the rest, wherever their list is.
#[test]
fn a_fill_goes_on_in_the_rows_of_lists_last() {
    let buttons = ["b0", "b1", "b2", "b3"].map(|own| button(own, ""));
    let [first, one, other, last] = buttons.each_ref().map(String::as_str);
    let rows = list("rows", &[("r", "", &[one, other])], "");
    let tree = prepared(&column("", &[first, &rows, last]));
    let own = |id: &str| piece(&tree, id);
    let rows = Within::of(&tree, own("area-rows"));
    let has_a_turn = |fill: &mut Fill, id: &str| {
        fill.comes_to(own(id));
        fill.turn().is_some()
    };
    let (values, mut fill) = (Values::default(), Fill::default());
    fill.begin(looks(), Taken::Now(&tree, &values));
    fill.goes_into(rows);
    assert!(fill.leaves(own("area-rows-r-b2")));
    fill.begin(looks(), Taken::AtLast(&tree, &values));
    assert!(!has_a_turn(&mut fill, "area-b0") && !has_a_turn(&mut fill, "area-b3"));
    fill.goes_into(rows);
    assert!(!has_a_turn(&mut fill, "area-rows-r-b1"));
    assert!(has_a_turn(&mut fill, "area-rows-r-b2"));
    // What was not in a row and does not show: the rows have their turn.
    fill.begin(looks(), Taken::Now(&tree, &values));
    assert!(fill.leaves(own("area-b3")));
    fill.begin(looks(), Taken::AtLast(&tree, &values));
    fill.goes_into(rows);
    assert!(has_a_turn(&mut fill, "area-rows-r-b1"));
}

/// What is out of view now is never come to: nothing had a turn in that frame, which does not count
/// among those that the next tree waits for, and the next one goes from the top. So does the one under
/// way where a person scrolled.
#[test]
fn a_fill_goes_from_the_top_when_what_waits_is_out_of_view() {
    let (tree, values) = (tree(), Values::default());
    let mut fill = Fill::default();
    fill.begin(looks(), Taken::Now(&tree, &values));
    assert!(fill.leaves(node(&tree, 7)));
    fill.begin(looks(), Taken::AtLast(&tree, &values));
    assert!(!has_a_turn_at(&mut fill, &tree, 3));
    assert!(fill.leaves(node(&tree, 3)) && fill.asks());
    for frame in 0..PATIENCE {
        assert!(!fill.is_long(), "{frame}");
        fill.begin(looks(), Taken::No);
        assert!(has_a_turn_at(&mut fill, &tree, 0));
        assert!(fill.leaves(node(&tree, 7)));
    }
    assert!(!fill.is_long());
    fill.begin(looks(), Taken::No);
    assert!(fill.is_long());

    fill.begin(looks(), Taken::Now(&tree, &values));
    assert!(fill.leaves(node(&tree, 7)));
    fill.begin(looks(), Taken::AtLast(&tree, &values));
    fill.moved();
    assert!(has_a_turn_at(&mut fill, &tree, 0));
}

/// After so many frames without a change nothing is left for a later one any more.
#[test]
fn a_fill_does_not_go_on_for_ever() {
    let tree = tree();
    let mut fill = Fill::default();
    for frame in 0..=FRAMES {
        fill.begin(looks(), Taken::No);
        assert_eq!(fill.leaves(node(&tree, 0)), frame < FRAMES, "{frame}");
    }
}
