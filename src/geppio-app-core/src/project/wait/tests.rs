//! Who waits for the grant, in a window with nothing else in it and the folders in memory.
use std::cell::Cell;
use std::rc::Rc;

use geppio_core::explorer::{DirectoryStore, NodeId};
use geppui::testing::ViewTest;
use gpui::{IntoElement, Render, Task, TestAppContext, Window, div};

use super::super::tests::{ONE, opens};
use super::*;

const LIMIT: Duration = Duration::from_secs(5);
const MOMENT: Duration = Duration::from_millis(1);

/// What a wait ended with: the open folder, if any, or `None` when nothing came.
type Ended = Option<Option<NodeId>>;

#[derive(Default)]
struct Open {
    project: Project,
    /// The grant, while an operation has it.
    away: Option<DirectoryStore>,
    /// How many times who waits looked.
    looks: usize,
    ended: Vec<Ended>,
}

impl AsMut<Project> for Open {
    fn as_mut(&mut self) -> &mut Project {
        &mut self.project
    }
}

impl Render for Open {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Open {
    fn lends(&mut self) {
        self.away = self.project.lend();
        assert!(self.away.is_some());
    }

    fn returns(&mut self) {
        let store = self.away.take().expect("an operation has the grant");
        let _ = self.project.give_back(store, None, false);
    }

    /// A part of the window asks for the open folder.
    fn asks(&mut self, limit: Option<Duration>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let look = |it: &mut Self, _: &mut Context<Self>| {
                it.looks += 1;
                Some(it.project.grant()?.map(|(root, _)| root))
            };
            let ended = wait(&this, limit, cx, look).await;
            let _ = this.update(cx, |it, _| it.ended.push(ended));
        })
    }
}

/// A window with a folder open, and the folder's id.
fn window(cx: &mut TestAppContext) -> (ViewTest<Open>, NodeId) {
    let mut app = ViewTest::open(cx, (100.0, 100.0), |_, _| Open::default());
    let one = app.update(|it, _, _| opens(&mut it.project, ONE));
    (app, one)
}

/// How many looks there were, and what the waits ended with.
fn seen(app: &ViewTest<Open>) -> (usize, Vec<Ended>) {
    app.read(|it, _| (it.looks, it.ended.clone()))
}

#[gpui::test]
fn a_waiter_resumes_when_the_grant_returns(cx: &mut TestAppContext) {
    let (mut app, one) = window(cx);
    app.update(|it, _, cx| {
        it.lends();
        it.asks(Some(LIMIT), cx).detach();
        it.asks(None, cx).detach();
    });
    assert_eq!(seen(&app), (2, Vec::new()));
    app.elapse(LIMIT - MOMENT);
    assert_eq!(seen(&app), (2, Vec::new()), "nobody looks meanwhile");
    app.update(|it, _, _| it.returns());
    assert_eq!(seen(&app), (4, vec![Some(Some(one)); 2]));
}

#[gpui::test]
fn a_waiter_gets_none_at_its_deadline(cx: &mut TestAppContext) {
    let (mut app, one) = window(cx);
    app.update(|it, _, cx| {
        it.lends();
        it.asks(Some(LIMIT), cx).detach();
        it.asks(None, cx).detach();
    });
    app.elapse(LIMIT - MOMENT);
    assert_eq!(seen(&app), (2, Vec::new()));
    app.elapse(MOMENT);
    assert_eq!(seen(&app), (2, vec![None]));
    // The other one has no deadline, and what comes late is not for the first.
    app.elapse(100 * LIMIT);
    app.update(|it, _, _| it.returns());
    assert_eq!(seen(&app), (3, vec![None, Some(Some(one))]));
}

/// The deadline is due when the grant comes back, and who waits did not run since: what is there is
/// found.
#[gpui::test]
fn what_is_back_as_the_deadline_comes_is_found(cx: &mut TestAppContext) {
    let (mut app, one) = window(cx);
    let start = app.update(|it, _, cx| {
        it.lends();
        it.asks(Some(LIMIT), cx).detach();
        cx.background_executor().now()
    });
    app.settle();
    let scheduler = app.cx().dispatcher.scheduler().clone();
    assert!(scheduler.advance_clock_to_next_timer());
    let now = app.update(|it, _, cx| {
        it.returns();
        cx.background_executor().now()
    });
    assert_eq!(now - start, LIMIT);
    assert_eq!(seen(&app), (2, vec![Some(Some(one))]));
}

