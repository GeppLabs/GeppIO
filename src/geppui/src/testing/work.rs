//! Work a view still has outstanding once it settled: frames asked for, tasks queued and
//! timers armed. A view at rest has none ([`ViewTest::assert_quiet`]).
//!
//! Everything here is counted on the test executor and the test window; nothing reads a
//! clock of the machine. The UI framework's diagnostic state and its test scheduler are
//! read only in this module: the one place to adapt when the framework changes them.
//! [`ViewTest::fire_timers`] relies on how that scheduler steps (it lets due timers go
//! before it runs any task) and fails, naming this module, when a step does otherwise.
use std::time::Duration;

use super::ViewTest;
use crate::Appearance;

/// The due times one [`ViewTest::fire_timers`] steps through at most. Timers armed at a call
/// are finite; more steps than this mean the scheduler ran tasks that armed new ones.
const DUE_TIMES: usize = 10_000;

/// The timers [`ViewTest::fire_timers`] fired. A test that allows a number of timers asserts
/// both counts (`awaited` equal to that number and `unawaited` zero): a second timer that
/// nothing waits for shows only in `unawaited`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FiredTimers {
    /// The tasks the timers woke as they came due. A timer of the executor wakes one task
    /// of its own, so this is the number of armed timers whose task was still held.
    pub awaited: usize,
    /// The due times at which nothing woke: at least this many timers were armed with
    /// nothing waiting for them any more. A timer whose task was dropped stays armed until
    /// it is due; several of them due at one instant, or at the instant of an awaited one,
    /// are not told apart.
    pub unawaited: usize,
    /// How far time moved: up to the due time of the last timer fired.
    pub elapsed: Duration,
}

impl<V: 'static> ViewTest<V> {
    /// How many frame callbacks the window was asked for since it opened: those
    /// [`ViewTest::settle`] delivered, and those still waiting for the next frame (a frame
    /// a test delivers itself through [`ViewTest::cx`] is not counted). A view
    /// asks for one to animate or to finish work a frame later, and a callback counts
    /// whether or not it draws. A redraw can ask for one too, the redraw a test causes
    /// included (GeppUI's focus registry asks for one after a frame that drew a registered
    /// control, to forget the controls no longer drawn). Compare two readings to count
    /// what a step asked for.
    pub fn frames_requested(&self) -> usize {
        self.frames + self.frames_waiting()
    }

    /// Settles, then fails unless the view is at rest: no task queued, no timer armed and
    /// no frame asked for. Each of those wakes the application again later, whatever the
    /// person does.
    ///
    /// Tasks and timers are those of the test's executor: every application and window of
    /// the test counts, and so does a timer the test armed itself. Frames are those this
    /// window still waits for; another window's are not seen.
    ///
    /// The failure says what is outstanding, with counts. A check that passes moves no
    /// time. One that fails counts the timers by firing them ([`ViewTest::fire_timers`],
    /// whose `awaited` is the number of pending timers the message names), so a test that
    /// catches the failure finds time moved as that call leaves it. A settle runs every
    /// queued task, so the count of tasks is normally zero: it is there for a task that
    /// could not run.
    ///
    /// Not seen: a task waiting for something other than a timer (another thread, a
    /// channel nobody has written to yet) is neither queued nor armed, and a thread a view
    /// started is outside the executor.
    #[track_caller]
    #[expect(
        clippy::panic,
        reason = "test support: a view that is not at rest fails the test with what is outstanding"
    )]
    pub fn assert_quiet(&mut self) {
        self.settle();
        let frames = self.frames_waiting();
        // The scheduler reports queued tasks and armed timers together.
        if frames == 0 && !self.cx.dispatcher.scheduler().has_pending_tasks() {
            return;
        }
        let (foreground, background) = self.cx.dispatcher.scheduler().pending_task_counts();
        let fired = self.fire_timers();
        let mut timers = format!("{} pending", count_of(fired.awaited, "timer"));
        if fired.unawaited > 0 {
            let more = fired.unawaited;
            timers += &format!(" and at least {more} more that nothing waits for");
        }
        if fired.awaited + fired.unawaited > 0 {
            timers += &format!(" (the last due {:?} later)", fired.elapsed);
        }
        let mut tasks = format!("{} queued", count_of(foreground + background, "task"));
        if foreground + background > 0 {
            tasks += &format!(" ({foreground} on the UI thread, {background} in the background)");
        }
        panic!(
            "the view is not at rest after settling: {timers}, {tasks}, {} waiting",
            count_of(frames, "frame callback"),
        )
    }

    /// Settles, fires every timer armed now and counts them ([`FiredTimers`]); then redraws
    /// and settles, as [`ViewTest::advance`] does.
    ///
    /// The test scheduler does not say how many timers it holds, only whether it holds any,
    /// so they are counted by letting them come due: time moves to each due time in turn,
    /// without running any task in between, and the tasks each one wakes are counted. Time
    /// therefore ends at the due time of the last timer armed at the call (GeppUI's motion
    /// clock moves by the same amount), and the woken tasks run in the settle that follows,
    /// together rather than each at its own time. A timer armed by one of those tasks (a
    /// loop arming its next round) is not counted and stays armed. With no timer armed,
    /// nothing moves. The timers are those of the test's executor, as for
    /// [`ViewTest::assert_quiet`].
    #[track_caller]
    #[expect(
        clippy::panic,
        reason = "test support: a scheduler that no longer steps as the count needs fails the test"
    )]
    pub fn fire_timers(&mut self) -> FiredTimers {
        self.settle();
        let scheduler = self.cx.dispatcher.scheduler().clone();
        let queued = || {
            let (foreground, background) = scheduler.pending_task_counts();
            foreground + background
        };
        let start = self.cx.executor().now();
        let mut fired = FiredTimers::default();
        let mut due_times = 0;
        while scheduler.advance_clock_to_next_timer() {
            let before = queued();
            // With a timer due, one step of the scheduler only lets the due timers go: it
            // runs no task, so what is queued afterwards is what they woke.
            scheduler.tick();
            let after = queued();
            due_times += 1;
            if after < before || due_times > DUE_TIMES {
                panic!(
                    "the test scheduler ran tasks while timers came due, so the timers cannot \
                     be counted this way: adapt `geppui::testing::work`"
                );
            }
            match after - before {
                0 => fired.unawaited += 1,
                woken => fired.awaited += woken,
            }
        }
        fired.elapsed = self.cx.executor().now() - start;
        if fired.awaited + fired.unawaited > 0 {
            let by = fired.elapsed.as_nanos() as f64 / 1_000_000.0;
            self.cx.update(|window, cx| {
                let clock = &mut cx.global_mut::<Appearance>().clock;
                clock.drive(clock.now() + by);
                window.refresh();
            });
            self.settle();
        }
        fired
    }

    /// The frame callbacks the window holds for its next frame, from the framework's
    /// diagnostic state (whose layout the framework does not promise to keep).
    fn frames_waiting(&self) -> usize {
        let id = self.window.window_id().as_u64();
        let state = self.cx.read(|cx| cx.debug_state());
        let waiting = state["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|window| window["id"].as_u64() == Some(id))
            .and_then(|window| window["frame"]["next_frame_callbacks"].as_u64());
        waiting.expect(
            "the framework's diagnostic state lists the test window with its pending frame \
             callbacks",
        ) as usize
    }
}

/// `n` of `what`, in the singular or the plural: `1 timer`, `0 frames`.
fn count_of(n: usize, what: &str) -> String {
    let plural = if n == 1 { "" } else { "s" };
    format!("{n} {what}{plural}")
}
