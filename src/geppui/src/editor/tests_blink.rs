//! The code editor's caret blink: when its carets show, and what the view arms for them
//! (`docs/development/testing.md`, "Counted work"). Time is the test's; nothing sleeps.
use std::time::Duration;

use gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, TestAppContext, Window, div, px,
};

use super::CodeEditor;
use crate::testing::{FiredTimers, RenderProbe, ViewTest};

/// The delayed highlights follow a caret move by this long (the view's own one-shot timer).
const HIGHLIGHTS: Duration = Duration::from_millis(50);

/// An editor of forty lines in a view that shows about ten, counting the window's redraws;
/// the root takes the focus away from it.
struct Notes {
    away: FocusHandle,
    editor: Entity<CodeEditor>,
    renders: RenderProbe,
}

impl Render for Notes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.bump();
        div()
            .track_focus(&self.away)
            .size_full()
            .child(div().w(px(400.0)).h(px(200.0)).child(self.editor.clone()))
    }
}

/// The editor in the active window, with motion (a view test opens with reduced motion on).
fn notes(cx: &mut TestAppContext) -> (ViewTest<Notes>, RenderProbe) {
    let (mut view, renders) = notes_with_reduced_motion(cx);
    view.update_appearance(|appearance| appearance.reduced_motion = false);
    (view, renders)
}

/// The editor in the active window (a view test opens in a window that is not active).
fn notes_with_reduced_motion(cx: &mut TestAppContext) -> (ViewTest<Notes>, RenderProbe) {
    let renders = RenderProbe::new();
    let probe = renders.clone();
    let mut view = ViewTest::open(cx, (480.0, 320.0), |_, cx| Notes {
        away: cx.focus_handle(),
        editor: cx.new(|cx| {
            let mut editor = CodeEditor::new("notes", cx);
            let lines: Vec<String> = (1..=40).map(|line| format!("line {line}")).collect();
            editor.set_text(&lines.join("\n"), cx);
            editor
        }),
        renders,
    });
    view.activate();
    (view, probe)
}

