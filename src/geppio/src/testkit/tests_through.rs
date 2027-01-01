//! A question that only GeppIO asks, over the places whose listeners are the whole window's: what is
//! under it takes no press, no drag and no wheel. Each test does the same without the question too, so
//! that it is the question that stops it.
use geppio_app_core::protected::{self, AboutFolder, Lasts};
use geppio_core::git::GitComparison;
use geppio_core::git::diff::side_by_side;
use geppio_core::git::status::WORKING_BASIS;
use geppio_core::projects::Visibility;
use geppui::testing::ViewTest;
use gpui::{Bounds, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, point, px, size};

use super::tests_layers::{drag_to, release};
use crate::git_view::Shown;
use crate::workbench::Workbench;

/// The person is asked about a folder.
fn asks(app: &mut ViewTest<Workbench>) {
    let about = AboutFolder {
        name: "my-app".into(),
        path: r"C:\projects\my-app".into(),
        trusted: false,
        who: Visibility::Core,
        plugins: Vec::new(),
        lasts: Lasts::ForGood,
    };
    let asked = app
        .cx()
        .update(|window, cx| protected::trust(about, |_, _, _| {}, window, cx));
    assert!(asked);
    app.settle();
}

/// "Not now" is pressed.
fn refuses(app: &mut ViewTest<Workbench>) {
    app.click("asks-trust-1-refuse");
    assert!(!app.exists("asks-trust-1"));
}

/// Presses at `at` and moves to the right with the button down, then lets it go there.
fn drags_right(app: &mut ViewTest<Workbench>, at: Point<Pixels>) {
    presses(app, at);
    let there = at + point(px(60.0), px(0.0));
    drag_to(app, there);
    release(app, there);
}

fn presses(app: &mut ViewTest<Workbench>, at: Point<Pixels>) {
    let (button, held) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    app.cx().simulate_mouse_move(at, None, held);
    app.cx().simulate_mouse_down(at, button, held);
    app.settle();
}

fn turns_the_wheel(app: &mut ViewTest<Workbench>, position: Point<Pixels>) {
    app.cx().simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(-120.0), px(0.0))),
        ..Default::default()
    });
    app.settle();
}

/// The comparison of a file whose one line is wider than its place, and where it is.
fn compares(app: &mut ViewTest<Workbench>) -> Bounds<Pixels> {
    app.update(|wb, _, cx| {
        let (original, modified) = ("one\n".to_owned(), "word ".repeat(400));
        let diff = side_by_side(&original, &modified, None);
        let comparison = GitComparison {
            name: "a.txt".into(),
            original,
            modified,
            basis: WORKING_BASIS,
        };
        wb.git.comparison = Some(Shown::new(comparison, diff));
        cx.notify();
    });
    app.settle();
    app.bounds("git-diff")
}

/// How far the comparison is scrolled sideways, and whether its slider is being dragged.
fn scrolled(app: &ViewTest<Workbench>) -> (f32, bool) {
    app.read(|wb, _| (wb.git.diff_left, wb.git.diff_drag.is_some()))
}

#[gpui::test]
fn the_wheel_over_a_question_does_not_scroll_the_comparison_under_it(cx: &mut TestAppContext) {
    let mut app: ViewTest<Workbench> = super::open(cx);
    let app = &mut app;
    let at = compares(app).center();
    asks(app);
    turns_the_wheel(app, at);
    assert_eq!(scrolled(app), (0.0, false));
    assert!(!app.read(|wb, _| wb.git.diff_hover));
    refuses(app);
    turns_the_wheel(app, at);
    assert!(scrolled(app).0 > 0.0);
}

#[gpui::test]
fn a_press_on_a_question_does_not_take_the_slider_under_it(cx: &mut TestAppContext) {
    let mut app: ViewTest<Workbench> = super::open(cx);
    let app = &mut app;
    let place = compares(app);
    let slider = point(place.center().x + px(60.0), place.bottom() - px(4.0));
    asks(app);
    presses(app, slider);
    assert_eq!(scrolled(app), (0.0, false));
    let there = slider + point(px(60.0), px(0.0));
    drag_to(app, there);
    release(app, there);
    assert_eq!(scrolled(app), (0.0, false));
    refuses(app);
    drags_right(app, slider);
    assert!(scrolled(app).0 > 0.0);
}

/// The slider was taken before the question came: it goes no further under it.
#[gpui::test]
fn a_drag_of_the_comparison_ends_where_a_question_comes(cx: &mut TestAppContext) {
    let mut app: ViewTest<Workbench> = super::open(cx);
    let app = &mut app;
    let place = compares(app);
    let slider = point(place.center().x + px(60.0), place.bottom() - px(4.0));
    presses(app, slider);
    drag_to(app, slider + point(px(20.0), px(0.0)));
    let (before, is_dragged) = scrolled(app);
    assert!(before > 0.0 && is_dragged);
    asks(app);
    let there = slider + point(px(80.0), px(0.0));
    drag_to(app, there);
    assert_eq!(scrolled(app).0, before);
    release(app, there);
    refuses(app);
    // Nothing of that drag is left.
    let (at, none) = (slider + point(px(40.0), px(0.0)), gpui::Modifiers::none());
    app.cx().simulate_mouse_move(at, None, none);
    app.settle();
    assert_eq!(scrolled(app), (before, false));
}

/// The bar below the terminal's buttons, in a window that has no room for all of them.
#[gpui::test]
fn a_press_on_a_question_does_not_take_the_terminal_s_bar_under_it(cx: &mut TestAppContext) {
    let mut app: ViewTest<Workbench> = super::open(cx);
    let app = &mut app;
    app.update(|wb, window, cx| wb.reveal_terminal(window, cx));
    app.settle();
    app.cx().simulate_resize(size(px(420.0), px(800.0)));
    app.settle();
    let along = |app: &ViewTest<Workbench>| {
        app.read(|wb, cx| -wb.terminal.read(cx).toolbar_scroll.offset().x)
    };
    let first = app.bounds("terminal-toolbar-scroll-left");
    // The thumb begins where the button on its left ends.
    let thumb = point(first.right() + px(6.0), first.center().y);
    asks(app);
    drags_right(app, thumb);
    assert_eq!(along(app), px(0.0));
    // The question goes while the button is down, and the press was of no use to the bar.
    presses(app, thumb);
    app.cx().update(protected::withdraw);
    app.settle();
    assert!(!app.exists("asks-trust-1"));
    let there = thumb + point(px(60.0), px(0.0));
    drag_to(app, there);
    assert_eq!(along(app), px(0.0));
    release(app, there);
    drags_right(app, thumb);
    assert!(along(app) > px(0.0));
}
