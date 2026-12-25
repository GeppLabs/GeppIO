//! The toast's rules, by the times that a test gives, and its one timer, in a small view.
use std::time::Duration;

use geppui::testing::{RenderProbe, ViewTest};
use gpui::{IntoElement, Render, TestAppContext, Window, div};

use super::*;
use crate::text::Msg;

const STARTED: Text = Text::new(Msg::EditStarted);
const CANCELED: Text = Text::new(Msg::EditGestureCancelled);

/// What is news now, with nothing that stays.
fn said(toasts: &mut Toasts) -> Option<Text> {
    let [first, second, third, message] = toasts.news(false);
    assert_eq!([first, second, third], [None, None, None]);
    message
}

#[test]
fn gone_after_3200_ms() {
    let mut toasts = Toasts::default();
    assert_eq!((toasts.latest(), toasts.text(0.0, false)), (None, None));
    toasts.show(&STARTED, 100.0);
    assert_eq!(toasts.text(100.0, false), Some(&STARTED));
    assert_eq!(toasts.text(3299.9, false), Some(&STARTED));
    assert!(toasts.lives(3299.9));
    assert_eq!(toasts.text(3300.0, false), None);
    assert!(!toasts.lives(3300.0));
    // Another one has all its time.
    toasts.show(&CANCELED, 5000.0);
    assert_eq!(toasts.text(8199.0, false), Some(&CANCELED));
    assert_eq!(toasts.text(8200.0, false), None);
    // It is still the latest one, for what shows it for longer.
    assert_eq!(toasts.latest(), Some((Some(&CANCELED), 5000.0)));
}

#[test]
fn a_repeated_message_does_not_restart() {
    let mut toasts = Toasts::default();
    toasts.show(&STARTED, 0.0);
    assert_eq!(said(&mut toasts), Some(STARTED));
    toasts.show(&STARTED, 3000.0);
    assert_eq!(said(&mut toasts), None, "it still shows");
    assert_eq!(toasts.text(3199.0, false), Some(&STARTED));
    assert_eq!(toasts.text(3200.0, false), None, "its time is the first's");
    // Once it is gone the same message is said, and shows only when it is another's turn.
    toasts.show(&STARTED, 4000.0);
    assert_eq!(said(&mut toasts), Some(STARTED));
    assert_eq!(toasts.text(4000.0, false), None);
    toasts.show(&CANCELED, 5000.0);
    toasts.show(&STARTED, 6000.0);
    assert_eq!(toasts.text(9199.0, false), Some(&STARTED));
    assert_eq!(said(&mut toasts), Some(STARTED));
    // What the end of a gesture did starts again, the same words too, and is said again.
    toasts.show_again(&STARTED, 9000.0);
    assert_eq!(said(&mut toasts), Some(STARTED));
    assert_eq!(toasts.text(12_199.0, false), Some(&STARTED));
    assert_eq!(toasts.text(12_200.0, false), None);
}

#[test]
fn hidden_during_a_gesture_and_shown_when_it_ends() {
    let mut toasts = Toasts::default();
    toasts.show(&STARTED, 0.0);
    assert_eq!(toasts.text(1000.0, true), None);
    assert!(toasts.lives(1000.0), "hidden, its time goes on");
    assert_eq!(toasts.news(true), [None, None, None, None]);
    // A gesture that ends in time leaves it the rest.
    assert_eq!(toasts.text(2000.0, false), Some(&STARTED));
    assert_eq!(said(&mut toasts), Some(STARTED));
    // One that asks for it again gives it all its time, however late, and it is not said again.
    toasts.rearm(8000.0);
    assert_eq!(said(&mut toasts), None);
    assert_eq!(toasts.text(11_199.0, false), Some(&STARTED));
    assert_eq!(toasts.text(11_200.0, false), None);
}

#[test]
fn a_message_taken_away_shows_nothing_until_the_next_one() {
    let mut toasts = Toasts::default();
    toasts.rearm(0.0);
    assert_eq!(toasts.latest(), None, "there was none");
    toasts.show(&STARTED, 0.0);
    toasts.clear(1000.0);
    assert_eq!(toasts.latest(), Some((None, 1000.0)));
    assert!(!toasts.lives(1000.0));
    assert_eq!(toasts.text(1000.0, false), None);
    assert_eq!(said(&mut toasts), None);
    toasts.rearm(1500.0);
    assert_eq!(toasts.latest(), Some((None, 1000.0)), "nothing shows again");
    // The next one shows, even when it repeats the last.
    toasts.show(&STARTED, 2000.0);
    assert_eq!(toasts.text(5199.0, false), Some(&STARTED));
    assert_eq!(said(&mut toasts), Some(STARTED));
}

