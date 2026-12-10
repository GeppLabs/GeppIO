//! The channel's injected input, its timed step and the paint marker, on the real Workbench
//! in a test window. No test here reads a wall clock: the timed step takes its clock from
//! its caller.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use geppui::testing::ViewTest;
use gpui::{AppContext as _, Modifiers, TestAppContext, VisualContext as _, point, px};

use super::{input, protocol::Held, timing};
use crate::i18n::Preference;
use crate::options::Options;
use crate::workbench::Workbench;

#[gpui::test]
fn injected_clicks_and_keystrokes_reach_the_workbench(cx: &mut TestAppContext) {
    let mut app = crate::testkit::open(cx);
    let bounds = app.bounds("edit-layout");
    app.cx()
        .update(|window, cx| input::click(bounds, Held::default(), window, cx));
    app.settle();
    assert!(app.read(|workbench, _| workbench.editing()));
    let strokes = app
        .cx()
        .update(|_, cx| input::keystrokes("escape", cx))
        .expect("a keystroke");
    assert_eq!(strokes.len(), 1);
    for stroke in strokes {
        app.cx()
            .update(|window, cx| input::press(stroke, window, cx));
    }
    app.settle();
    assert!(!app.read(|workbench, _| workbench.editing()));
    // The pointer over an element is at its centre.
    let gear = app.bounds("rail-settings");
    let at = app.cx().update(|window, cx| {
        input::hover(gear, window, cx);
        window.mouse_position()
    });
    assert_eq!(at, gear.center());
}

#[gpui::test]
fn keystroke_sequences_are_read_whole_or_not_at_all(cx: &mut TestAppContext) {
    let mut app = crate::testkit::open(cx);
    let read = |keys: &'static str, app: &mut ViewTest<Workbench>| {
        app.cx().update(|_, cx| input::keystrokes(keys, cx))
    };
    let strokes = read("ctrl-z shift-tab", &mut app).expect("two keystrokes");
    assert_eq!(strokes.len(), 2);
    assert!(strokes[0].modifiers.control && strokes[0].key == "z");
    assert!(strokes[1].modifiers.shift && strokes[1].key == "tab");
    // One that is not a keystroke (a key after a key) refuses the whole sequence.
    assert!(read("ctrl-z a-b", &mut app).is_none());
    // A typed character is its key with the character as the text it enters.
    let upper = input::typed('A');
    assert_eq!(
        (upper.key.as_str(), upper.key_char.as_deref()),
        ("a", Some("A"))
    );
    assert_eq!(upper.modifiers, Modifiers::none());
    let space = input::typed(' ');
    assert_eq!(
        (space.key.as_str(), space.key_char.as_deref()),
        ("space", Some(" "))
    );
}

/// A scroll step over an element scrolls what is under its centre, down for a negative
/// `y`, and back.
#[gpui::test]
fn a_wheel_step_scrolls_the_element_under_it(cx: &mut TestAppContext) {
    // In both interface languages, set here: how far the catalog's tiles overflow follows how
    // their texts wrap, and the fixture would otherwise take the language from the machine.
    for language in [Preference::PtBr, Preference::En] {
        // A window short enough for the tiles to overflow their viewport.
        let options = Options {
            language: Some(language),
            ..crate::testkit::options()
        };
        let mut app = ViewTest::open_with_keymap(
            cx,
            &crate::keymap::keymap(),
            (1280.0, 420.0),
            move |window, cx| Workbench::new(&options, window, cx),
        );
        app.click("edit-layout");
        let offset = |app: &ViewTest<Workbench>| {
            app.read(|workbench, _| f32::from(workbench.edit.grid_scroll.offset().y))
        };
        // A step of whole pixels that ends well inside the room, so a scroll that went too
        // far would not stop at the same place.
        let room = app.read(|workbench, _| f32::from(workbench.edit.grid_scroll.max_offset().y));
        let step = (room / 2.0).min(40.0).floor();
        assert!(step >= 8.0, "{language:?}: the tiles overflow by {room}");
        assert_eq!(offset(&app), 0.0);
        let at = app.bounds("catalog-grid").center();
        app.cx()
            .update(|window, cx| input::wheel(at, point(px(0.0), px(-step)), window, cx));
        app.settle();
        assert_eq!(offset(&app), -step, "{language:?}");
        app.cx()
            .update(|window, cx| input::wheel(at, point(px(0.0), px(step)), window, cx));
        app.settle();
        assert_eq!(offset(&app), 0.0, "{language:?}");
    }
}

