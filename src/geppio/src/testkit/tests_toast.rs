//! The window's toast ([`crate::toast_view`]): a message leaves on time by itself, whatever the
//! window does meanwhile, and asks for no frame while it only shows. Its rules by themselves are
//! tested in `geppio_app_core::toasts`; what a screen reader says of it, in `tests_edit_said`.
use std::time::Duration;

use geppio_app_core::toasts::TOAST_MS;
use geppio_core::workbench::model::UserBar;
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::{
    InputEvent, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, Pixels, Point,
    TestAppContext, point, px,
};

use super::tests_explorer::open_project;
use super::tests_git::{Script, another_project};
use super::tests_said::{Voice, says, so};
use crate::i18n::Msg;
use crate::workbench::Workbench;

const TOAST: &str = "toast";
/// How long a message shows.
const LIFE: Duration = Duration::from_millis(TOAST_MS as u64);
const MOMENT: Duration = Duration::from_millis(1);
const HEADING: &str = "heading-host-file-editor-view-main";
const BAR_ONE: &str = "rail-bar-bar-one";
const BAR_TWO: &str = "rail-bar-bar-two";

/// Shows `message` from now, as a part of the window does.
fn show(app: &mut ViewTest<Workbench>, message: Msg) {
    app.update(|wb, _, cx| {
        wb.toasts.show(&message.into(), geppui::now(cx));
        cx.notify();
    });
}

/// The message that the last frame shows.
#[track_caller]
fn assert_shows(app: &mut ViewTest<Workbench>, message: Msg) {
    assert_eq!(says(app, TOAST), Some(so(Announce::Quiet, message)));
}

/// How many times the window was drawn so far.
fn drawn(app: &ViewTest<Workbench>) -> u64 {
    app.read(|wb, _| wb.automation.renders)
}

/// Why the test channel's `wait_idle` goes on waiting.
fn busy(app: &mut ViewTest<Workbench>) -> Vec<&'static str> {
    app.update(crate::channel::busy)
}

/// What the state that the test channel gives says of the toast.
fn told(app: &mut ViewTest<Workbench>) -> serde_json::Value {
    app.update(|wb, window, cx| wb.app_state(geppui::now(cx), window, cx)["toast"].take())
}

/// Presses the primary button at the centre of `id` and keeps it down. Gives the place.
fn hold(app: &mut ViewTest<Workbench>, id: &str) -> Point<Pixels> {
    app.hover(id);
    let at = app.bounds(id).center();
    app.cx()
        .simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    app.settle();
    at
}

/// Moves the pointer to `at` with the primary button down.
fn drag_to(app: &mut ViewTest<Workbench>, at: Point<Pixels>) {
    let held = Some(MouseButton::Left);
    app.cx().simulate_mouse_move(at, held, Modifiers::none());
    app.settle();
}

fn release(app: &mut ViewTest<Workbench>, at: Point<Pixels>) {
    app.cx()
        .simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    app.settle();
}

/// Presses `key` and keeps it down.
fn key_down(app: &mut ViewTest<Workbench>, key: &'static str) {
    let down = KeyDownEvent {
        keystroke: Keystroke::parse(key).expect("a key"),
        is_held: false,
        prefer_character_input: false,
    };
    app.cx()
        .update(|window, cx| window.dispatch_event(down.to_platform_input(), cx));
    app.settle();
}

fn key_up(app: &mut ViewTest<Workbench>, key: &'static str) {
    let keystroke = Keystroke::parse(key).expect("a key");
    let up = KeyUpEvent { keystroke };
    app.cx()
        .update(|window, cx| window.dispatch_event(up.to_platform_input(), cx));
    app.settle();
}

/// Places the widget of the catalog's tile `tile` in `area`.
fn place(app: &mut ViewTest<Workbench>, tile: &str, area: &str) {
    app.click(&format!("catalog-tile-{tile}"));
    app.click(&format!("catalog-place-{area}"));
}

