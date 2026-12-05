//! The tab strip by pointer, keyboard and focus, across changes of its tabs, its counted
//! work, and as assistive technology sees it.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    Modifiers, MouseButton, ParentElement, Render, Role, SharedString, Styled, TestAppContext,
    Window, div, point, px,
};

use super::{TabItems, TabKey, TabState, TabStripState, tab_strip};
use crate::testing::ViewTest;

/// The host's tabs, by key, with what the strip asked of them.
#[derive(Default)]
struct Tabs {
    keys: RefCell<Vec<TabKey>>,
    asked_keys: Cell<usize>,
    titles: Cell<usize>,
    renders: Cell<usize>,
}

impl Tabs {
    fn new(count: u64) -> Rc<Self> {
        Rc::new(Self {
            keys: RefCell::new((0..count).collect()),
            ..Self::default()
        })
    }

    fn reset_counts(&self) {
        self.asked_keys.set(0);
        self.titles.set(0);
        self.renders.set(0);
    }
}

impl TabItems for Tabs {
    fn count(&self) -> usize {
        self.keys.borrow().len()
    }
    fn key(&self, index: usize) -> TabKey {
        self.asked_keys.set(self.asked_keys.get() + 1);
        self.keys.borrow()[index]
    }
    fn title(&self, index: usize) -> SharedString {
        self.titles.set(self.titles.get() + 1);
        format!("Tab {}", self.keys.borrow()[index]).into()
    }
    fn closable(&self, index: usize) -> bool {
        self.keys.borrow()[index] != 0
    }
    fn render(&self, tabs: &[TabState], _: &mut Window, _: &mut App) -> Vec<AnyElement> {
        self.renders.set(self.renders.get() + 1);
        tabs.iter()
            .map(|tab| div().child(format!("Tab {}", tab.key)).into_any_element())
            .collect()
    }
}

/// A host with a focusable control before a 400px strip; it applies closes and moves to
/// its tabs and records what it heard.
struct Host {
    focus: FocusHandle,
    state: TabStripState,
    tabs: Rc<Tabs>,
    heard: Rc<RefCell<Vec<String>>>,
    renders: Rc<Cell<usize>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let items: Rc<dyn TabItems> = self.tabs.clone();
        let (select, close, moved) = (self.heard.clone(), self.heard.clone(), self.heard.clone());
        let (tabs, state) = (self.tabs.clone(), self.state.clone());
        let tabs2 = self.tabs.clone();
        div()
            .id("host")
            .track_focus(&self.focus)
            .size_full()
            .p(px(20.0))
            .on_key_down(|e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "tab" {
                    window.focus_next(cx);
                }
            })
            .child(
                tab_strip("docs", &self.state, items)
                    .name("Documents")
                    .on_select(move |key, _, _, _| {
                        select.borrow_mut().push(format!("select {key}"))
                    })
                    .on_close(move |key, index, _, _| {
                        close.borrow_mut().push(format!("close {key}"));
                        tabs.keys.borrow_mut().remove(index);
                        let next = tabs.keys.borrow().get(index.saturating_sub(1)).copied();
                        state.set_active(next);
                    })
                    .on_move(move |key, from, to, _, _| {
                        moved.borrow_mut().push(format!("move {key} {from} {to}"));
                        let mut keys = tabs2.keys.borrow_mut();
                        let key = keys.remove(from);
                        keys.insert(to, key);
                    })
                    .w(px(400.0)),
            )
    }
}

fn open(cx: &mut TestAppContext, count: u64) -> ViewTest<Host> {
    ViewTest::open(cx, (500.0, 200.0), move |window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let state = TabStripState::new();
        state.set_active(Some(0));
        Host {
            focus,
            state,
            tabs: Tabs::new(count),
            heard: Rc::default(),
            renders: Rc::default(),
        }
    })
}

fn active(view: &ViewTest<Host>) -> Option<TabKey> {
    view.read(|h, _| h.state.active())
}

fn heard(view: &ViewTest<Host>) -> Vec<String> {
    view.read(|h, _| h.heard.borrow().clone())
}

fn keys(view: &ViewTest<Host>) -> Vec<TabKey> {
    view.read(|h, _| h.tabs.keys.borrow().clone())
}

#[gpui::test]
fn a_press_activates_and_the_close_button_closes(cx: &mut TestAppContext) {
    let mut view = open(cx, 5);
    view.click("docs-tab-2");
    assert_eq!(active(&view), Some(2));
    assert_eq!(
        view.focused_control().as_deref(),
        Some("docs"),
        "the strip takes the focus"
    );
    view.click("docs-tab-3-close");
    assert_eq!(keys(&view), vec![0, 1, 2, 4]);
    assert_eq!(
        heard(&view),
        vec!["select 2", "close 3"],
        "closing tab 3 did not select it"
    );
    assert!(!view.exists("docs-tab-0-close"), "tab 0 does not close");
    let shown = view.elements();
    let strip = shown.iter().find(|e| e.id == "docs").expect("the strip");
    assert_eq!(
        (strip.role, strip.name.as_deref()),
        (Some(Role::TabList), Some("Documents"))
    );
    let tab = shown.iter().find(|e| e.id == "docs-tab-2").expect("tab 2");
    assert_eq!(
        (tab.role, tab.name.as_deref()),
        (Some(Role::Tab), Some("Tab 2"))
    );
    assert_eq!(
        (tab.states.clone(), tab.position),
        (vec!["selected"], Some((3, 4)))
    );
    let active: Vec<_> = shown
        .iter()
        .filter(|e| e.active_descendant)
        .map(|e| &e.id)
        .collect();
    assert_eq!(
        active,
        vec!["docs-tab-2"],
        "the active tab is the one active descendant"
    );
    let close = shown
        .iter()
        .find(|e| e.id == "docs-tab-1-close")
        .expect("a close button");
    assert_eq!(close.role, Some(Role::Button));
}

