//! A locked area, as every one is while the person edits the layout: it shows, and nothing in it
//! answers.

use geppio_plugin_api::view::Target;
use geppui::testing::ViewTest;
use gpui::{IntoElement, TestAppContext};

use super::in_view::{lines, wheel};
use super::{
    Host, Lock, a_text, chose, draws, focus_on, give, heard, in_surface, name, on_surface, open,
    pressed, set, show, typed,
};
use crate::testkit::{
    button, column, field, key, list, node, scroll, segmented, select, switch, tabs, text,
};
use crate::values::Values;

fn lock(host: &mut ViewTest<Host>, lock: Lock) {
    host.update(|host, _, cx| {
        host.lock = lock;
        cx.notify();
    });
}

/// How often the area is drawn when it is locked so.
fn draws_of(host: &mut ViewTest<Host>, own: Lock) -> usize {
    let before = draws(host);
    lock(host, own);
    draws(host) - before
}

/// Another control of the window, after the area.
fn beside(host: &mut ViewTest<Host>) {
    host.update(|host, _, cx| {
        host.also = Some(Box::new(|_, _| {
            geppui::button("aside").label("Aside").into_any_element()
        }));
        cx.notify();
    });
}

/// What a person can act on, and then `after` lines: of every kind without any, and laid flat with
/// many, which a list and a `scroll` in it would prevent. After those lines, where nothing is built,
/// is one more button.
fn controls(after: usize) -> String {
    let [go, on_a_tab, in_a_scroll, last] =
        ["go", "on-a-tab", "in-a-scroll", "last"].map(|key| button(key, ""));
    let mut own = vec![
        button("first", ""),
        switch("toggle", "on", ""),
        switch("checkbox", "box", ""),
        segmented("side", &["a", "b"], ""),
        select("menu", &["a", "b"], ""),
        field("f", ""),
        tabs("tabs", "one", &[("one", &[&on_a_tab]), ("two", &[])], ""),
    ];
    if after == 0 {
        own.push(list("rows", &[("r", "", &[&go]), ("q", "", &[&go])], ""));
        own.push(scroll("s", &[&in_a_scroll]));
    }
    let lines = lines(after);
    let last = (after > 0).then_some(&last);
    let all = own.iter().chain(&lines).chain(last);
    let all: Vec<&str> = all.map(String::as_str).collect();
    column("", &all)
}

/// Whatever a person tries in a locked area, nothing of it changes and its plugin hears of nothing,
/// laid out whole or flat. Open again, it answers as before.
#[gpui::test]
fn a_locked_area_takes_no_press_no_tab_no_wheel_and_no_focus(cx: &mut TestAppContext) {
    for after in [0, 200] {
        let mut host = open(cx, &controls(after));
        beside(&mut host);
        host.update(|host, _, cx| {
            host.size = Some((400.0, 400.0));
            cx.notify();
        });
        let mut ids = vec!["first", "on", "on-label", "box", "side-b", "menu", "f"];
        if after == 0 {
            ids.push("rows-r-go");
            // The keys are on that row: Tab goes from the list to the button in it.
            let row = Target::row_of(key("rows"), key("r"));
            focus_on(&mut host, Some(row));
            host.click("aside");
        }
        let places = |host: &mut ViewTest<Host>| {
            let mut all: Vec<_> = host.elements().into_iter().collect();
            all.retain(|own| own.id.starts_with("area"));
            let all = all.into_iter();
            all.map(|own| format!("{} {:?} {:?}", own.id, own.bounds, own.states))
                .collect::<Vec<_>>()
        };
        lock(&mut host, Lock::Locked);
        let before = places(&mut host);
        for id in ids {
            host.click(&format!("area-{id}"));
            assert!(!in_surface(&mut host), "{id}");
            // Enter opens the one, and a space turns the other.
            host.press("enter space down a");
        }
        host.click("area-first");
        wheel(&mut host, -60.0);
        assert_eq!(places(&mut host), before, "with {after} lines");
        for back in [false, true] {
            host.click("aside");
            for _ in 0..4 {
                host.update(|_, window, cx| {
                    if back {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                });
                assert!(!in_surface(&mut host), "with {after} lines");
            }
        }
        host.click("aside");
        focus_on(&mut host, Some(node("first")));
        focus_on(&mut host, None);
        assert!(!in_surface(&mut host));
        assert_eq!(heard(&mut host), [], "with {after} lines");

        lock(&mut host, Lock::Open);
        host.click("area-first");
        host.click("area-side-b");
        assert_eq!(heard(&mut host), [pressed("first"), chose("side", "b")]);
        host.update(|_, window, cx| window.focus_next(cx));
        assert!(in_surface(&mut host));
        let before = places(&mut host);
        wheel(&mut host, -60.0);
        if after > 0 {
            assert_ne!(places(&mut host), before, "it scrolls");
        }
    }
}

/// What has the focus in the area as the lock comes gives it to the area, where no key does anything
/// to the plugin. So does what gets it from elsewhere, as from assistive technology.
#[gpui::test]
fn the_lock_takes_the_focus_from_what_is_in_the_area(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&field("f", ""), &button("go", "")]));
    host.click("area-f");
    host.type_text("a");
    assert_eq!(heard(&mut host), [typed("f", "a")]);
    lock(&mut host, Lock::Locked);
    assert!(on_surface(&mut host));
    host.type_text("b");
    host.press("enter");
    assert_eq!(heard(&mut host), []);
    host.update(|_, window, cx| {
        let control = geppui::focus::handle("area-go", window, cx);
        window.focus(&control, cx);
    });
    host.update(|host, window, cx| {
        let line = host.area(cx).kept.line(&node("f")).expect("the field");
        let focus = gpui::Focusable::focus_handle(&line, cx);
        window.focus(&focus, cx);
    });
    assert!(on_surface(&mut host));
    host.type_text("c");
    assert_eq!(heard(&mut host), []);
    lock(&mut host, Lock::Open);
    assert!(on_surface(&mut host), "nothing in it had it to get back");
    assert_eq!(name(&mut host, "area-f").as_deref(), Some("Name"));
}