/// Moves the focus to the root, as a click outside the controls would.
fn leave(view: &mut ViewTest<Notes>) {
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

/// How many carets the last frame drew.
fn carets(view: &ViewTest<Notes>) -> usize {
    view.read(|notes, cx| notes.editor.read(cx).carets_shown())
}

/// Gives the editor the focus with a click and lets its delayed highlights come: what stays
/// armed after that is for the blink.
fn focus(view: &mut ViewTest<Notes>) {
    view.click("notes");
    view.advance(HIGHLIGHTS);
}

/// The focus arriving restarts the blink shown by itself, with no click, edit or caret move
/// to do it: given from the keyboard's side at a moment the editor's earlier phase would
/// hide its caret.
#[gpui::test]
fn the_focus_arriving_without_the_pointer_restarts_the_blink_shown(cx: &mut TestAppContext) {
    let (mut view, _) = notes(cx);
    // The editor's blink last restarted when it was made, at 0 ms: 700 ms later that blink
    // would be in its hidden phase, with 300 ms of it left.
    view.advance(ms(700));
    assert_eq!(carets(&view), 0);
    view.update(|root, window, cx| {
        let editor = root.editor.focus_handle(cx);
        window.focus(&editor, cx);
    });
    assert_eq!(carets(&view), 1, "shown as the focus arrives");
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert_eq!(carets(&view), 0, "hidden a whole phase later");
}

#[gpui::test]
fn a_focused_editor_arms_one_blink(cx: &mut TestAppContext) {
    let (mut view, renders) = notes(cx);
    view.assert_quiet();
    // The click moves the caret: the view's one-shot timer for the delayed highlights, and
    // the blink.
    view.click("notes");
    assert_eq!(
        view.fire_timers(),
        FiredTimers {
            awaited: 2,
            unawaited: 0,
            elapsed: ms(500),
        }
    );
    // From there the one timer, for each phase.
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    // The focus leaves 100 ms into a phase. The timer is never replaced, so it stays armed
    // until its time, 400 ms later, wakes nobody (the window is not drawn again) and is not
    // armed again.
    view.advance(ms(100));
    leave(&mut view);
    renders.take();
    view.elapse(ms(399));
    assert_eq!(view.fire_timers(), one_timer(ms(1)));
    view.assert_quiet();
    view.elapse(ms(10_000));
    view.assert_quiet();
    // `fire_timers` redrew the window once, as it does whenever it fired something; nothing
    // else did.
    assert_eq!(renders.take(), 1);
}

#[gpui::test]
fn reduced_motion_arms_no_blink(cx: &mut TestAppContext) {
    let (mut view, _) = notes_with_reduced_motion(cx);
    view.assert_quiet();
    focus(&mut view);
    assert_eq!(carets(&view), 1);
    view.assert_quiet();
    // Steady: the caret still shows where the blink would hide it.
    view.advance(ms(500));
    assert_eq!(carets(&view), 1);
    view.assert_quiet();
    // Motion comes back while the editor has the focus: the blink goes on from where it
    // started, on one timer; reduced again, the timer lapses.
    view.update_appearance(|appearance| appearance.reduced_motion = false);
    assert_eq!(carets(&view), 0, "the second phase since the click");
    assert_eq!(view.fire_timers(), one_timer(ms(450)));
    assert_eq!(carets(&view), 1);
    view.update_appearance(|appearance| appearance.reduced_motion = true);
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert_eq!(carets(&view), 1);
    view.assert_quiet();
}

/// The editor holds its window's focus whether or not the window is the active one. While it
/// is not, the carets are steady: shown, with nothing armed for them. Nothing but the
/// window's own redraw at the change tells the editor (`elapse` and `deactivate` ask for no
/// redraw).
#[gpui::test]
fn the_carets_are_steady_in_a_window_that_is_not_active(cx: &mut TestAppContext) {
    let (mut view, renders) = notes(cx);
    focus(&mut view);
    // The window stops being the active one 100 ms into the carets' hidden phase.
    view.elapse(ms(550));
    assert_eq!(carets(&view), 0);
    view.deactivate();
    assert!(!view.cx().update(|window, _| window.is_window_active()));
    assert_eq!(carets(&view), 1, "shown as the window stops being active");
    // The timer armed before lapses at the end of that phase, 400 ms later, and wakes nobody.
    renders.take();
    view.elapse(ms(400));
    view.assert_quiet();
    view.elapse(ms(10_600));
    assert_eq!(carets(&view), 1, "steady");
    view.assert_quiet();
    assert_eq!(renders.take(), 0, "nothing is drawn while nothing changes");
}

/// The blink restarts shown when the window is the active one again, as it does when the
/// focus arrives, and the editor repaints itself from that moment.
#[gpui::test]
fn the_carets_blink_again_from_shown_when_the_window_is_active_again(cx: &mut TestAppContext) {
    let (mut view, renders) = notes(cx);
    focus(&mut view);
    view.deactivate();
    // Active again 100 ms into what would be a hidden phase of the blink it left.
    view.elapse(ms(1_550));
    view.assert_quiet();
    view.activate();
    assert_eq!(carets(&view), 1, "shown as the window becomes active");
    renders.take();
    view.elapse(ms(499));
    assert_eq!(carets(&view), 1);
    assert_eq!(renders.take(), 0, "nothing is drawn within a phase");
    view.elapse(ms(1));
    assert_eq!(carets(&view), 0, "hidden 500 ms after the activation");
    assert_eq!(renders.take(), 1, "one redraw for the phase change");
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert_eq!(carets(&view), 1);
}

/// The focus arriving in a window that is not the active one arms no blink either.
#[gpui::test]
fn an_editor_focused_in_a_window_that_is_not_active_arms_no_blink(cx: &mut TestAppContext) {
    let (mut view, _) = notes(cx);
    view.deactivate();
    focus(&mut view);
    assert_eq!(carets(&view), 1);
    view.assert_quiet();
    view.elapse(ms(700));
    assert_eq!(carets(&view), 1, "steady");
    view.assert_quiet();
    // The window becomes the active one: the blink starts there, on one timer.
    view.activate();
    assert_eq!(carets(&view), 1);
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert_eq!(carets(&view), 0);
}

#[gpui::test]
fn the_carets_show_500_ms_hide_500_ms_and_restart_shown(cx: &mut TestAppContext) {
    let (mut view, _) = notes(cx);
    assert_eq!(carets(&view), 0, "no caret without the focus");
    // The editor is 200 ms old when the focus arrives: the blink starts there.
    view.advance(ms(200));
    view.click("notes");
    assert_eq!(carets(&view), 1, "shown as the focus arrives");
    view.advance(ms(499));
    assert_eq!(carets(&view), 1);
    view.advance(ms(1));
    assert_eq!(carets(&view), 0, "hidden after 500 ms");
    view.advance(ms(499));
    assert_eq!(carets(&view), 0);
    view.advance(ms(1));
    assert_eq!(carets(&view), 1, "shown again after 1,000 ms");
    // An edit 300 ms into a phase restarts the blink: shown for 500 ms from the edit.
    view.advance(ms(300));
    view.type_text("ab");
    view.advance(ms(499));
    assert_eq!(carets(&view), 1, "an edit restarts the blink");
    view.advance(ms(1));
    assert_eq!(carets(&view), 0);
    // A caret move restarts it as well, from the hidden phase.
    view.advance(ms(100));
    view.press("left");
    assert_eq!(carets(&view), 1, "a caret move restarts the blink");
    view.advance(ms(499));
    assert_eq!(carets(&view), 1);
    view.advance(ms(1));
    assert_eq!(carets(&view), 0);
    // The focus leaves and comes back in the hidden phase: shown from that moment.
    leave(&mut view);
    assert_eq!(carets(&view), 0);
    view.advance(ms(700));
    view.click("notes");
    assert_eq!(carets(&view), 1, "the focus coming back restarts the blink");
    view.advance(ms(500));
    assert_eq!(carets(&view), 0);
}

/// The clock repaints the editor when a phase ends: nothing else redraws the window here
/// (`elapse` moves time without a redraw), so what the last frame drew is what a person sees.
#[gpui::test]
fn the_carets_change_on_screen_the_moment_their_phase_ends(cx: &mut TestAppContext) {
    let (mut view, renders) = notes(cx);
    view.elapse(ms(200));
    view.click("notes");
    // The delayed highlights redraw once, 50 ms after the click.
    view.elapse(HIGHLIGHTS);
    renders.take();
    view.elapse(ms(449));
    assert_eq!(carets(&view), 1);
    assert_eq!(renders.take(), 0, "nothing is drawn within a phase");
    view.elapse(ms(1));
    assert_eq!(carets(&view), 0, "hidden 500 ms after the focus arrived");
    assert_eq!(renders.take(), 1, "one redraw for the phase change");
    view.elapse(ms(500));
    assert_eq!(carets(&view), 1);
    assert_eq!(renders.take(), 1);
}

#[gpui::test]
fn an_editor_that_shows_no_blinking_caret_arms_nothing(cx: &mut TestAppContext) {
    let (mut view, _) = notes(cx);
    focus(&mut view);
    assert_eq!(view.fire_timers(), one_timer(ms(450)));
    // The caret's line scrolled out of the view: no caret on screen, nothing to blink. The
    // timer armed before lapses.
    view.update(|notes, _, cx| {
        notes
            .editor
            .update(cx, |editor, cx| editor.set_scroll_offset((0.0, 500.0), cx));
    });
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert_eq!(carets(&view), 0);
    view.assert_quiet();
    // Scrolled back, the caret blinks on from where it started.
    view.update(|notes, _, cx| {
        notes
            .editor
            .update(cx, |editor, cx| editor.set_scroll_offset((0.0, 0.0), cx));
    });
    assert_eq!(carets(&view), 1);
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert_eq!(carets(&view), 0);
    // A frozen clock holds the carets as they are: nothing is armed for them.
    view.update_appearance(|appearance| {
        let now = appearance.clock.now();
        appearance.clock.freeze(Some(now));
    });
    assert_eq!(view.fire_timers(), one_timer(ms(500)));
    assert_eq!(carets(&view), 0, "steady");
    view.assert_quiet();
}
