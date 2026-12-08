//! The caret blink of the text controls: one rule for when a caret shows, and one timer for
//! every field and editor of the application.
//!
//! The rule is here, for both controls ([`CaretBlink`]). A control with the focus and a caret
//! to draw (not a selection in the text field, a caret on screen in the code editor) draws
//! it:
//! - blinking, in the window that is the active one, with reduced motion off: shown for
//!   [`PHASE_MS`], hidden for as long, and so on from the moment the blink restarted;
//! - steady, always shown, with reduced motion on or in a window that is not the active one;
//! - held in the phase it is in while the motion clock is frozen.
//!
//! The blink restarts shown when the focus arrives, when the control's window becomes the
//! active one again, and at an edit or a caret move. Each control keeps that moment and
//! paints the caret from it and the motion clock, so what a caret looks like at an instant
//! never depends on this module's timer.
//!
//! The timer only repaints. A control that paints a caret which will change asks, in that
//! paint, to be drawn again when the caret's phase ends ([`Caret::keep`]); the clock holds
//! one timer for the earliest of those moments, notifies the controls whose moment came and
//! forgets them. Drawn again, they ask for their next phase. A control that paints no caret,
//! a steady one or a held one takes its request back, and one that is no longer drawn never
//! asks again: with no request left the timer is not armed again, so nothing wakes the
//! application for a caret that does not blink. A control that still draws its blinking
//! caret where nobody sees it (clipped by what holds it) keeps asking.
//!
//! Nothing watches the window's activation. The UI framework draws a window again whenever
//! it becomes or stops being the active one; in that draw the control finds the change,
//! restarts its blink or takes its request back, and nothing stays armed for a window that
//! stays as it is. Were that draw not to come, the cost stays on the cheap side: a control
//! arms only in a paint that saw its window active, so a window that stopped being active
//! costs at most the one timer already armed (it comes due, the control is drawn once or not
//! at all, and nothing is armed again), and a window that became active keeps a steady caret
//! until it is next drawn. A window that drew nothing while it was not active (minimised,
//! then restored) resumes the blink in the phase it had, which may be the hidden one.
//!
//! One timer at most is armed at any time, whatever the number of controls and windows, and
//! it is never replaced: a restarted blink moves the control's request later, the timer still
//! comes due at the earlier moment, finds nothing to do and waits for the rest. It therefore
//! stays armed for at most one phase after the last request went, and wakes nobody then.
//!
//! One control asks at a time: the one with the focus in the active window. Its request is
//! never earlier than the armed timer, because a blink that starts or restarts ends its
//! phase a whole phase later, when no timer armed before can still be waiting, and one that
//! goes on (motion turned back on, a caret scrolled back into view) ends its phase where the
//! timer armed for it already waits, or later. The clock does not depend on that: were two
//! controls to ask at once (two windows reported active), a request earlier than the armed
//! timer would be drawn when the timer comes due, less than a phase after its moment, and
//! the next ones on time.
//!
//! The module is private to the crate: both controls live here. A text control that moves
//! to a crate of its own needs [`CaretBlink`] offered to it, or it would arm a timer of its
//! own and keep a rule of its own.
use std::time::Duration;

use gpui::{AnyWeakEntity, App, AppContext, Context, Entity, EntityId, Global, Window};

use crate::appearance;

/// How long a caret shows, and how long it then hides, in milliseconds.
const PHASE_MS: f64 = 500.0;

/// The phases that began since the blink restarted at `restarted`, at clock time `now`.
fn phases(restarted: f64, now: f64) -> u64 {
    ((now - restarted).max(0.0) / PHASE_MS) as u64
}

/// Whether a caret whose blink restarted at clock time `restarted` shows at `now`: it shows
/// for the first phase, hides for the next, and so on.
fn shows(restarted: f64, now: f64) -> bool {
    phases(restarted, now).is_multiple_of(2)
}

/// The clock time at which the phase a caret is in at `now` ends.
fn phase_end(restarted: f64, now: f64) -> f64 {
    restarted + (phases(restarted, now) + 1) as f64 * PHASE_MS
}

/// How long the timer waits for the clock time `due`, from `now`: whole milliseconds, up to
/// `due` and not short of it, but never longer than a phase (a clock that jumped is looked
/// at again a phase later) and never less than a millisecond.
fn wait(due: f64, now: f64) -> Duration {
    Duration::from_millis((due - now).ceil().clamp(1.0, PHASE_MS) as u64)
}

/// One text control's blink: the moment it restarted, kept by the control and brought up to
/// date each time the control renders.
#[derive(Default)]
pub(crate) struct CaretBlink {
    /// The clock time the blink restarted at.
    restarted: f64,
    /// At its last render the control had the focus in the active window.
    attended: bool,
}

impl CaretBlink {
    /// Restarts the blink with a shown caret: an edit or a caret move.
    pub(crate) fn restart(&mut self, cx: &App) {
        self.restarted = appearance(cx).clock.now();
    }

    /// Called by the control each time it renders, with whether it has the focus: the blink
    /// restarts with a shown caret when the focus arrives and when the control's window
    /// becomes the active one again.
    pub(crate) fn render(&mut self, focused: bool, window: &Window, cx: &App) {
        let attended = focused && window.is_window_active();
        if attended && !self.attended {
            self.restart(cx);
        }
        self.attended = attended;
    }