/// The rail has two bars of the person's, in Edit.
fn two_bars(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, cx| {
        for (id, name) in [("bar:one", "One"), ("bar:two", "Two")] {
            let bar = UserBar {
                id: id.into(),
                name: name.into(),
                user_named: true,
                icon: "widgets".into(),
                archived: false,
                members: Vec::new(),
                positions: Default::default(),
            };
            let store = &mut wb.store.waited();
            let saved = wb.session.save_bar(&bar, &wb.ports.surfaces, store);
            saved.expect("the bar in the draft");
        }
        cx.notify();
    });
}

/// Drags the first of [`two_bars`] past the other one, and holds it there.
fn pass_the_other_bar(app: &mut ViewTest<Workbench>) -> Point<Pixels> {
    let past = app.bounds(BAR_TWO).center().y + px(4.0);
    let at = hold(app, BAR_ONE);
    // The hover that came with the pointer is over by then: its frames would draw the bars too.
    app.elapse(Duration::from_millis(200));
    drag_to(app, point(at.x, past));
    at
}

/// Edit opens and says so. Nothing else is drawn from one second later on, with motion too, and
/// the message is there until its last moment.
#[gpui::test]
fn a_toast_requests_no_animation_frames(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    for reduced in [true, false] {
        app.update_appearance(|appearance| appearance.reduced_motion = reduced);
        app.click("edit-layout");
        let second = Duration::from_secs(1);
        app.advance(second);
        assert_shows(app, Msg::EditStarted);
        let before = (app.frames_requested(), drawn(app));
        // Step by step, so that what asks for a frame gets it and asks again.
        for _ in 0..20 {
            app.elapse(Duration::from_millis(100));
        }
        app.elapse(LIFE - 3 * second - MOMENT);
        assert_shows(app, Msg::EditStarted);
        assert_eq!((app.frames_requested(), drawn(app)), before);
        // One frame takes it away.
        app.elapse(MOMENT);
        assert!(!app.exists(TOAST));
        assert_eq!(drawn(app), before.1 + 1);
        app.click("edit-cancel");
        app.advance(LIFE);
    }
}

#[gpui::test]
fn the_window_is_not_idle_while_a_message_lives(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    assert_eq!(busy(app), [""; 0]);
    app.click("edit-layout");
    assert_eq!(busy(app), ["toast"]);
    app.elapse(LIFE - MOMENT);
    assert_eq!(busy(app), ["toast"]);
    app.elapse(MOMENT);
    assert_eq!(busy(app), [""; 0]);
}

/// The second message comes while the first shows: it has all its time, and the end of the first
/// one's draws nothing.
#[gpui::test]
fn one_message_after_another_leaves_at_its_own_time(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    show(app, Msg::DocumentsDraftCopied);
    app.elapse(Duration::from_secs(1));
    show(app, Msg::CompositionsLimitReached);
    let before = drawn(app);
    app.elapse(LIFE - Duration::from_secs(1));
    assert_shows(app, Msg::CompositionsLimitReached);
    app.elapse(Duration::from_secs(1) - MOMENT);
    assert_shows(app, Msg::CompositionsLimitReached);
    assert_eq!(drawn(app), before);
    app.elapse(MOMENT);
    assert!(!app.exists(TOAST));
    assert_eq!(drawn(app), before + 1);
}

/// A message that comes while a widget is held waits for the release, and its time goes on.
#[gpui::test]
fn a_gesture_that_began_before_a_message_hides_it(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    place(app, "host-file-editor", "main");
    app.advance(LIFE);
    for (held, shows) in [(Duration::from_secs(1), true), (LIFE, false)] {
        let at = hold(app, HEADING);
        assert!(app.read(|wb, _| wb.edit.gesture_running()));
        show(app, Msg::DocumentsDraftCopied);
        assert!(!app.exists(TOAST));
        assert!(told(app).is_null());
        assert_eq!(busy(app), ["toast"], "a test waits for the end of its time");
        app.elapse(held);
        assert!(!app.exists(TOAST));
        release(app, at);
        assert!(!app.read(|wb, _| wb.edit.gesture_running()));
        let copied = shows.then(|| so(Announce::Quiet, Msg::DocumentsDraftCopied));
        assert_eq!(says(app, TOAST), copied, "held for {held:?}");
        assert_eq!(told(app).is_string(), shows);
        app.elapse(LIFE.saturating_sub(held));
        assert!(!app.exists(TOAST));
        // Another message, so that the same one is a new one in the next round.
        show(app, Msg::CompositionsLimitReached);
        app.advance(LIFE);
    }
}

