//! Work a view still has outstanding once it settled: frames asked for, tasks queued and
//! timers armed. A view at rest has none ([`ViewTest::assert_quiet`]), or none but the
//! timers its test names ([`ViewTest::assert_quiet_except_timers`]).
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
    pub fn fire_timers(&mut self) -> FiredTimers {
        self.fire().0
    }

    /// [`ViewTest::fire_timers`], and each due time it stepped through (from the call) with
    /// the number of tasks woken there.
    #[track_caller]
    #[expect(
        clippy::panic,
        reason = "test support: a scheduler that no longer steps as the count needs fails the test"
    )]
    fn fire(&mut self) -> (FiredTimers, Vec<(Duration, usize)>) {
        self.settle();
        let scheduler = self.cx.dispatcher.scheduler().clone();
        let queued = || {
            let (foreground, background) = scheduler.pending_task_counts();
            foreground + background
        };
        let start = self.cx.executor().now();
        let mut fired = FiredTimers::default();
        let mut due_times = Vec::new();
        while scheduler.advance_clock_to_next_timer() {
            let before = queued();
            // With a timer due, one step of the scheduler only lets the due timers go: it
            // runs no task, so what is queued afterwards is what they woke.
            scheduler.tick();
            let after = queued();
            if after < before || due_times.len() >= DUE_TIMES {
                panic!(
                    "the test scheduler ran tasks while timers came due, so the timers cannot \
                     be counted this way: adapt `geppui::testing::work`"
                );
            }
            due_times.push((self.cx.executor().now() - start, after - before));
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
        (fired, due_times)
    }

    /// Settles, then fails unless the view is at rest but for the timers the test names by
    /// their due times: no task queued, no frame asked for, and the timers armed now are
    /// exactly one for each entry of `due`, due that long from now and with its task still
    /// held (an entry twice is two timers due at one instant).
    ///
    /// For a view that keeps a known timer which is not this test's business to remove: the
    /// test names it in one place by when it comes due, and any other timer fails the
    /// check, whether or not something still waits for it. The timers are counted by firing
    /// them ([`ViewTest::fire_timers`]): time moves to the last of them, the tasks they woke
    /// run, and a timer one of those tasks arms is for the next call to check. What
    /// [`ViewTest::assert_quiet`] does not see, this does not see either, nor a timer nothing
    /// waits for that is due at the very instant of a named one (the scheduler does not
    /// count its timers, [`FiredTimers::unawaited`]).
    #[track_caller]
    #[expect(
        clippy::panic,
        reason = "test support: a view with other work outstanding fails the test with what was found"
    )]
    pub fn assert_quiet_except_timers(&mut self, due: &[Duration]) {
        self.settle();
        let frames = self.frames_waiting();
        let (foreground, background) = self.cx.dispatcher.scheduler().pending_task_counts();
        let (_, due_times) = self.fire();
        let mut expected = due.to_vec();
        expected.sort();
        // In due order already: one entry for each task a due time woke.
        let awaited: Vec<Duration> = due_times
            .iter()
            .flat_map(|(at, woken)| std::iter::repeat_n(*at, *woken))
            .collect();
        let unawaited: Vec<Duration> = due_times
            .iter()
            .filter(|(_, woken)| *woken == 0)
            .map(|(at, _)| *at)
            .collect();
        if frames == 0
            && foreground + background == 0
            && unawaited.is_empty()
            && awaited == expected
        {
            return;
        }
        panic!(
            "the view is not at rest but for timers due {expected:?} from now: timers due \
             {awaited:?} have a task waiting, nothing waits at the due times {unawaited:?}, {} \
             queued, {} waiting",
            count_of(foreground + background, "task"),
            count_of(frames, "frame callback"),
        )
    }

    /// Moves time forward by `by` as [`ViewTest::advance`] does (GeppUI's motion clock, then
    /// the executor's clock, which fires the timers due by then) and settles, without asking
    /// for a redraw. What the window shows afterwards is what the views drew of their own
    /// accord: a test tells a view that repaints itself when its time comes from one that
    /// only looks right once something else redraws it.
    ///
    /// As in [`ViewTest::advance`], GeppUI's clock reaches the end of the step before the
    /// executor's timers inside it fire: a timer that reads GeppUI's clock sees the end of
    /// the step, so step to the moments a test asserts and do not count timers across a
    /// longer step.
    pub fn elapse(&mut self, by: Duration) {
        self.cx.update(|_, cx| {
            let clock = &mut cx.global_mut::<Appearance>().clock;
            clock.drive(clock.now() + by.as_nanos() as f64 / 1_000_000.0);
        });
        self.cx.executor().advance_clock(by);
        self.settle();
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
