//! Counted work through the kit: a view at rest, timers, frames, rows built and lines
//! shaped. Nothing here reads a clock or sleeps.
use std::{rc::Rc, time::Duration};

use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, Render, SharedString, Styled, Task,
    TestAppContext, Window, div, px,
};

use super::{FRAME_ROUNDS, FiredTimers, RenderProbe, ViewTest, counted};
use crate::{ListRows, ListState, RowHeights, RowKey, RowState, SelectionMode, list};

/// What a check said as it failed; a check that passes fails the test.
fn failure(check: impl FnOnce()) -> String {
    let payload =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)).expect_err("the check fails");
    let text = payload.downcast_ref::<String>().cloned();
    text.or_else(|| {
        payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
    })
    .expect("a failed check says why")
}

/// A view that draws one line and counts its renders.
struct Still {
    text: SharedString,
    renders: RenderProbe,
}

impl Render for Still {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.bump();
        div().size_full().child(self.text.clone())
    }
}

fn still(cx: &mut TestAppContext) -> (ViewTest<Still>, RenderProbe) {
    let renders = RenderProbe::new();
    let probe = renders.clone();
    let view = ViewTest::open(cx, (320.0, 200.0), |_, _| Still {
        text: "one line".into(),
        renders,
    });
    (view, probe)
}

/// A view that wakes every 500 ms for as long as it lives, whether or not anything changed,
/// once for each of its loops.
struct Looping {
    rounds: usize,
}

impl Looping {
    fn new(loops: usize, cx: &mut Context<Self>) -> Self {
        for _ in 0..loops {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    if this.update(cx, |view, _| view.rounds += 1).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        Self { rounds: 0 }
    }
}

impl Render for Looping {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

#[gpui::test]
fn a_view_at_rest_is_quiet_and_checking_it_draws_nothing(cx: &mut TestAppContext) {
    let (mut view, renders) = still(cx);
    let frames = view.frames_requested();
    renders.take();
    view.assert_quiet();
    assert_eq!(view.fire_timers(), FiredTimers::default());
    assert_eq!(renders.take(), 0, "a check of a view at rest draws nothing");
    // Ten seconds later the view was asked for nothing but the redraw `advance` makes.
    view.advance(Duration::from_secs(10));
    view.assert_quiet();
    assert_eq!(renders.take(), 1);
    assert_eq!(view.frames_requested(), frames);
}

#[gpui::test]
fn a_view_with_a_500_ms_loop_is_not_quiet_and_the_failure_names_one_pending_timer(
    cx: &mut TestAppContext,
) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, cx| Looping::new(1, cx));
    let message = failure(|| view.assert_quiet());
    assert!(message.contains("1 timer pending"), "{message}");
    assert!(message.contains("500ms later"), "{message}");
    assert!(message.contains("0 frame callbacks waiting"), "{message}");
    // The failed check counted the timer by firing it: time stands at its due time, and the
    // loop ran one round and armed the next.
    assert_eq!(view.read(|v, _| v.rounds), 1);
    assert_eq!(view.read(|_, cx| crate::now(cx)), 500.0);
    assert_eq!(view.fire_timers().awaited, 1);
    assert_eq!(view.read(|v, _| v.rounds), 2);
}

#[gpui::test]
fn the_failure_names_every_pending_timer(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, cx| Looping::new(2, cx));
    let message = failure(|| view.assert_quiet());
    assert!(message.contains("2 timers pending"), "{message}");
    assert_eq!(view.read(|v, _| v.rounds), 2, "each loop ran one round");
}

/// A view that holds the tasks a test gives it.
#[derive(Default)]
struct Waiting {
    tasks: Vec<Task<()>>,
    woken: usize,
}

impl Render for Waiting {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

#[gpui::test]
fn firing_timers_counts_the_awaited_ones_and_the_due_times_nothing_waits_for(
    cx: &mut TestAppContext,
) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Waiting::default());
    // Waits `ms`, counts, and then waits `then` more when asked to.
    let wait = |ms: u64, then: Option<u64>, cx: &mut Context<Waiting>| {
        cx.spawn(async move |this, cx| {
            for ms in std::iter::once(ms).chain(then) {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                let _ = this.update(cx, |view, _| view.woken += 1);
            }
        })
    };
    view.update(|v, _, cx| {
        // Two timers due at one instant, one later, and one whose task is dropped. The first
        // task arms 100 ms more when it wakes.
        v.tasks = vec![
            wait(300, Some(100), cx),
            wait(300, None, cx),
            wait(700, None, cx),
        ];
        drop(cx.background_executor().timer(Duration::from_millis(900)));
    });
    // No task runs while the timers come due: had the first one run at 300 ms, its next
    // timer (due at 400 ms) would be counted here as a fourth.
    let fired = view.fire_timers();
    assert_eq!(
        fired,
        FiredTimers {
            awaited: 3,
            unawaited: 1,
            elapsed: Duration::from_millis(900),
        }
    );
    assert_eq!(view.read(|v, _| v.woken), 3);
    assert_eq!(view.read(|_, cx| crate::now(cx)), 900.0);
    // The woken tasks ran together at the last due time: the timer one of them armed is
    // counted by the next call, 100 ms from there.
    let fired = view.fire_timers();
    assert_eq!(
        fired,
        FiredTimers {
            awaited: 1,
            unawaited: 0,
            elapsed: Duration::from_millis(100),
        }
    );
    assert_eq!(view.read(|v, _| v.woken), 4);
    view.assert_quiet();
}

