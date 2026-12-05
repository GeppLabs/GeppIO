//! The splitter by keyboard, pointer and focus, and as assistive technology sees it.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    Axis, Context, IntoElement, Modifiers, MouseButton, ParentElement, Render, Role, Styled,
    TestAppContext, Window, div, point, px,
};

use super::{SplitSide, SplitSize, SplitterState, splitter};
use crate::testing::ViewTest;

/// A pane of the splitter's size beside the rest, in a 400×200 window. The host records the
/// sizes it heard and counts its renders.
struct Host {
    state: SplitterState,
    side: SplitSide,
    resized: Rc<RefCell<Vec<f32>>>,
    commits: Rc<RefCell<Vec<f32>>>,
    renders: Rc<Cell<usize>>,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let m = crate::metrics(window, cx);
        let (resized, commits) = (self.resized.clone(), self.commits.clone());
        let pane = div().h_full().w(m.px(self.state.size()));
        let handle = splitter("split", &self.state, Axis::Horizontal)
            .name("Sidebar width")
            .side(self.side)
            .on_resize(move |size, _, _| resized.borrow_mut().push(size))
            .on_commit(move |size, _, _| commits.borrow_mut().push(size));
        let rest = div().h_full().flex_1();
        match self.side {
            SplitSide::Start => div()
                .size_full()
                .flex()
                .child(pane)
                .child(handle)
                .child(rest),
            SplitSide::End => div()
                .size_full()
                .flex()
                .child(rest)
                .child(handle)
                .child(pane),
        }
    }
}

fn open(cx: &mut TestAppContext, side: SplitSide) -> ViewTest<Host> {
    ViewTest::open(cx, (400.0, 200.0), move |_, _| Host {
        state: SplitterState::new(SplitSize::new(150.0, 100.0, 300.0).with_default(200.0)),
        side,
        resized: Rc::default(),
        commits: Rc::default(),
        renders: Rc::default(),
    })
}

fn size(view: &ViewTest<Host>) -> f32 {
    view.read(|h, _| h.state.size())
}

fn commits(view: &ViewTest<Host>) -> Vec<f32> {
    view.read(|h, _| h.commits.borrow().clone())
}

fn focus(view: &mut ViewTest<Host>) {
    view.update(|_, window, cx| {
        let handle = crate::focus::handle("split", window, cx);
        window.focus(&handle, cx);
    });
}

#[gpui::test]
fn the_keys_step_reach_the_limits_and_reset(cx: &mut TestAppContext) {
    let mut view = open(cx, SplitSide::Start);
    focus(&mut view);
    assert_eq!(view.focused_control().as_deref(), Some("split"));
    view.press("right shift-right");
    assert_eq!(size(&view), 210.0, "a step, then a long step");
    view.press("home");
    assert_eq!(size(&view), 100.0);
    view.press("end");
    assert_eq!(size(&view), 300.0);
    view.press("enter");
    assert_eq!(size(&view), 200.0);
    assert_eq!(commits(&view), vec![160.0, 210.0, 100.0, 300.0, 200.0]);
    view.press("up down");
    assert_eq!(size(&view), 200.0, "the other axis' arrows go on");
    let shown = view.elements();
    let handle = shown.iter().find(|e| e.id == "split").expect("the handle");
    assert_eq!(
        (handle.role, handle.name.as_deref()),
        (Some(Role::Splitter), Some("Sidebar width"))
    );
}

#[gpui::test]
fn held_arrows_repeat_and_keys_that_change_nothing_do_nothing(cx: &mut TestAppContext) {
    let mut view = open(cx, SplitSide::Start);
    focus(&mut view);
    view.press_held("right", 4);
    assert_eq!(size(&view), 200.0, "five steps of a held arrow");
    view.press("end");
    let renders = view.read(|h, _| h.renders.clone());
    let heard = commits(&view).len();
    renders.set(0);
    view.press_held("end", 5);
    view.press_held("right", 5);
    assert_eq!(commits(&view).len(), heard, "the host hears nothing");
    assert_eq!(renders.get(), 0, "and nothing is drawn");
}

#[gpui::test]
fn the_pane_at_the_end_shrinks_as_the_handle_moves_forward(cx: &mut TestAppContext) {
    let mut view = open(cx, SplitSide::End);
    focus(&mut view);
    view.press("right");
    assert_eq!(size(&view), 140.0);
    view.press("left left");
    assert_eq!(size(&view), 160.0);
}

/// Presses the handle's centre and moves the pointer `dx` with the button held.
fn drag_by(view: &mut ViewTest<Host>, dx: f32) {
    let at = view.bounds("split").center();
    let cx = view.cx();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(at.x + px(dx), at.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    view.settle();
}

#[gpui::test]
fn a_drag_follows_the_pointer_beyond_the_window_within_the_limits(cx: &mut TestAppContext) {
    let mut view = open(cx, SplitSide::Start);
    drag_by(&mut view, 50.0);
    assert_eq!(size(&view), 200.0);
    assert!(view.read(|h, _| h.state.dragging()));
    assert_eq!(view.focused_control().as_deref(), Some("split"));
    let outside = point(px(2_000.0), px(-500.0));
    let cx = view.cx();
    cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    view.settle();
    assert_eq!(
        size(&view),
        300.0,
        "clamped by the model at its largest size"
    );
    assert!(!view.read(|h, _| h.state.dragging()));
    assert_eq!(
        commits(&view),
        vec![300.0],
        "one commit, at the end of the drag"
    );
    assert_eq!(
        *view.read(|h, _| h.resized.borrow().clone()),
        vec![200.0, 300.0]
    );
}

#[gpui::test]
fn a_drag_ends_when_the_button_is_found_up_or_the_window_goes(cx: &mut TestAppContext) {
    let mut view = open(cx, SplitSide::Start);
    drag_by(&mut view, -30.0);
    assert_eq!(size(&view), 120.0);
    // The button came up outside the window: the next move has no button.
    let cx = view.cx();
    cx.simulate_mouse_move(point(px(390.0), px(10.0)), None, Modifiers::none());
    view.settle();
    assert!(!view.read(|h, _| h.state.dragging()));
    assert_eq!(size(&view), 120.0, "the size stays where the drag left it");
    assert_eq!(commits(&view), vec![120.0]);
    // A drag that starts in the active window ends when the window stops being active.
    view.cx().update(|window, _| window.activate_window());
    drag_by(&mut view, 20.0);
    assert!(view.read(|h, _| h.state.dragging()));
    view.cx().deactivate_window();
    view.settle();
    assert!(
        !view.read(|h, _| h.state.dragging()),
        "the window is no longer active"
    );
    assert_eq!(commits(&view), vec![120.0, 140.0]);
}

#[gpui::test]
fn a_double_click_returns_to_the_default_size(cx: &mut TestAppContext) {
    let mut view = open(cx, SplitSide::Start);
    let at = view.bounds("split").center();
    view.cx().simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    view.settle();
    assert_eq!(size(&view), 200.0);
    assert_eq!(commits(&view), vec![200.0]);
}