#[test]
fn what_stays_is_news_when_it_comes_to_stay() {
    let mut toasts = Toasts::default();
    let small = || Some(Text::new(Msg::EditRegionTooSmall));
    toasts.stand([None, small(), None]);
    // A gesture hides the message, never what stays.
    toasts.show(&STARTED, 0.0);
    assert_eq!(toasts.news(true), [None, small(), None, None]);
    toasts.stand([None, small(), None]);
    assert_eq!(toasts.news(false), [None, None, None, Some(STARTED)]);
    toasts.stand([None, None, None]);
    assert_eq!(toasts.news(false), [None, None, None, None]);
    toasts.stand([None, small(), None]);
    assert_eq!(toasts.news(false), [None, small(), None, None]);
}

/// A view that draws a toast's words and counts its frames.
#[derive(Default)]
struct Shows {
    toasts: Toasts,
    drawn: RenderProbe,
    shown: Option<Text>,
}

impl Render for Shows {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn.bump();
        let now = geppui::now(cx);
        self.toasts
            .end_on_time(now, |view: &mut Self| &mut view.toasts, cx);
        self.shown = self.toasts.text(now, false).cloned();
        div()
    }
}

/// The view that `change` changed, drawn; its frames so far are not counted.
fn changed(view: &mut ViewTest<Shows>, change: impl FnOnce(&mut Toasts, f64)) {
    view.update(|shows, _, cx| {
        change(&mut shows.toasts, geppui::now(cx));
        cx.notify();
    });
    view.read(|shows, _| shows.drawn.take());
}

/// Time passes and nothing else asks for a frame: what shows then, and the frames it took.
fn after(view: &mut ViewTest<Shows>, ms: u64) -> (Option<Text>, usize) {
    view.elapse(Duration::from_millis(ms));
    view.read(|shows, _| (shows.shown.clone(), shows.drawn.take()))
}

#[gpui::test]
fn one_timer_ends_what_shows_with_one_frame(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (100.0, 100.0), |_, _| Shows::default());
    let view = &mut view;
    changed(view, |toasts, now| toasts.show(&STARTED, now));
    assert_eq!(after(view, 3199), (Some(STARTED), 0));
    assert_eq!(after(view, 1), (None, 1));
    view.assert_quiet();
    // The same timer goes on for the message that takes the place of another.
    changed(view, |toasts, now| toasts.show(&CANCELED, now));
    assert_eq!(after(view, 1000), (Some(CANCELED), 0));
    changed(view, |toasts, now| toasts.show(&STARTED, now));
    assert_eq!(after(view, 2200), (Some(STARTED), 0), "the other's end");
    assert_eq!(after(view, 999), (Some(STARTED), 0));
    assert_eq!(after(view, 1), (None, 1));
    view.assert_quiet();
}

#[gpui::test]
fn a_message_that_comes_meanwhile_arms_no_second_timer(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (100.0, 100.0), |_, _| Shows::default());
    let view = &mut view;
    changed(view, |toasts, now| toasts.show(&STARTED, now));
    assert_eq!(after(view, 1000), (Some(STARTED), 0));
    changed(view, |toasts, now| toasts.show(&CANCELED, now));
    let timers = view.fire_timers();
    assert_eq!((timers.awaited, timers.unawaited), (1, 0));
    assert_eq!(timers.elapsed, Duration::from_millis(2200));
}

#[gpui::test]
fn a_window_that_closes_takes_the_timer(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (100.0, 100.0), |_, _| Shows::default());
    changed(&mut view, |toasts, now| toasts.show(&STARTED, now));
    let shows = view.view().downgrade();
    view.cx().update(|window, _| window.remove_window());
    drop(view);
    // What nothing holds any more goes at the end of the application's next update.
    cx.update(|_| ());
    cx.run_until_parked();
    assert!(shows.upgrade().is_none(), "the wait does not hold the view");
    // The clock goes to the end of the message, and nothing is left to wake.
    let scheduler = cx.dispatcher.scheduler().clone();
    scheduler.advance_clock_to_next_timer();
    scheduler.tick();
    assert_eq!(scheduler.pending_task_counts(), (0, 0));
}

#[gpui::test]
fn a_message_taken_away_takes_its_timer(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (100.0, 100.0), |_, _| Shows::default());
    let view = &mut view;
    changed(view, |toasts, now| toasts.show(&STARTED, now));
    changed(view, |toasts, now| toasts.clear(now));
    assert_eq!(after(view, 3200), (None, 0));
    changed(view, |toasts, now| toasts.show(&STARTED, now));
    let timers = view.fire_timers();
    let end = Duration::from_millis(TOAST_MS as u64);
    assert_eq!((timers.awaited, timers.unawaited), (1, 0));
    assert_eq!(timers.elapsed, end);
}