#[gpui::test]
fn a_dropped_timer_stays_armed_until_it_is_due(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Waiting::default());
    view.update(|_, _, cx| {
        drop(cx.background_executor().timer(Duration::from_millis(250)));
    });
    let message = failure(|| view.assert_quiet());
    assert!(message.contains("0 timers pending"), "{message}");
    assert!(
        message.contains("at least 1 more that nothing waits for"),
        "{message}"
    );
    view.assert_quiet();
}

#[gpui::test]
fn a_view_is_quiet_except_for_the_timers_a_test_names(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, cx| Looping::new(1, cx));
    let round = Duration::from_millis(500);
    // The loop's timer, by its due time, round after round.
    view.assert_quiet_except_timers(&[round]);
    view.assert_quiet_except_timers(&[round]);
    assert_eq!(view.read(|v, _| v.rounds), 2);
    // Another number of timers or another due time fails, saying what was found.
    let message = failure(|| view.assert_quiet_except_timers(&[round, round]));
    assert!(
        message.contains("but for timers due [500ms, 500ms] from now"),
        "{message}"
    );
    assert!(
        message.contains("timers due [500ms] have a task waiting"),
        "{message}"
    );
    let message = failure(|| view.assert_quiet_except_timers(&[Duration::from_millis(400)]));
    assert!(
        message.contains("timers due [500ms] have a task waiting"),
        "{message}"
    );
    let message = failure(|| view.assert_quiet_except_timers(&[]));
    assert!(
        message.contains("but for timers due [] from now"),
        "{message}"
    );
    // So does a second timer that nothing waits for, due before the named one or after it.
    for other in [100, 900] {
        view.update(|_, _, cx| {
            drop(cx.background_executor().timer(Duration::from_millis(other)));
        });
        let message = failure(|| view.assert_quiet_except_timers(&[round]));
        assert!(
            message.contains(&format!("nothing waits at the due times [{other}ms]")),
            "{message}"
        );
    }
    view.assert_quiet_except_timers(&[round]);
}

/// Two timers due at one instant and one later: each entry of the list is one timer.
#[gpui::test]
fn the_timers_a_test_names_are_told_apart_by_their_due_times(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Waiting::default());
    let wait = |ms: u64, cx: &mut Context<Waiting>| {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ms))
                .await;
            let _ = this.update(cx, |view, _| view.woken += 1);
        })
    };
    let arm = |view: &mut ViewTest<Waiting>| {
        view.update(|v, _, cx| v.tasks = vec![wait(700, cx), wait(300, cx), wait(300, cx)]);
    };
    let ms = Duration::from_millis;
    arm(&mut view);
    // In any order.
    view.assert_quiet_except_timers(&[ms(300), ms(700), ms(300)]);
    assert_eq!(view.read(|v, _| v.woken), 3);
    view.assert_quiet();
    arm(&mut view);
    let message = failure(|| view.assert_quiet_except_timers(&[ms(300), ms(700)]));
    assert!(
        message.contains("timers due [300ms, 300ms, 700ms] have a task waiting"),
        "{message}"
    );
}

#[gpui::test]
fn a_view_that_asks_for_frames_is_not_quiet_except_for_timers(cx: &mut TestAppContext) {
    let renders = RenderProbe::new();
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Animating { renders });
    let message = failure(|| view.assert_quiet_except_timers(&[]));
    assert!(message.contains("timers due [] have a task"), "{message}");
    assert!(message.contains("1 frame callback waiting"), "{message}");
}

#[gpui::test]
fn passing_time_draws_only_what_a_view_draws_itself(cx: &mut TestAppContext) {
    let (mut view, renders) = still(cx);
    // The view changes its line 300 ms from now and says so.
    view.update(|_, _, cx| {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.text = "later".into();
                cx.notify();
            });
        })
        .detach();
    });
    renders.take();
    view.elapse(Duration::from_millis(299));
    assert_eq!(renders.take(), 0, "time passed and nothing was drawn");
    assert_eq!(view.read(|_, cx| crate::now(cx)), 299.0);
    view.elapse(Duration::from_millis(1));
    assert_eq!(
        renders.take(),
        1,
        "the view drew itself when its timer fired"
    );
    assert_eq!(view.read(|v, _| v.text.clone()), "later");
    view.elapse(Duration::from_secs(10));
    assert_eq!(renders.take(), 0);
    view.assert_quiet();
    // `advance` moves the same clocks and redraws.
    view.advance(Duration::from_millis(1));
    assert_eq!(renders.take(), 1);
}