#[gpui::test]
fn the_strip_is_one_tab_stop_and_its_keys_choose_close_and_move(cx: &mut TestAppContext) {
    let mut view = open(cx, 5);
    view.press("tab");
    assert_eq!(view.focused_control().as_deref(), Some("docs"));
    view.press("right right");
    assert_eq!(active(&view), Some(2));
    view.press("home left");
    assert_eq!(
        active(&view),
        Some(4),
        "Left on the first tab wraps to the last"
    );
    view.press_held("delete", 6);
    assert_eq!(
        keys(&view),
        vec![0, 1, 2, 3],
        "a held Delete closes one tab"
    );
    assert_eq!(active(&view), Some(3));
    view.press("ctrl-shift-left ctrl-shift-left");
    assert_eq!(keys(&view), vec![0, 3, 1, 2]);
    assert_eq!(active(&view), Some(3), "the moved tab stays active");
    view.press("tab");
    assert_ne!(view.focused_control().as_deref(), Some("docs-tab-1-close"));
}

#[gpui::test]
fn keys_that_change_nothing_do_nothing(cx: &mut TestAppContext) {
    let mut view = open(cx, 5);
    view.press("tab");
    let renders = view.read(|h, _| h.renders.clone());
    let before = heard(&view).len();
    renders.set(0);
    view.press_held("home", 5);
    view.press("ctrl-shift-left");
    assert_eq!(heard(&view).len(), before, "the host hears nothing");
    assert_eq!(renders.get(), 0, "and nothing is drawn");
}

#[gpui::test]
fn the_active_tab_is_scrolled_into_view_and_follows_its_key(cx: &mut TestAppContext) {
    let mut view = open(cx, 300);
    let strip = view.bounds("docs");
    view.press("tab end");
    assert_eq!(active(&view), Some(299));
    let last = view.bounds("docs-tab-299");
    assert!(
        last.right() <= strip.right() && last.left() >= strip.left(),
        "{last:?}"
    );
    assert!(!view.exists("docs-tab-0") || view.bounds("docs-tab-0").right() < strip.left());
    // Tabs arrive before the active one: it stays active and in view.
    view.update(|h, _, cx| {
        h.tabs.keys.borrow_mut().splice(0..0, 1000..1010);
        cx.notify();
    });
    assert_eq!(active(&view), Some(299));
    let last = view.bounds("docs-tab-299");
    assert!(
        last.right() <= strip.right() && last.left() >= strip.left(),
        "{last:?}"
    );
    view.press("home");
    let first = view.bounds("docs-tab-1000");
    assert!(first.left() >= strip.left(), "{first:?}");
}

/// Presses tab `key`'s centre and moves the pointer `dx` with the button held.
fn drag(view: &mut ViewTest<Host>, key: u64, dx: f32) -> gpui::Point<gpui::Pixels> {
    let at = view.bounds(&format!("docs-tab-{key}")).center();
    let cx = view.cx();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    let to = point(at.x + px(dx), at.y);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    view.settle();
    to
}

#[gpui::test]
fn a_drag_shows_where_the_tab_lands_and_moves_it_there(cx: &mut TestAppContext) {
    let mut view = open(cx, 5);
    let tab2 = view.bounds("docs-tab-2");
    let start = view.bounds("docs-tab-0").center();
    let to = drag(&mut view, 0, f32::from(tab2.right() - start.x) - 2.0);
    assert_eq!(
        view.read(|h, _| h.state.dragging()),
        Some((0, 3)),
        "past tab 2's middle"
    );
    view.cx()
        .simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    view.settle();
    assert_eq!(keys(&view), vec![1, 2, 0, 3, 4]);
    assert!(heard(&view).contains(&"move 0 0 2".to_owned()));
    assert_eq!(view.read(|h, _| h.state.dragging()), None);
    // A drag whose button comes up out of sight moves nothing.
    drag(&mut view, 1, 150.0);
    assert!(view.read(|h, _| h.state.dragging()).is_some());
    view.cx()
        .simulate_mouse_move(point(px(5.0), px(5.0)), None, Modifiers::none());
    view.settle();
    assert_eq!(view.read(|h, _| h.state.dragging()), None);
    assert_eq!(keys(&view), vec![1, 2, 0, 3, 4]);
    // A press that hardly moves is a press, not a drag.
    drag(&mut view, 3, 2.0);
    assert_eq!(view.read(|h, _| h.state.dragging()), None);
}

#[gpui::test]
fn a_frame_reads_each_tab_once_and_an_idle_strip_asks_for_no_frame(cx: &mut TestAppContext) {
    let mut view = open(cx, 300);
    view.press("tab");
    let tabs = view.read(|h, _| h.tabs.clone());
    tabs.reset_counts();
    view.press("end");
    assert_eq!(tabs.renders.get(), 1, "one frame, one call");
    assert_eq!(
        (tabs.asked_keys.get(), tabs.titles.get()),
        (300, 300),
        "each tab once"
    );
    tabs.reset_counts();
    let frames = view
        .cx()
        .update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "no frame was asked for");
    view.cx().run_until_parked();
    assert_eq!(tabs.renders.get(), 0, "nothing draws at rest");
}
