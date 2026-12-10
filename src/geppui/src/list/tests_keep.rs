//! A list that keeps its cursor in view when it gets shorter ([`super::List::keep_cursor_in_view`]):
//! what it moves, checked by the rows' bounds, and what it leaves alone.
use gpui::TestAppContext;

use super::tests::{Host, Rows, cursor, open, open_with, state, wheel};
use super::{RowHeights, ScrollTo, SelectionMode};
use crate::testing::ViewTest;

/// Whether the row of key `key` is on screen, whole inside the list's bounds.
fn whole_in_view(view: &mut ViewTest<Host>, key: u64) -> bool {
    let id = format!("items-row-{key}");
    if !view.exists(&id) {
        return false;
    }
    let (list, row) = (view.bounds("items"), view.bounds(&id));
    row.top() >= list.top() && row.bottom() <= list.bottom()
}

/// The list made `height` pixels tall, and drawn.
fn resize(view: &mut ViewTest<Host>, height: f32) {
    view.update(|host, _, cx| {
        host.height = height;
        cx.notify();
    });
    view.settle();
}

/// A list of 1,000 rows of 20 px, 200 px tall, keeping its cursor in view or not.
fn keeping(cx: &mut TestAppContext, keep: bool) -> ViewTest<Host> {
    let mut view = open(cx, 1_000, RowHeights::Uniform(20.0));
    view.update(|host, _, cx| {
        host.keep_cursor = keep;
        cx.notify();
    });
    view
}

/// The cursor on row 10, the last one on screen: its bottom at the list's (scrolled 20 px).
fn cursor_at_the_bottom(view: &mut ViewTest<Host>) {
    view.click("items-row-0");
    view.press("pagedown");
    assert_eq!(cursor(view), Some(10));
    assert!(whole_in_view(view, 10));
    assert_eq!(state(view).scroll_top(), 20.0);
}

#[gpui::test]
fn a_list_that_keeps_its_cursor_in_view_follows_it_as_it_gets_shorter(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let mut view = keeping(cx, keep);
        cursor_at_the_bottom(&mut view);
        assert_eq!(state(&view).max_scroll(), 20_000.0 - 200.0);
        resize(&mut view, 150.0);
        assert_eq!(state(&view).max_scroll(), 20_000.0 - 150.0);
        // Kept, it moves up by what the list lost; otherwise the list stays and the row goes
        // below it.
        assert_eq!(whole_in_view(&mut view, 10), keep, "kept: {keep}");
        let kept = if keep { 70.0 } else { 20.0 };
        assert_eq!(state(&view).scroll_top(), kept, "kept: {keep}");
        // Taller again, the list stays where it is.
        resize(&mut view, 200.0);
        assert_eq!(state(&view).scroll_top(), kept, "kept: {keep}");
    }
}

#[gpui::test]
fn a_cursor_s_row_out_of_view_or_still_whole_moves_nothing(cx: &mut TestAppContext) {
    // A cursor's row the wheel took out of view stays out.
    let mut view = keeping(cx, true);
    view.click("items-row-0");
    wheel(&mut view, -100.0);
    assert_eq!(state(&view).scroll_top(), 100.0);
    resize(&mut view, 150.0);
    assert_eq!(state(&view).scroll_top(), 100.0);
    assert!(!whole_in_view(&mut view, 0));
    // A cursor's row in the middle, still whole in a shorter list: nothing moves (scrolling
    // it to the top would move the list by 40 px).
    view.press("down");
    assert_eq!((cursor(&view), state(&view).scroll_top()), (Some(1), 20.0));
    view.press("down down");
    assert_eq!((cursor(&view), state(&view).scroll_top()), (Some(3), 20.0));
    resize(&mut view, 120.0);
    assert_eq!(state(&view).scroll_top(), 20.0);
    assert!(whole_in_view(&mut view, 3));
    // A cursor's row the list showed only in part: nothing moves either.
    let mut view = keeping(cx, true);
    cursor_at_the_bottom(&mut view);
    wheel(&mut view, 10.0);
    assert_eq!(state(&view).scroll_top(), 10.0, "row 10 cut by 10 px");
    resize(&mut view, 150.0);
    assert_eq!(state(&view).scroll_top(), 10.0);
}

#[gpui::test]
fn a_scroll_asked_for_in_the_same_frame_wins(cx: &mut TestAppContext) {
    let mut view = keeping(cx, true);
    cursor_at_the_bottom(&mut view);
    view.update(|host, _, cx| {
        host.state.scroll_to(0, ScrollTo::Top);
        host.height = 150.0;
        cx.notify();
    });
    view.settle();
    assert_eq!(state(&view).scroll_top(), 0.0);
    assert!(!whole_in_view(&mut view, 10));
}

#[gpui::test]
fn rows_that_arrive_as_the_list_gets_shorter_keep_the_cursor_s_row_in_view(
    cx: &mut TestAppContext,
) {
    // Keys 10..1010 at indices 0..1000; the cursor on key 20, the last row on screen.
    let rows = Rows::new(1_000);
    rows.base.set(10);
    let mut view = open_with(cx, rows, RowHeights::Uniform(20.0), SelectionMode::Single);
    view.update(|host, _, cx| {
        host.keep_cursor = true;
        cx.notify();
    });
    view.click("items-row-10");
    view.press("pagedown");
    assert_eq!(state(&view).cursor(), Some((20, 10)));
    assert!(whole_in_view(&mut view, 20));
    // In one frame, ten rows arrive before them (keys 0..10) and the list gets shorter: the
    // rows on screen stay in place, then the list scrolls by what it lost.
    view.update(|host, _, cx| {
        host.rows.base.set(0);
        host.rows.count.set(1_010);
        host.rows.revision.set(1);
        host.height = 150.0;
        cx.notify();
    });
    view.settle();
    assert_eq!(state(&view).cursor(), Some((20, 20)));
    assert!(whole_in_view(&mut view, 20));
    assert_eq!(state(&view).scroll_top(), 20.0 * 21.0 - 150.0);
}

#[gpui::test]
fn the_cursor_s_row_is_kept_whole_at_a_fractional_scale(cx: &mut TestAppContext) {
    let mut view = keeping(cx, true);
    view.update_appearance(|appearance| appearance.zoom = 1.25);
    // 200 px are 160 CSS pixels: eight rows of 20 (25 px each).
    view.click("items-row-0");
    view.press("pagedown");
    assert_eq!(cursor(&view), Some(8));
    assert!(whole_in_view(&mut view, 8));
    assert_eq!(state(&view).scroll_top(), 20.0);
    // 150 px are 120 CSS pixels: the row's bottom (180) at the list's.
    resize(&mut view, 150.0);
    assert!(whole_in_view(&mut view, 8));
    assert_eq!(state(&view).scroll_top(), 60.0);
}