/// A scroll step that leaves the pointer resting elsewhere: the content under the element's
/// centre scrolls and the pointer ends at the resting point, which is inside the window.
#[gpui::test]
fn a_wheel_step_can_leave_the_pointer_resting_elsewhere(cx: &mut TestAppContext) {
    let options = Options {
        language: Some(Preference::PtBr),
        ..crate::testkit::options()
    };
    let mut app = ViewTest::open_with_keymap(
        cx,
        &crate::keymap::keymap(),
        (1280.0, 420.0),
        move |window, cx| Workbench::new(&options, window, cx),
    );
    app.click("edit-layout");
    let offset =
        |app: &ViewTest<Workbench>| app.read(|wb, _| f32::from(wb.edit.grid_scroll.offset().y));
    let room = app.read(|wb, _| f32::from(wb.edit.grid_scroll.max_offset().y));
    let step = (room / 2.0).min(40.0).floor();
    assert!(step >= 8.0, "the tiles overflow by {room}");
    let centre = app.bounds("catalog-grid").center();
    let size = app.cx().update(|window, _| window.viewport_size());
    // 10 px from the window's left edge, at the centre's height: off the grid.
    let left = 10 - f32::from(centre.x).round() as i32;
    let rest = input::resting_point(centre, (left, 0), size).expect("inside the window");
    assert_eq!(rest, point(centre.x + px(left as f32), centre.y));
    let at = app.cx().update(|window, cx| {
        input::wheel_resting(centre, point(px(0.0), px(-step)), Some(rest), window, cx);
        window.mouse_position()
    });
    assert_eq!(at, rest, "the pointer rests where it was asked to");
    app.settle();
    assert_eq!(offset(&app), -step, "the grid under the centre scrolled");
    // Without a resting point, the pointer stays at the centre.
    let at = app.cx().update(|window, cx| {
        input::wheel_resting(centre, point(px(0.0), px(step)), None, window, cx);
        window.mouse_position()
    });
    assert_eq!(at, centre);
    app.settle();
    assert_eq!(offset(&app), 0.0);
    // A resting point outside the window is none, on either side and either axis.
    let (width, height) = (f32::from(size.width) as i32, f32::from(size.height) as i32);
    let origin = point(px(0.0), px(0.0));
    for outside in [(-1, 0), (0, -1), (width, 0), (0, height), (10_000, 10_000)] {
        assert_eq!(
            input::resting_point(origin, outside, size),
            None,
            "{outside:?}"
        );
    }
    assert_eq!(input::resting_point(origin, (0, 0), size), Some(origin));
}

/// The draft's placement of the file editor in Main: x, y, width and height.
fn editor_placement(app: &ViewTest<Workbench>) -> (f64, f64, f64, f64) {
    app.read(|workbench, _| {
        let placement = workbench
            .session
            .draft()
            .placement("host:file-editor:view:main")
            .cloned()
            .expect("the file editor is placed");
        (placement.x, placement.y, placement.width, placement.height)
    })
}

/// A drag is a press at the element's centre, moves with the button held and a release:
/// the widget follows the moves and stays where it was released.
#[gpui::test]
fn a_drag_moves_what_it_started_on(cx: &mut TestAppContext) {
    let mut app = crate::testkit::open(cx);
    app.click("edit-layout");
    app.click("catalog-tile-host-file-editor");
    app.click("catalog-place-main");
    let before = editor_placement(&app);
    let start = app.bounds("heading-host-file-editor-view-main").center();
    let at = |dy: f32| point(start.x, start.y + px(dy));
    app.cx()
        .update(|window, cx| input::drag_start(start, window, cx));
    app.settle();
    for dy in [20.0, 40.0] {
        app.cx()
            .update(|window, cx| input::drag_move(at(dy), window, cx));
        app.settle();
    }
    app.cx()
        .update(|window, cx| input::drag_end(at(40.0), window, cx));
    app.settle();
    let after = editor_placement(&app);
    assert!(
        after.1 > before.1,
        "moved down from {before:?} to {after:?}"
    );
    assert_eq!((after.0, after.2, after.3), (before.0, before.2, before.3));
}