/// A tile that no area takes shakes when it is dragged, and why shows when it is still again.
#[gpui::test]
fn the_shake_of_a_refused_tile_hides_the_reason_until_its_end(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    // Its one area has it already.
    place(app, "host-file-editor", "main");
    app.advance(LIFE);
    assert!(!app.exists(TOAST));
    app.update_appearance(|appearance| appearance.reduced_motion = false);
    let at = hold(app, "catalog-tile-host-file-editor");
    drag_to(app, at - point(px(20.0), px(0.0)));
    release(app, at);
    assert!(app.read(|wb, _| wb.edit.shake.is_some() && !wb.edit.gesture_running()));
    let shake = Duration::from_millis(280);
    app.elapse(shake - MOMENT);
    assert!(!app.exists(TOAST));
    app.elapse(MOMENT);
    assert_shows(app, Msg::EditNoAreaWithSpace);
    app.elapse(LIFE - shake - MOMENT);
    assert_shows(app, Msg::EditNoAreaWithSpace);
    app.elapse(MOMENT);
    assert!(!app.exists(TOAST));
}

/// The message leaves as a drag from the catalog begins, and shows again when the drag is given
/// up, for all its time: one that showed as the drag began, and one whose time was over.
#[gpui::test]
fn a_drag_given_up_shows_the_message_again(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    for before in [Duration::from_secs(1), LIFE] {
        app.click("edit-layout");
        app.elapse(before);
        assert_eq!(app.exists(TOAST), before < LIFE);
        let at = hold(app, "catalog-tile-host-file-editor");
        drag_to(app, at - point(px(20.0), px(0.0)));
        assert!(!app.exists(TOAST), "hidden after {before:?}");
        app.elapse(Duration::from_secs(1));
        assert!(!app.exists(TOAST));
        app.press("escape");
        release(app, at);
        assert_shows(app, Msg::EditStarted);
        app.elapse(LIFE - MOMENT);
        assert_shows(app, Msg::EditStarted);
        app.elapse(MOMENT);
        assert!(!app.exists(TOAST));
        app.click("edit-cancel");
        app.advance(LIFE);
    }
}

/// A press on a widget hides the message that shows, and the release brings it back for the rest
/// of its time.
#[gpui::test]
fn a_message_that_shows_leaves_for_a_press_and_comes_back(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    place(app, "host-file-editor", "main");
    app.advance(LIFE);
    let second = Duration::from_secs(1);
    show(app, Msg::DocumentsDraftCopied);
    app.elapse(second);
    assert_shows(app, Msg::DocumentsDraftCopied);
    let at = hold(app, HEADING);
    assert!(!app.exists(TOAST));
    app.elapse(second);
    assert!(!app.exists(TOAST));
    release(app, at);
    assert_shows(app, Msg::DocumentsDraftCopied);
    app.elapse(LIFE - 2 * second - MOMENT);
    assert_shows(app, Msg::DocumentsDraftCopied);
    app.elapse(MOMENT);
    assert!(!app.exists(TOAST));
}

/// Escape gives up what the held arrow key did, and the message shows when the key comes up. No
/// frame is drawn for anything else then, so the key itself has to ask for one.
#[gpui::test]
fn a_gesture_by_keys_given_up_says_so_when_the_key_comes_up(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    place(app, "host-file-editor", "main");
    app.advance(LIFE);
    let mut voice = Voice::of(app);
    key_down(app, "down");
    assert!(app.read(|wb, _| wb.edit.gesture_running()));
    key_down(app, "escape");
    assert!(app.read(|wb, _| wb.edit.gesture_running()));
    assert!(!app.exists(TOAST), "it waits for the key");
    app.elapse(Duration::from_secs(1));
    assert!(!app.exists(TOAST));
    assert_eq!(voice.said(app), []);
    key_up(app, "down");
    assert_shows(app, Msg::EditGestureCancelled);
    let canceled = so(Announce::Status, Msg::EditGestureCancelled);
    assert_eq!(voice.said(app), [canceled]);
}