    /// How the control draws its caret in a paint for the clock time `now`. `has_caret` says
    /// whether it has one to draw at all: the focus, and a caret rather than a selection or
    /// a caret outside its view.
    pub(crate) fn caret(&self, has_caret: bool, now: f64, window: &Window, cx: &App) -> Caret {
        let appearance = appearance(cx);
        let steady = appearance.reduced_motion || !window.is_window_active();
        // A frozen clock never reaches the phase's end.
        let blinks = has_caret && !steady && !appearance.clock.frozen();
        Caret {
            shown: has_caret && (steady || shows(self.restarted, now)),
            due: blinks.then(|| phase_end(self.restarted, now)),
        }
    }
}

/// A control's caret in one paint ([`CaretBlink::caret`]).
#[derive(Clone, Copy)]
pub(crate) struct Caret {
    shown: bool,
    /// The clock time the caret's phase ends, while it blinks.
    due: Option<f64>,
}

impl Caret {
    /// Whether the paint draws the caret.
    pub(crate) fn shown(self) -> bool {
        self.shown
    }

    /// Called by `control` each time it paints, with the caret of that paint: a blinking
    /// caret is drawn again when its phase ends, and any other takes the control's request
    /// back.
    pub(crate) fn keep<T: 'static>(self, control: &Entity<T>, cx: &mut App) {
        let id = control.entity_id();
        let Some(due) = self.due else {
            // Most controls never asked: only one that did has something to take back.
            let asked = cx
                .try_global::<Shared>()
                .filter(|shared| shared.0.read(cx).due(id).is_some())
                .map(|shared| shared.0.clone());
            if let Some(blink) = asked {
                blink.update(cx, |blink, _| blink.forget(id));
            }
            return;
        };
        let blink = shared(cx);
        if blink.read(cx).due(id) != Some(due) {
            let control = AnyWeakEntity::from(control.downgrade());
            blink.update(cx, |blink, cx| blink.ask(control, due, cx));
        }
    }
}

/// The application's blink clock, made when the first caret blinks.
struct Shared(Entity<Blink>);

impl Global for Shared {}

fn shared(cx: &mut App) -> Entity<Blink> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    let blink = cx.new(|_| Blink::default());
    cx.set_global(Shared(blink.clone()));
    blink
}

/// The controls waiting for their caret's phase to end, and whether the timer is armed.
#[derive(Default)]
struct Blink {
    /// Each waiting control with the clock time its caret's phase ends; one entry per control.
    waiting: Vec<(AnyWeakEntity, f64)>,
    /// The one timer is armed.
    armed: bool,
}

impl Blink {
    /// The clock time `control` waits for.
    fn due(&self, control: EntityId) -> Option<f64> {
        let found = self.waiting.iter().find(|(c, _)| c.entity_id() == control);
        found.map(|(_, due)| *due)
    }

    fn forget(&mut self, control: EntityId) {
        self.waiting.retain(|(c, _)| c.entity_id() != control);
    }

    /// `control` is notified at clock time `due` (in place of the time it waited for), and
    /// the timer is armed unless it already is.
    fn ask(&mut self, control: AnyWeakEntity, due: f64, cx: &mut Context<Self>) {
        self.forget(control.entity_id());
        self.waiting.push((control, due));
        if self.armed {
            return;
        }
        self.armed = true;
        let first = wait(due, appearance(cx).clock.now());
        cx.spawn(async move |this, cx| {
            let mut wait = first;
            loop {
                cx.background_executor().timer(wait).await;
                match this.update(cx, |blink, cx| blink.tick(cx)) {
                    Ok(Some(next)) => wait = next,
                    // No caret waits any more, or the application ended.
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// The timer came due: the controls whose time came are notified and forgotten. Returns
    /// how long the timer waits for the earliest of the others, or `None` to end it.
    fn tick(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        let clock = appearance(cx).clock;
        let now = clock.now();
        let app: &mut App = cx;
        self.waiting.retain(|(control, due)| {
            // A frozen clock never reaches a phase's end.
            if clock.frozen() {
                return false;
            }
            if *due > now {
                return control.is_upgradable();
            }
            if let Some(control) = control.upgrade() {
                app.notify(control.entity_id());
            }
            false
        });
        let next = self.waiting.iter().map(|(_, due)| *due).reduce(f64::min);
        self.armed = next.is_some();
        next.map(|due| wait(due, now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caret_shows_for_a_phase_and_hides_for_the_next() {
        for (now, shown) in [
            (1_000.0, true),
            (1_499.9, true),
            (1_500.0, false),
            (1_999.9, false),
            (2_000.0, true),
            (2_500.0, false),
        ] {
            assert_eq!(shows(1_000.0, now), shown, "at {now}");
        }
        // A clock behind the restart (it never is) shows the caret.
        assert!(shows(1_000.0, 400.0));
    }

    #[test]
    fn a_phase_ends_a_whole_number_of_phases_after_the_restart() {
        assert_eq!(phase_end(1_000.0, 1_000.0), 1_500.0);
        assert_eq!(phase_end(1_000.0, 1_499.9), 1_500.0);
        assert_eq!(phase_end(1_000.0, 1_500.0), 2_000.0);
        assert_eq!(phase_end(1_000.3, 2_700.0), 3_000.3);
    }

    #[test]
    fn the_timer_waits_whole_milliseconds_up_to_the_phase_end_and_a_phase_at_most() {
        assert_eq!(wait(1_500.0, 1_000.0), Duration::from_millis(500));
        assert_eq!(wait(1_500.0, 1_008.4), Duration::from_millis(492));
        // Due already, or a clock that jumped: one millisecond, and at most a phase.
        assert_eq!(wait(1_500.0, 1_500.0), Duration::from_millis(1));
        assert_eq!(wait(1_500.0, 1_600.0), Duration::from_millis(1));
        assert_eq!(wait(9_000.0, 1_000.0), Duration::from_millis(500));
    }
}
