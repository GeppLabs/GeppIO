//! The registry is per window and forgets controls that are gone.
use gpui::{
    Context, IntoElement, ParentElement, Render, SharedString, TestAppContext, Window, div,
};

use super::{Registries, Registry, handle, ids};
use crate::button;
use crate::testing::ViewTest;

struct Menu {
    open: bool,
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let items = self
            .open
            .then(|| vec![button("menu-first").label("First"), button("menu-second")]);
        div()
            .child(button("menu-trigger").label("Menu"))
            .children(items.into_iter().flatten())
    }
}

fn registered(view: &mut ViewTest<Menu>) -> Vec<SharedString> {
    view.cx().update(|window, cx| ids(window, cx))
}

#[gpui::test]
fn entries_of_closed_controls_disappear(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Menu { open: true });
    assert_eq!(
        registered(&mut view),
        ["menu-first", "menu-second", "menu-trigger"]
    );
    view.update(|menu, _, cx| {
        menu.open = false;
        cx.notify();
    });
    assert_eq!(registered(&mut view), ["menu-trigger"]);
    // Reopened, the items register again.
    view.update(|menu, _, cx| {
        menu.open = true;
        cx.notify();
    });
    assert_eq!(registered(&mut view).len(), 3);
}

#[gpui::test]
fn a_control_asked_for_before_it_is_drawn_keeps_its_handle(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Menu { open: false });
    let early = view.update(|menu, window, cx| {
        menu.open = true;
        cx.notify();
        handle("menu-first", window, cx)
    });
    let drawn = view
        .cx()
        .update(|window, cx| handle("menu-first", window, cx));
    assert_eq!(early, drawn);
}

#[gpui::test]
fn each_window_has_its_own_registry(cx: &mut TestAppContext) {
    let mut first = ViewTest::open(cx, (320.0, 200.0), |_, _| Menu { open: false });
    let mut second = ViewTest::open(cx, (320.0, 200.0), |_, _| Menu { open: false });
    let id = SharedString::from("menu-trigger");
    let a = first.cx().update(|window, cx| handle(&id, window, cx));
    let b = second.cx().update(|window, cx| handle(&id, window, cx));
    assert_ne!(a, b);
    // A registry held by value names the same handles as its window.
    let held = second.cx().update(|window, _| Registry::of(window));
    assert_eq!(second.cx().update(|_, cx| held.handle(&id, cx)), b);
    let windows = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            cx.try_global::<Registries>()
                .map_or(0, |registry| registry.windows.borrow().len())
        })
    };
    assert_eq!(windows(cx), 2);
    second.cx().update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(windows(cx), 1);
}

#[gpui::test]
fn a_handle_the_host_keeps_outlives_its_control(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Menu { open: true });
    let kept = view
        .cx()
        .update(|window, cx| handle("menu-second", window, cx));
    view.update(|menu, _, cx| {
        menu.open = false;
        cx.notify();
    });
    // Still held by the host: the same handle, so the host can compare and return to it.
    assert!(registered(&mut view).contains(&"menu-second".into()));
    let again = view
        .cx()
        .update(|window, cx| handle("menu-second", window, cx));
    assert_eq!(kept, again);
    drop((kept, again));
    // Once nobody holds it, the next sweeps forget it.
    for _ in 0..2 {
        view.update(|_, _, cx| cx.notify());
    }
    assert_eq!(registered(&mut view), ["menu-trigger"]);
}
