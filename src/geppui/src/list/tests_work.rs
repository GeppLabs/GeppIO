//! Counted work: what a frame asks of the provider while a list of 100,000 rows scrolls,
//! the same as for 1,000 rows, and an idle list that asks for no frame.
use std::time::Duration;

use gpui::TestAppContext;

use crate::testing::ViewTest;

use super::tests::{Rows, open, open_with, wheel};
use super::{OVERSCAN, RowHeights, SelectionMode};

/// What one frame asked of the provider: render calls, rows built, key, name and height
/// calls.
#[derive(Debug, PartialEq, Eq)]
struct Work {
    renders: usize,
    rows: usize,
    keys: usize,
    names: usize,
    heights: usize,
}

fn work(rows: &Rows) -> Work {
    let work = Work {
        renders: rows.renders.get(),
        rows: rows.rendered.get(),
        keys: rows.keys.get(),
        names: rows.names.get(),
        heights: rows.height_calls.get(),
    };
    rows.reset_counts();
    work
}

/// The work of each of `steps` wheel steps of 37px over a list of `count` rows.
fn scroll_work(cx: &mut TestAppContext, count: usize, heights: RowHeights) -> Vec<Work> {
    let rows = Rows::new(count);
    let mut view = open_with(cx, rows.clone(), heights, SelectionMode::Single);
    rows.reset_counts();
    (0..40)
        .map(|_| {
            wheel(&mut view, -37.0);
            work(&rows)
        })
        .collect()
}

/// 200px of 20px rows: ten rows, an eleventh in part while scrolled, and the overscan.
const MOST_ROWS: usize = 11 + 2 * OVERSCAN;

#[gpui::test]
fn scrolling_100000_rows_builds_only_visible_rows(cx: &mut TestAppContext) {
    let large = scroll_work(cx, 100_000, RowHeights::Uniform(20.0));
    for step in &large {
        assert_eq!(step.renders, 1, "one provider call per frame: {step:?}");
        assert!(step.rows <= MOST_ROWS, "{step:?}");
        assert_eq!(step.keys, step.rows, "one key per row built");
        assert_eq!(step.names, step.rows, "one name per row built");
        assert_eq!(step.heights, 0, "uniform rows ask no height");
    }
    let small = scroll_work(cx, 1_000, RowHeights::Uniform(20.0));
    assert_eq!(large, small, "the same work for 1,000 rows and for 100,000");
}

#[gpui::test]
fn scrolling_2_to_the_40_rows_does_the_same_work(cx: &mut TestAppContext) {
    // 2^40 rows: anything that loops over or allocates for every row, in a frame or when the
    // list first reads its rows, never finishes or runs out of memory here. That is the
    // point of this test.
    let huge = scroll_work(cx, 1 << 40, RowHeights::Uniform(20.0));
    let small = scroll_work(cx, 1_000, RowHeights::Uniform(20.0));
    assert_eq!(huge, small);
}

#[gpui::test]
fn rows_of_their_own_heights_are_read_once_per_change_not_per_frame(cx: &mut TestAppContext) {
    let rows = Rows::new(100_000);
    let mut view = open_with(cx, rows.clone(), RowHeights::Known, SelectionMode::Single);
    rows.reset_counts();
    for _ in 0..20 {
        wheel(&mut view, -53.0);
        let step = work(&rows);
        assert_eq!((step.renders, step.heights), (1, 0), "{step:?}");
        assert!(step.rows <= MOST_ROWS, "{step:?}");
    }
    view.update(|h, _, cx| {
        h.rows.revision.set(1);
        cx.notify();
    });
    let changed = work(&rows);
    assert_eq!(
        changed.heights, 100_000,
        "a change of the data reads every height once"
    );
}

#[gpui::test]
fn an_idle_list_asks_for_no_frame(cx: &mut TestAppContext) {
    let mut view = open(cx, 100_000, RowHeights::Uniform(20.0));
    view.click("items-row-2");
    wheel(&mut view, -300.0);
    let rows = view.read(|h, _| h.rows.clone());
    rows.reset_counts();
    let frames = view
        .cx()
        .update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "no frame was asked for");
    // And no timer runs.
    view.assert_quiet();
    view.advance(Duration::from_secs(10));
    let rest = work(&rows);
    assert_eq!(
        rest.renders, 1,
        "only the redraw the test itself asked for: {rest:?}"
    );
    let frames = view
        .cx()
        .update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "ten seconds later, still none");
    view.assert_quiet();
    assert_eq!(work(&rows).renders, 0, "nothing draws at rest");
}

/// The rows a measured list keeps apart from its estimate: their number.
fn kept(view: &ViewTest<super::tests::Host>) -> usize {
    view.read(|h, _| match &h.state.0.borrow().heights {
        super::heights::Heights::Sparse { rows, .. } => rows.len(),
        other => panic!("rows mostly at the estimate keep the others apart: {other:?}"),
    })
}

#[gpui::test]
fn measured_rows_are_found_again_without_reading_every_row(cx: &mut TestAppContext) {
    // 100,000 rows of the estimate's 20px but one in fifty of 60px.
    let rows = Rows::sized(100_000, |i| if i % 50 == 0 { 60.0 } else { 20.0 });
    let mut view = open_with(
        cx,
        rows.clone(),
        RowHeights::Measured(20.0),
        SelectionMode::Single,
    );
    for _ in 0..12 {
        wheel(&mut view, -100.0);
    }
    // The rows of 60px built so far, and those alone, are kept apart.
    let tall = rows.last_built.get() / 50 + 1;
    assert!(tall > 1, "the wheel reached a second row of 60px");
    assert_eq!(kept(&view), tall);
    rows.reset_counts();
    view.update(|h, _, cx| {
        h.rows.revision.set(1);
        cx.notify();
    });
    let found = rows.index_ofs.get();
    let changed = work(&rows);
    // 200px of rows of at least 20px, one in part, and the overscan.
    assert_eq!((changed.renders, changed.keys), (1, changed.rows));
    assert!(changed.rows <= MOST_ROWS, "{changed:?}");
    assert_eq!(
        found,
        tall + 1,
        "each row kept apart is found again, and the top row, as in every list; no other row"
    );
    assert_eq!(kept(&view), tall);
}

#[gpui::test]
fn measured_rows_stop_asking_for_frames_once_measured(cx: &mut TestAppContext) {
    let rows = Rows::new(100_000);
    let mut view = open_with(
        cx,
        rows.clone(),
        RowHeights::Measured(50.0),
        SelectionMode::Single,
    );
    wheel(&mut view, -500.0);
    rows.reset_counts();
    let frames = view
        .cx()
        .update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "measured rows settle");
    view.cx().run_until_parked();
    assert_eq!(work(&rows).renders, 0);
}
