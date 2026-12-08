//! The text field's caret blink: when the caret shows, and what the field arms for it
//! (`docs/development/testing.md`, "Counted work"). Time is the test's; nothing sleeps.
use std::time::Duration;

use gpui::{
    AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, TestAppContext, Window, div, px,
};

use crate::testing::{FiredTimers, RenderProbe, ViewTest};
use crate::{CodeEditor, TextField};

/// Two fields and an editor, counting the window's redraws; the root takes the focus away
/// from them.
struct Form {
    away: FocusHandle,
    /// The field `name` is not drawn.
    name_hidden: bool,
    name: Entity<TextField>,
    other: Entity<TextField>,
    notes: Entity<CodeEditor>,
    renders: RenderProbe,
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.bump();
        div()
            .track_focus(&self.away)
            .size_full()
            .flex()
            .flex_col()
            .children((!self.name_hidden).then(|| div().w(px(200.0)).child(self.name.clone())))
            .child(div().w(px(200.0)).child(self.other.clone()))
            .child(div().w(px(400.0)).h(px(120.0)).child(self.notes.clone()))
    }
}

/// The form in a window, with motion (a view test opens with reduced motion on).
fn form(cx: &mut TestAppContext) -> (ViewTest<Form>, RenderProbe) {
    let (mut view, renders) = form_with_reduced_motion(cx);
    view.update_appearance(|appearance| appearance.reduced_motion = false);
    (view, renders)
}

fn form_with_reduced_motion(cx: &mut TestAppContext) -> (ViewTest<Form>, RenderProbe) {
    let renders = RenderProbe::new();
    let probe = renders.clone();
    let view = ViewTest::open(cx, (480.0, 320.0), |_, cx| Form {
        away: cx.focus_handle(),
        name_hidden: false,
        name: cx.new(|cx| TextField::new("name", cx)),
        other: cx.new(|cx| TextField::new("other", cx)),
        notes: cx.new(|cx| CodeEditor::new("notes", cx)),
        renders,
    });
    (view, probe)
}

