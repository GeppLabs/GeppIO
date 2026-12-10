//! Counted work: what replacing a node's children asks of the host and builds in the next
//! frame, in a tree of 100,000 rows as in one of 1,000; what each step of a scroll asks; type-
//! ahead answered from the host's index; and an idle tree that asks for no frame.
use std::time::Duration;

use gpui::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, point, px};

use super::TreeState;
use super::tests_host::{Host, Listed, choose, cursor, open};
use crate::list::{OVERSCAN, RowKey};
use crate::testing::ViewTest;

/// What the tree asked of the host since the last reading: the questions about its
/// hierarchy, the render calls, the rows built, and the names and descriptions read.
#[derive(Debug, PartialEq, Eq)]
struct Work {
    asked: usize,
    renders: usize,
    built: usize,
    names: usize,
    described: usize,
}

fn work(nodes: &Listed) -> Work {
    Work {
        asked: nodes.nodes.asked.replace(0),
        renders: nodes.nodes.renders.replace(0),
        built: nodes.built.replace(0),
        names: nodes.names.replace(0),
        described: nodes.described.replace(0),
    }
}

/// What a replacement asked, when the frame after it built `rows` rows.
fn replaced(asked: usize, rows: usize) -> Work {
    Work {
        asked,
        renders: 1,
        built: rows,
        names: rows,
        described: rows,
    }
}

/// The key of the view's top row.
fn top(view: &ViewTest<Host>) -> Option<RowKey> {
    view.read(|h, _| {
        let top = h.state.list().visible_range().start;
        h.state.row(top).map(|(key, _)| key)
    })
}

fn shown(view: &ViewTest<Host>) -> usize {
    view.read(|h, _| h.state.shown())
}

/// Replaces the children of `node`, which now has `count`, and draws the next frame.
fn replace(view: &mut ViewTest<Host>, node: RowKey, count: usize) {
    view.read(|h, _| h.nodes.clone()).list(Some(node), count);
    let changed = view.update(|h, _, cx| {
        cx.notify();
        h.state.replace_children(Some(node), h.nodes.as_ref())
    });
    assert!(changed);
}

/// A tree of `roots` roots of 100 children, every root but the first unfolded, with the
/// cursor on its last row and the view at its bottom; then four replacements of 100,000
/// rows' worth of children: root 2's above the view (100 become 150, then 10), and the last
/// root's, around the view and the cursor (100 become 150, then 10). What each asked.
fn replacing(cx: &mut TestAppContext, roots: u64) -> Vec<Work> {
    let nodes = Listed::new(roots as usize, 100);
    let state = TreeState::new(20.0);
    state.mark_expanded(2..=roots);
    let mut view = open(cx, nodes.clone(), state);
    let total = roots as usize * 101 - 100;
    assert_eq!(shown(&view), total);
    view.click("files-row-1");
    view.press("end");
    let (last, top_row) = (cursor(&view).map(|(key, _)| key), top(&view));
    work(&nodes);
    let folded = view.update(|h, _, _| h.state.replace_children(Some(1), h.nodes.as_ref()));
    assert_eq!(
        (folded, work(&nodes).asked),
        (false, 1),
        "a folded node: whether it has children, nothing else"
    );
    let mut each = Vec::new();
    // Root 2, above the view: the cursor and the top row stay on their nodes.
    for count in [150, 10] {
        replace(&mut view, 2, count);
        each.push(work(&nodes));
        let now = total - 100 + count;
        assert_eq!(shown(&view), now);
        assert_eq!(cursor(&view), last.map(|key| (key, now - 1)));
        assert_eq!(top(&view), top_row, "the rows on screen stay in place");
        assert_eq!(view.read(|h, _| h.state.list().visible_range().end), now);
    }
    // The last root, whose rows hold the view and the cursor: they are still there, and stay.
    let total = total - 90;
    replace(&mut view, roots, 150);
    each.push(work(&nodes));
    assert_eq!(shown(&view), total + 50);
    assert_eq!(cursor(&view), last.map(|key| (key, total - 1)));
    assert_eq!(top(&view), top_row);
    // Then the cursor's row goes: the cursor goes to the last root, which the view shows, and
    // the host hears it once; the tree is at rest.
    view.read(|h, _| h.told.take());
    replace(&mut view, roots, 10);
    each.push(work(&nodes));
    let at = total - 90 - 11;
    assert_eq!(cursor(&view), Some((roots, at)));
    assert_eq!(view.read(|h, _| h.told.take()), vec![(roots, at)]);
    assert_eq!(
        view.read(|h, _| h.state.list().visible_range()),
        at..at + 10
    );
    view.assert_quiet();
    each
}