/// The focus leaves the grip with the key still down. That ends the gesture while the window is
/// drawn, and nothing else asks for the frame after it, which shows the message.
#[gpui::test]
fn a_gesture_by_keys_that_loses_the_focus_gives_the_message_back(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    // A window that is not the active one is not told of its focus.
    app.activate();
    app.click("edit-layout");
    place(app, "host-file-editor", "main");
    app.advance(LIFE);
    let mut voice = Voice::of(app);
    key_down(app, "down");
    key_down(app, "escape");
    assert!(app.read(|wb, _| wb.edit.gesture_running()));
    assert!(!app.exists(TOAST));
    assert_eq!(voice.said(app), []);
    app.update(|_, window, cx| {
        let other = geppui::focus::handle("catalog-toggle", window, cx);
        window.focus(&other, cx);
    });
    assert!(!app.read(|wb, _| wb.edit.gesture_running()));
    assert_shows(app, Msg::EditGestureCancelled);
    let canceled = so(Announce::Status, Msg::EditGestureCancelled);
    assert_eq!(voice.said(app), [canceled]);
}

/// In the list of the Sidebar: a widget goes down one place, which shows a message; the next key
/// finds it at the end of the list and moves nothing, but the frames of the slide hide the message
/// meanwhile. It shows again when that key comes up.
#[gpui::test]
fn a_key_that_moves_nothing_gives_the_message_back(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    place(app, "host-file-explorer", "sidebar");
    place(app, "host-git-changes", "sidebar");
    app.advance(LIFE);
    app.update_appearance(|appearance| appearance.reduced_motion = false);
    let grips =
        ["file-explorer", "git-changes"].map(|widget| format!("grip-host-{widget}-view-sidebar"));
    let top = |app: &mut ViewTest<Workbench>, grip: &str| app.bounds(grip).top();
    let [first, last] = &grips;
    assert!(top(app, first) < top(app, last), "the order they came in");
    app.update(|_, window, cx| {
        let grip = geppui::focus::handle(first.clone(), window, cx);
        window.focus(&grip, cx);
        cx.notify();
    });
    app.press("down");
    assert_eq!(app.focused_control().as_deref(), Some(first.as_str()));
    let moved = says(app, TOAST);
    assert!(moved.is_some(), "the move shows a message");
    key_down(app, "down");
    app.elapse(Duration::from_millis(50));
    assert!(!app.exists(TOAST), "a frame of the slide hides it");
    app.elapse(Duration::from_secs(1));
    assert!(top(app, last) < top(app, first), "they changed places");
    assert!(!app.exists(TOAST));
    key_up(app, "down");
    assert_eq!(says(app, TOAST), moved);
    // With no message to bring back, the same key draws nothing.
    app.advance(LIFE);
    let before = drawn(app);
    key_down(app, "down");
    assert!(app.read(|wb, _| wb.edit.gesture_running()));
    key_up(app, "down");
    assert!(!app.read(|wb, _| wb.edit.gesture_running()));
    assert_eq!(drawn(app), before);
}

/// The message belongs to the window: it leaves on time when the project it came in is no longer
/// the one that is open.
#[gpui::test]
fn a_message_outlives_its_project_and_leaves_on_time(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    Script::install(app).status(&[]);
    app.advance(LIFE);
    show(app, Msg::DocumentsDraftCopied);
    app.elapse(Duration::from_secs(1));
    another_project(app);
    app.elapse(LIFE - Duration::from_secs(1) - MOMENT);
    assert_shows(app, Msg::DocumentsDraftCopied);
    app.elapse(MOMENT);
    assert!(!app.exists(TOAST));
}

/// A message that waits for its end does not keep the state of a window that closed. That its
/// timer goes too is tested with the rules.
#[gpui::test]
fn a_window_closed_under_a_message_goes_at_once(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    show(&mut app, Msg::DocumentsDraftCopied);
    app.elapse(Duration::from_secs(1));
    assert!(app.exists(TOAST));
    let window = app.view().downgrade();
    app.cx().update(|window, _| window.remove_window());
    drop(app);
    cx.run_until_parked();
    assert!(window.upgrade().is_none());
}