/// Moves the focus to the root, as a click outside the controls would.
fn leave(view: &mut ViewTest<Form>) {
    view.update(|root, window, cx| window.focus(&root.away, cx));
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// One timer with its task held, due `after` from the call, and no other.
fn one_timer(after: Duration) -> FiredTimers {
    FiredTimers {
        awaited: 1,
        unawaited: 0,
        elapsed: after,
    }
}

/// Whether the last frame drew the caret of the field `name`.
fn caret(view: &ViewTest<Form>) -> bool {
    view.read(|form, cx| form.name.read(cx).caret_shown())
}

#[gpui::test]
fn a_focused_text_field_arms_one_blink(cx: &mut TestAppContext) {
    let (mut view, renders) = form(cx);
    // Two fields and an editor that nobody focused: nothing is armed.
    view.assert_quiet();
    view.click("name");
    // The one timer, due when the caret's first phase ends; then for each phase after it.
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    // The focus moves to the other field 200 ms into a phase. The timer armed for the first
    // field is still the only one: it comes due 300 ms later, finds the other field's caret
    // 200 ms short of its phase's end and waits for that.
    view.advance(ms(200));
    view.click("other");
    assert_eq!(view.fire_timers(), one_timer(ms(300)));
    assert_eq!(view.fire_timers(), one_timer(ms(200)));
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    // The focus leaves 100 ms into a phase. The timer is never replaced, so it stays armed
    // until its time, 400 ms later, wakes nobody (the window is not drawn again) and is not
    // armed again.
    view.advance(ms(100));
    leave(&mut view);
    renders.take();
    view.elapse(ms(400));
    view.assert_quiet();
    view.elapse(ms(10_000));
    view.assert_quiet();
    assert_eq!(renders.take(), 0, "nothing was drawn after the focus left");
}

/// A field that goes away while its caret blinks (a dialog closed, a panel no longer shown)
/// leaves the timer armed for the rest of that phase, and nothing after it.
#[gpui::test]
fn a_blinking_field_that_goes_away_leaves_one_lapse_and_then_nothing(cx: &mut TestAppContext) {
    // No longer drawn, while it still holds the focus.
    let (mut view, _) = form(cx);
    view.click("name");
    view.advance(ms(100));
    view.update(|root, _, cx| {
        root.name_hidden = true;
        cx.notify();
    });
    assert_eq!(view.fire_timers(), one_timer(ms(400)));
    view.assert_quiet();
    // Dropped, another field in its place.
    let (mut view, _) = form(cx);
    view.click("name");
    view.advance(ms(100));
    view.update(|root, _, cx| {
        root.name = cx.new(|cx| TextField::new("name", cx));
        cx.notify();
    });
    assert_eq!(view.fire_timers(), one_timer(ms(400)));
    view.assert_quiet();
}

/// Today's behaviour, kept: reduced motion steadies the editor's carets and not the text
/// field's, so a focused field arms its blink with reduced motion on as well.
#[gpui::test]
fn a_focused_text_field_blinks_with_reduced_motion_too(cx: &mut TestAppContext) {
    let (mut view, _) = form_with_reduced_motion(cx);
    view.assert_quiet();
    view.click("name");
    assert!(caret(&view));
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert!(!caret(&view), "hidden in its second phase");
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert!(caret(&view));
}

#[gpui::test]
fn the_caret_shows_500_ms_hides_500_ms_and_restarts_shown(cx: &mut TestAppContext) {
    let (mut view, _) = form(cx);
    assert!(!caret(&view), "no caret without the focus");
    // The field is 200 ms old when the focus arrives: the blink starts there.
    view.advance(ms(200));
    view.click("name");
    assert!(caret(&view), "shown as the focus arrives");
    view.advance(ms(499));
    assert!(caret(&view));
    view.advance(ms(1));
    assert!(!caret(&view), "hidden after 500 ms");
    view.advance(ms(499));
    assert!(!caret(&view));
    view.advance(ms(1));
    assert!(caret(&view), "shown again after 1,000 ms");
    // An edit 300 ms into a phase restarts the blink: shown for 500 ms from the edit.
    view.advance(ms(300));
    view.type_text("ab");
    view.advance(ms(499));
    assert!(caret(&view), "an edit restarts the blink");
    view.advance(ms(1));
    assert!(!caret(&view));
    // A caret move restarts it as well, from the hidden phase.
    view.advance(ms(100));
    view.press("left");
    assert!(caret(&view), "a caret move restarts the blink");
    view.advance(ms(499));
    assert!(caret(&view));
    view.advance(ms(1));
    assert!(!caret(&view));
    // The focus leaves and comes back in the hidden phase: shown from that moment.
    leave(&mut view);
    assert!(!caret(&view));
    view.advance(ms(700));
    view.click("name");
    assert!(caret(&view), "the focus coming back restarts the blink");
    view.advance(ms(500));
    assert!(!caret(&view));
}

/// The clock repaints the field when a phase ends: nothing else redraws the window here
/// (`elapse` moves time without a redraw), so what the last frame drew is what a person sees.
#[gpui::test]
fn the_caret_changes_on_screen_the_moment_its_phase_ends(cx: &mut TestAppContext) {
    let (mut view, renders) = form(cx);
    view.elapse(ms(200));
    view.click("name");
    renders.take();
    view.elapse(ms(499));
    assert!(caret(&view));
    assert_eq!(renders.take(), 0, "nothing is drawn within a phase");
    view.elapse(ms(1));
    assert!(!caret(&view), "hidden 500 ms after the focus arrived");
    assert_eq!(renders.take(), 1, "one redraw for the phase change");
    view.elapse(ms(500));
    assert!(caret(&view));
    // An edit 300 ms into a phase: the next change comes 500 ms after the edit, not sooner.
    view.elapse(ms(300));
    view.type_text("a");
    renders.take();
    view.elapse(ms(499));
    assert!(caret(&view));
    assert_eq!(renders.take(), 0, "the earlier phase's end draws nothing");
    view.elapse(ms(1));
    assert!(!caret(&view));
    assert_eq!(renders.take(), 1);
}

#[gpui::test]
fn a_field_that_shows_no_blinking_caret_arms_nothing(cx: &mut TestAppContext) {
    let (mut view, _) = form(cx);
    view.click("name");
    view.type_text("abc");
    // A selection in place of the caret: nothing blinks. The timer armed before lapses.
    view.press("ctrl-a");
    assert!(!caret(&view));
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    view.assert_quiet();
    // The caret back: one timer again.
    view.press("right");
    assert!(caret(&view));
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    // A frozen clock holds the caret as it is: nothing is armed for it.
    view.press("right");
    view.update_appearance(|appearance| {
        let now = appearance.clock.now();
        appearance.clock.freeze(Some(now));
    });
    assert!(caret(&view));
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert!(caret(&view), "steady");
    view.assert_quiet();
}

/// Today's behaviour, kept: the field holds its window's focus whether or not the window is
/// the active one, and its caret blinks on.
#[gpui::test]
fn the_caret_blinks_on_in_a_window_that_is_not_active(cx: &mut TestAppContext) {
    let (mut view, _) = form(cx);
    view.click("name");
    view.cx().deactivate_window();
    view.settle();
    assert!(!view.cx().update(|window, _| window.is_window_active()));
    assert!(caret(&view));
    view.elapse(ms(500));
    assert!(!caret(&view));
    view.elapse(ms(500));
    assert!(caret(&view));
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
}

/// Two windows, a focused field in each: both carets blink, each from its own start, on one
/// timer.
#[gpui::test]
fn two_windows_share_the_one_timer(cx: &mut TestAppContext) {
    let (mut first, _) = form(cx);
    let (mut second, _) = form(cx);
    first.click("name");
    second.advance(ms(200));
    second.click("name");
    // The first window's caret hides 300 ms later, the second's 200 ms after that.
    first.elapse(ms(299));
    assert!(caret(&first) && caret(&second));
    first.elapse(ms(1));
    assert!(!caret(&first) && caret(&second));
    first.elapse(ms(200));
    assert!(!caret(&first) && !caret(&second));
    // One timer serves both: the next phase to end is the first window's, 300 ms away.
    assert_eq!(first.fire_timers(), one_timer(ms(300)));
    assert_eq!(first.fire_timers(), one_timer(ms(200)));
}