#[gpui::test]
fn replacing_the_children_of_one_node_of_100000_rows_asks_only_about_them(cx: &mut TestAppContext) {
    // 100,900 rows.
    let large = replacing(cx, 1000);
    // Each replacement asks whether the node has children and their number, then each new
    // child and whether it has children; the frame after it builds the rows on screen and
    // the overscan, and reads their names and descriptions once.
    assert_eq!(
        large,
        vec![
            // The ten rows at the bottom and the three above them.
            replaced(2 + 2 * 150, 10 + OVERSCAN),
            replaced(2 + 2 * 10, 10 + OVERSCAN),
            // The ten rows on screen and three on each side.
            replaced(2 + 2 * 150, 10 + 2 * OVERSCAN),
            // The last root and its ten children at the bottom, and three rows above.
            replaced(2 + 2 * 10, 11 + OVERSCAN),
        ]
    );
    // 910 rows.
    let small = replacing(cx, 10);
    assert_eq!(large, small, "the same work for 910 rows and for 100,900");
}

fn wheel(view: &mut ViewTest<Host>, dy: f32) {
    let at = view.bounds("files").center();
    view.cx().simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    view.settle();
}

/// The work of each of 40 wheel steps of 37px over a tree of `roots` unfolded roots of 100
/// children.
fn scroll_work(cx: &mut TestAppContext, roots: u64) -> Vec<Work> {
    let nodes = Listed::new(roots as usize, 100);
    let state = TreeState::new(20.0);
    state.mark_expanded(1..=roots);
    let mut view = open(cx, nodes.clone(), state);
    assert_eq!(shown(&view), roots as usize * 101);
    work(&nodes);
    (0..40)
        .map(|_| {
            wheel(&mut view, -37.0);
            work(&nodes)
        })
        .collect()
}

/// 200px of 20px rows: ten rows, an eleventh in part while scrolled, and the overscan.
const MOST_ROWS: usize = 11 + 2 * OVERSCAN;

#[gpui::test]
fn scrolling_a_tree_of_100000_rows_builds_only_visible_rows(cx: &mut TestAppContext) {
    // 101,000 rows.
    let large = scroll_work(cx, 1000);
    for step in &large {
        assert_eq!((step.asked, step.renders), (0, 1), "{step:?}");
        assert!(step.built <= MOST_ROWS, "{step:?}");
        assert_eq!(step.names, step.built, "one name per row built");
        assert_eq!(step.described, step.built, "one description per row built");
    }
    // 1,010 rows.
    let small = scroll_work(cx, 10);
    assert_eq!(large, small, "the same work for 1,010 rows and for 101,000");
}

#[gpui::test]
fn an_idle_tree_asks_for_no_frame(cx: &mut TestAppContext) {
    let nodes = Listed::new(1000, 100);
    let state = TreeState::new(20.0);
    state.mark_expanded(1..=1000);
    let mut view = open(cx, nodes.clone(), state);
    view.click("files-row-1");
    view.press("right");
    wheel(&mut view, -300.0);
    work(&nodes);
    let frames = view
        .cx()
        .update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "no frame was asked for");
    view.assert_quiet();
    view.advance(Duration::from_secs(10));
    assert_eq!(
        work(&nodes).renders,
        1,
        "only the redraw the test itself asked for"
    );
    let frames = view
        .cx()
        .update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "ten seconds later, still none");
    view.assert_quiet();
    assert_eq!(work(&nodes).renders, 0, "nothing draws at rest");
}

#[gpui::test]
fn type_ahead_asks_an_indexed_host_instead_of_reading_every_name(cx: &mut TestAppContext) {
    for indexed in [false, true] {
        let nodes = Listed::new(50, 10);
        let mut view = open(cx, nodes.clone(), TreeState::new(20.0));
        choose(&mut view, |o| o.indexed = indexed);
        view.click("files-row-1");
        // A first key: the switch from pointer to keyboard redraws once by itself.
        view.press("home");
        work(&nodes);
        view.type_text("z");
        let names = work(&nodes).names;
        if indexed {
            assert_eq!(
                (names, nodes.finds.get()),
                (0, 1),
                "the host's index answers"
            );
        } else {
            assert_eq!(
                names, 50,
                "the default reads every shown name when none matches"
            );
        }
    }
}