/// A view that asks for another frame in every frame.
struct Animating {
    renders: RenderProbe,
}

impl Render for Animating {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.bump();
        window.request_animation_frame();
        div().size_full()
    }
}

#[gpui::test]
fn a_view_that_asks_for_frames_is_not_quiet_and_its_frames_are_counted(cx: &mut TestAppContext) {
    let renders = RenderProbe::new();
    let probe = renders.clone();
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Animating { renders });
    let frames = view.frames_requested();
    probe.take();
    view.settle();
    assert_eq!(
        view.frames_requested() - frames,
        FRAME_ROUNDS,
        "a settle delivers the frame asked for in each of its rounds"
    );
    assert_eq!(probe.take(), FRAME_ROUNDS, "one render per frame delivered");
    let message = failure(|| view.assert_quiet());
    assert!(message.contains("0 timers pending"), "{message}");
    assert!(message.contains("1 frame callback waiting"), "{message}");
}

/// A hundred rows of 20px, counting the calls that build rows and the rows built.
#[derive(Default)]
struct Hundred {
    calls: RenderProbe,
    built: RenderProbe,
}

impl ListRows for Hundred {
    fn count(&self) -> usize {
        100
    }
    fn key(&self, index: usize) -> RowKey {
        index as RowKey
    }
    fn name(&self, index: usize) -> SharedString {
        format!("Row {index}").into()
    }
    fn render(&self, rows: &[RowState], _: &mut Window, _: &mut App) -> Vec<AnyElement> {
        self.calls.bump();
        self.built.add(rows.len());
        rows.iter()
            .map(|row| div().child(format!("{}", row.key)).into_any_element())
            .collect()
    }
}

/// A 300×200 list of [`Hundred`].
struct Listing {
    state: ListState,
    rows: Rc<Hundred>,
}

impl Listing {
    fn new(rows: Rc<Hundred>) -> Self {
        Self {
            state: ListState::new(RowHeights::Uniform(20.0), SelectionMode::Single),
            rows,
        }
    }
}

impl Render for Listing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let rows: Rc<dyn ListRows> = self.rows.clone();
        div().child(list("items", &self.state, rows).w(px(300.0)).h(px(200.0)))
    }
}

#[gpui::test]
fn a_100_row_list_reports_its_rows_built(cx: &mut TestAppContext) {
    let rows = Rc::new(Hundred::default());
    let host = rows.clone();
    let mut view = ViewTest::open(cx, (400.0, 300.0), move |_, _| Listing::new(host));
    assert!(view.exists("items-row-0"));
    // Opening the window drew its first frames; count from here.
    rows.calls.take();
    rows.built.take();
    // One frame: the ten rows that fit in 200px and the three kept ready below them.
    view.update(|_, window, _| window.refresh());
    assert_eq!((rows.calls.take(), rows.built.take()), (1, 13));
    assert_eq!(rows.built.count(), 0, "taking a count starts it again");
    view.assert_quiet();
}

#[gpui::test]
fn a_shaped_line_is_counted_once_across_two_identical_frames(cx: &mut TestAppContext) {
    let (mut view, renders) = still(&mut counted(cx));
    assert_eq!(
        view.shaped_lines(),
        1,
        "the line was shaped when first drawn"
    );
    renders.take();
    view.update(|_, window, _| window.refresh());
    view.update(|_, window, _| window.refresh());
    assert_eq!(renders.take(), 2, "two more frames drew the same line");
    assert_eq!(view.shaped_lines(), 1, "and shaped nothing");
    // Another text is another line to shape, once.
    view.update(|v, _, cx| {
        v.text = "another line".into();
        cx.notify();
    });
    view.update(|_, window, _| window.refresh());
    assert_eq!(view.shaped_lines(), 2);
    view.assert_quiet();
}

#[gpui::test]
fn shaped_lines_are_counted_only_in_a_counted_application(cx: &mut TestAppContext) {
    let (view, _) = still(cx);
    let message = failure(|| {
        view.shaped_lines();
    });
    assert!(message.contains("testing::counted"), "{message}");
}

#[gpui::test]
fn a_counted_application_ends_with_its_view_test(cx: &mut TestAppContext) {
    let (view, _) = still(&mut counted(cx));
    let root = view.view().downgrade();
    assert!(root.upgrade().is_some());
    drop(view);
    assert!(
        root.upgrade().is_none(),
        "the application and its view are gone"
    );
}