/// The last frame is the whole one: another changes nothing.
#[track_caller]
fn assert_whole(app: &mut ViewTest<Workbench>, after: &str) {
    let last = app.elements();
    app.update(|_, window, _| window.refresh());
    assert_eq!(app.elements(), last, "after `{after}`");
}

/// A message that shows asks for no frame, so a part that needs a second frame to look right, or
/// one that moves and asks for none, would stay wrong under it. With `reduced` motion the first
/// frame is right; with motion, the one that ends what moves. A message of its own shows from
/// before each step until after its rest: the end of an earlier one would draw what stood still.
///
/// It does not notice bars that ask for no frame. The drag ends the hover of one button and begins
/// that of the other in the moment the slide begins, and their last frame finds the passed bar in
/// its place. The test after these is the one for them.
fn each_click_ends_in_a_whole_frame(cx: &mut TestAppContext, reduced: bool) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.update_appearance(|appearance| appearance.reduced_motion = reduced);
    let message = |app: &mut ViewTest<Workbench>| {
        app.advance(LIFE);
        // Again: the same one as before too.
        app.update(|wb, _, cx| {
            let text = Msg::DocumentsDraftCopied.into();
            wb.toasts.show_again(&text, geppui::now(cx));
            cx.notify();
        });
    };
    let rest = |app: &mut ViewTest<Workbench>, after: &str| {
        if reduced {
            assert_whole(app, after);
        }
        for _ in 0..5 {
            app.elapse(Duration::from_millis(200));
        }
        assert!(app.exists(TOAST), "after `{after}`");
        assert_whole(app, after);
    };
    for id in [
        "edit-layout",
        "catalog-tile-host-file-editor",
        "catalog-place-main",
        "edit-undo",
        "edit-redo",
        "catalog-toggle",
        "catalog-toggle",
        "catalog-tab-compositions",
        "composition-tile-system-focus",
        "composition-format-system-focus",
        "edit-undo",
    ] {
        message(app);
        app.click(id);
        rest(app, id);
    }
    message(app);
    two_bars(app);
    rest(app, "two bars");
    message(app);
    let at = pass_the_other_bar(app);
    rest(app, "a bar passed another");
    message(app);
    release(app, at);
    rest(app, "the bar was dropped");
    message(app);
    app.click("edit-cancel");
    rest(app, "edit-cancel");
}

#[gpui::test]
fn the_frame_that_brings_a_message_is_the_whole_one(cx: &mut TestAppContext) {
    each_click_ends_in_a_whole_frame(cx, true);
}

#[gpui::test]
fn what_moves_under_a_message_comes_to_its_end_by_itself(cx: &mut TestAppContext) {
    each_click_ends_in_a_whole_frame(cx, false);
}

/// The bars that a dragged one passes slide to their places by themselves: no message has to
/// show for that, and the pointer may stand still.
#[gpui::test]
fn the_bars_passed_by_a_dragged_one_slide_by_themselves(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.update_appearance(|appearance| appearance.reduced_motion = false);
    app.click("edit-layout");
    two_bars(app);
    app.advance(LIFE);
    assert!(!app.exists(TOAST));
    assert_eq!(busy(app), [""; 0]);
    let place = app.bounds(BAR_ONE).top();
    let from = app.bounds(BAR_TWO).top();
    let at = pass_the_other_bar(app);
    assert_eq!(app.bounds(BAR_TWO).top(), from, "it starts where it was");
    let mut before = from;
    for _ in 0..3 {
        assert_eq!(busy(app), ["motion"], "a test waits for the slide");
        app.elapse(Duration::from_millis(50));
        let now = app.bounds(BAR_TWO).top();
        assert!(now < before, "{before} to {now}");
        before = now;
    }
    assert_eq!(before, place, "it has the place of the other");
    // Held there, it asks for nothing more.
    assert_eq!(busy(app), [""; 0]);
    let asked = app.frames_requested();
    for _ in 0..5 {
        app.elapse(Duration::from_millis(100));
    }
    assert_eq!(app.frames_requested(), asked);
    release(app, at);
}