/// A word that an input method was at work on is in the field when the lock ends it: the plugin is
/// told, or the two would hold another text from then on.
#[gpui::test]
fn the_word_that_the_lock_ends_is_told(cx: &mut TestAppContext) {
    let mut host = open(cx, &field("f", ""));
    host.click("area-f");
    host.update(|host, window, cx| host.surface.compose("k", window, cx));
    assert_eq!(heard(&mut host), []);
    lock(&mut host, Lock::Locked);
    assert_eq!(heard(&mut host), [typed("f", "k")]);
    host.type_text("b");
    assert_eq!(heard(&mut host), []);
}

/// A menu stands over the rest of the window, outside the area: it goes with the lock, and does not
/// come back when that ends.
#[gpui::test]
fn a_menu_that_was_open_goes_with_the_lock(cx: &mut TestAppContext) {
    let mut host = open(cx, &select("menu", &["a", "b"], ""));
    host.click("area-menu");
    assert!(host.exists("area-menu-caption"));
    lock(&mut host, Lock::Locked);
    assert!(!host.exists("area-menu-caption"));
    lock(&mut host, Lock::Open);
    assert!(!host.exists("area-menu-caption"));
    host.click("area-menu");
    assert!(host.exists("area-menu-caption"));
}

/// What the plugin draws and sets shows in a locked area as in any other.
#[gpui::test]
fn a_locked_area_shows_what_its_plugin_draws(cx: &mut TestAppContext) {
    let bound = r#"{"kind":"text","key":"t","text":{"bind":"status.text"}}"#;
    let mut host = open(cx, bound);
    lock(&mut host, Lock::Locked);
    give(
        &mut host,
        &set(&Values::default(), &[("text", a_text("now"))]),
    );
    assert_eq!(name(&mut host, "area-t").as_deref(), Some("now"));
    show(&mut host, &text("u", "next", ""));
    assert_eq!(name(&mut host, "area-u").as_deref(), Some("next"));
}

/// A drag of the person goes over a locked area as if it were not there: what is behind it hears of
/// the pointer. The area answers nothing for it.
#[gpui::test]
fn a_drag_goes_over_a_locked_area(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&button("go", ""), &button("last", "")]));
    let mut moved = |own: Lock| {
        lock(&mut host, own);
        host.hover("area-last");
        let before = host.read(|host, _| host.moved);
        host.hover("area-go");
        let moved = host.read(|host, _| host.moved) > before;
        host.click("area-go");
        (moved, heard(&mut host).len())
    };
    assert_eq!(moved(Lock::Open), (true, 1));
    assert_eq!(moved(Lock::Locked), (false, 0));
    assert_eq!(moved(Lock::Crossed), (true, 0));
}

/// The wheel does nothing in a locked area, also while a drag goes over it.
#[gpui::test]
fn the_wheel_moves_nothing_under_a_drag(cx: &mut TestAppContext) {
    let mut host = open(cx, &controls(200));
    host.update(|host, _, cx| {
        host.size = Some((400.0, 400.0));
        cx.notify();
    });
    let mut moves = |own: Lock| {
        lock(&mut host, own);
        host.hover("area-first");
        let before = host.bounds("area-side-b");
        wheel(&mut host, -60.0);
        host.bounds("area-side-b") != before
    };
    let all = [Lock::Locked, Lock::Crossed, Lock::Open];
    assert_eq!(all.map(&mut moves), [false, false, true]);
}

/// The lock draws the area once as it comes and once as it goes. While it is there, what is beside
/// the area and a drag over it draw nothing of it.
#[gpui::test]
fn a_lock_draws_the_area_as_it_comes_and_as_it_goes(cx: &mut TestAppContext) {
    let mut host = open(cx, &controls(0));
    assert_eq!(draws_of(&mut host, Lock::Open), 0);
    assert_eq!(draws_of(&mut host, Lock::Locked), 1);
    assert_eq!(draws_of(&mut host, Lock::Locked), 0);
    assert_eq!(draws_of(&mut host, Lock::Crossed), 0);
    assert_eq!(draws_of(&mut host, Lock::Locked), 0);
    assert_eq!(draws_of(&mut host, Lock::Open), 1);
}