/// Who waits is not woken before the grant is back: there is one timer, that of the deadline, and
/// none without one.
#[gpui::test]
fn nothing_wakes_a_waiter_meanwhile(cx: &mut TestAppContext) {
    let (mut app, _) = window(cx);
    app.update(|it, _, cx| {
        it.lends();
        it.asks(None, cx).detach();
    });
    app.assert_quiet();
    app.update(|it, _, cx| it.asks(Some(LIMIT), cx).detach());
    app.assert_quiet_except_timers(&[LIMIT]);
    assert_eq!(seen(&app), (2, vec![None]));
    app.assert_quiet();
}

/// The grant is here: it is found at once, with no timer and no place among those who wait.
#[gpui::test]
fn what_is_here_is_not_waited_for(cx: &mut TestAppContext) {
    let (mut app, one) = window(cx);
    app.update(|it, _, cx| it.asks(Some(LIMIT), cx).detach());
    assert_eq!(seen(&app), (1, vec![Some(Some(one))]));
    assert_eq!(app.read(|it, _| it.project.waiting.places()), 0);
    app.assert_quiet();
}

/// Another operation has the grant again before the one who was woken looks: it goes on waiting,
/// until the deadline that it had.
#[gpui::test]
fn a_waiter_looks_again_when_it_is_woken(cx: &mut TestAppContext) {
    let (mut app, _) = window(cx);
    app.update(|it, _, cx| {
        it.lends();
        it.asks(Some(LIMIT), cx).detach();
    });
    app.elapse(LIMIT / 2);
    app.update(|it, _, _| {
        it.returns();
        it.lends();
    });
    assert_eq!(seen(&app), (2, Vec::new()));
    app.elapse(LIMIT / 2 - MOMENT);
    assert_eq!(seen(&app), (2, Vec::new()));
    app.elapse(MOMENT);
    assert_eq!(seen(&app), (2, vec![None]));
}

/// The operation that is waited for is one that another took the place of: no folder is open.
#[gpui::test]
fn a_waiter_hears_of_a_superseded_operation(cx: &mut TestAppContext) {
    let (mut app, _) = window(cx);
    app.update(|it, _, cx| {
        it.lends();
        it.asks(None, cx).detach();
    });
    app.update(|it, _, _| {
        let store = it.away.take().expect("an operation has the grant");
        let _ = it.project.give_up(store);
    });
    assert_eq!(seen(&app), (2, vec![Some(None)]));
}

/// Something else that ends a wait may change: the window says it, and who waits looks.
#[gpui::test]
fn who_waits_looks_when_the_window_says_so(cx: &mut TestAppContext) {
    let (mut app, _) = window(cx);
    app.update(|it, _, cx| {
        it.lends();
        it.asks(None, cx).detach();
    });
    app.update(|it, _, _| it.project.look_again());
    assert_eq!(seen(&app), (2, Vec::new()));
}

/// One that gave up looks no more, and who waits never takes more places than there are.
#[gpui::test]
fn who_gave_up_leaves_its_place(cx: &mut TestAppContext) {
    let (mut app, one) = window(cx);
    let places = |app: &ViewTest<Open>| app.read(|it, _| it.project.waiting.places());
    let waits = app.update(|it, _, cx| {
        it.lends();
        [(); 3].map(|()| it.asks(None, cx))
    });
    assert_eq!((seen(&app).0, places(&app)), (3, 3));
    drop(waits);
    app.settle();
    app.update(|it, _, cx| it.asks(None, cx).detach());
    assert_eq!((seen(&app).0, places(&app)), (4, 1));
    app.update(|it, _, _| it.returns());
    assert_eq!(seen(&app), (5, vec![Some(Some(one))]));
}

#[gpui::test]
fn nobody_waits_for_a_window_that_is_gone(cx: &mut TestAppContext) {
    let (mut app, _) = window(cx);
    let ended = Rc::new(Cell::new(None));
    let ends = ended.clone();
    app.update(|it, _, cx| {
        it.lends();
        let waits = cx.spawn(async move |this, cx| {
            let look = |it: &mut Open, _: &mut Context<Open>| it.project.grant().map(|_| ());
            ends.set(Some(wait(&this, None, cx, look).await));
        });
        waits.detach();
    });
    assert_eq!(ended.get(), None);
    app.cx().update(|window, _| window.remove_window());
    drop(app);
    // What nothing holds any more goes at the end of the application's next update.
    cx.update(|_| ());
    cx.run_until_parked();
    assert_eq!(ended.get(), Some(None));
}