/// The marker is painted once in every frame the window draws and in no other; a draw
/// asked for out of turn leaves the same elements on screen.
#[gpui::test]
fn the_paint_marker_counts_the_frames_drawn(cx: &mut TestAppContext) {
    let mut app = crate::testkit::open(cx);
    let paints = app.read(|workbench, _| workbench.automation.paints.clone());
    let opened = paints.frames();
    assert!(opened > 0, "the window was painted as it opened");
    app.settle();
    assert_eq!(paints.frames(), opened, "a window at rest paints nothing");
    let ids = app.ids();
    app.cx().update(timing::draw);
    assert_eq!(paints.frames(), opened + 1);
    app.cx().update(timing::draw);
    assert_eq!(paints.frames(), opened + 2);
    assert_eq!(app.ids(), ids);
}

/// A timed step draws the window, reads its clock, dispatches the input, draws, releases and
/// reads its clock again, in that order, and returns the difference of the two readings.
#[gpui::test]
fn a_timed_step_spans_the_dispatch_the_draw_and_the_release(cx: &mut TestAppContext) {
    let mut app = crate::testkit::open(cx);
    app.click("edit-layout");
    let paints = app.read(|workbench, _| workbench.automation.paints.clone());
    let window = app.cx().window_handle();
    let escape = app
        .cx()
        .update(|_, cx| input::keystrokes("escape", cx))
        .and_then(|strokes| strokes.into_iter().next())
        .expect("a keystroke");
    // What happened, in order, each with the frames painted by then. The clock counts 250
    // between its two readings.
    let events = Rc::new(RefCell::new(Vec::new()));
    let note = {
        let (events, paints) = (events.clone(), paints.clone());
        move |event: &'static str| events.borrow_mut().push((event, paints.frames()))
    };
    let readings = Cell::new(0u64);
    let clock = || {
        note("clock");
        readings.set(readings.get() + 1);
        750 + 250 * readings.get()
    };
    let (down, up) = (escape.clone(), escape);
    let rested = paints.frames();
    let sample = timing::timed(
        app.cx(),
        window,
        &clock,
        |cx| {
            cx.update(|window, cx| input::key_down(down, window, cx));
            note("dispatch");
            Ok(())
        },
        |cx| {
            note("release");
            cx.update(|window, cx| input::key_up(up, window, cx));
            Ok(())
        },
    )
    .expect("the window is open");
    assert_eq!(sample, 250);
    let events = events.borrow().clone();
    let [
        ("clock", start),
        ("dispatch", dispatched),
        ("release", drawn),
        ("clock", end),
    ] = events[..]
    else {
        panic!("clock, dispatch, release, clock: {events:?}");
    };
    assert_eq!(start, rested + 1, "one draw before the clock starts");
    assert!(dispatched >= start);
    assert!(drawn > dispatched, "the draw is before the release");
    assert_eq!(end, drawn, "the release of a key draws nothing more");
    // The input took effect, and the frame the step drew shows it without another draw.
    assert!(!app.read(|workbench, _| workbench.editing()));
    assert!(!app.exists("catalog-grid"));
    assert_eq!(paints.frames(), end);
}

/// A step whose dispatch fails (the window is gone) is an error: the step's own draw and its
/// release do not happen, and no sample is made.
#[gpui::test]
fn a_timed_step_fails_when_its_dispatch_fails(cx: &mut TestAppContext) {
    let mut app = crate::testkit::open(cx);
    let window = app.cx().window_handle();
    let readings = Cell::new(0u32);
    let clock = || {
        readings.set(readings.get() + 1);
        0
    };
    let paints = app.read(|workbench, _| workbench.automation.paints.clone());
    let painted = paints.frames();
    let released = Cell::new(false);
    let result = timing::timed(
        app.cx(),
        window,
        &clock,
        |cx| {
            cx.update_window(window, |_, _, _| ())?;
            Err(std::io::Error::other("the window is closed").into())
        },
        |_| {
            released.set(true);
            Ok(())
        },
    );
    assert!(result.is_err());
    assert_eq!(readings.get(), 1);
    assert_eq!(
        paints.frames(),
        painted + 1,
        "the draw before the clock, and none after a failed dispatch"
    );
    assert!(!released.get(), "and no release");
}
