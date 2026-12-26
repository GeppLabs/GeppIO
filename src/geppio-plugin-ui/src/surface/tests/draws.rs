//! When an area is drawn, counted: a draw builds all that shows of the tree again.

use std::time::Duration;

use geppui::testing::ViewTest;
use gpui::{ScrollDelta, ScrollEvent, TestAppContext, point, px};

use super::in_view::wheel;
use super::{Host, draws, focus_on, open, resize, show, show_nothing};
use crate::testkit::{
    button, column, field, list, node, scroll, segmented, select, switch, tabs, text,
};

/// How often the area is drawn when `act` is done.
fn during(host: &mut ViewTest<Host>, act: impl FnOnce(&mut ViewTest<Host>)) -> usize {
    let before = draws(host);
    act(host);
    draws(host) - before
}

/// What is beside the area changes, and the area is painted from what it was. A new size is another
/// thing, and so is a window that is drawn again as a whole, as when its theme changes.
#[gpui::test]
fn an_unchanged_tree_is_not_laid_out_again(cx: &mut TestAppContext) {
    let mut host = open(cx, &text("t", "x", ""));
    let beside = during(&mut host, |host| {
        for _ in 0..3 {
            host.update(|_, _, cx| cx.notify());
        }
    });
    assert_eq!(beside, 0);
    assert_eq!(during(&mut host, |host| resize(host, 240.0, 100.0)), 1);
    let whole = during(&mut host, |host| {
        host.update(|_, window, _| window.refresh())
    });
    assert_eq!(whole, 1);
}

/// Nothing in the place of nothing asks for no frame, as when an area opens that has nothing to show
/// yet. What comes and what goes is drawn.
#[gpui::test]
fn nothing_after_nothing_is_not_drawn(cx: &mut TestAppContext) {
    let mut host = open(cx, &text("t", "x", ""));
    assert_eq!(during(&mut host, show_nothing), 1);
    for _ in 0..3 {
        assert_eq!(during(&mut host, show_nothing), 0);
    }
    let shown = during(&mut host, |host| show(host, &text("t", "y", "")));
    assert!(shown > 0);
}

/// What a person does in it draws it as often as it has to: once for a letter, for a step of the
/// wheel and for the focus that goes from one node to another.
#[gpui::test]
fn each_thing_that_a_person_does_draws_the_area_once(cx: &mut TestAppContext) {
    let lines: Vec<String> = (0..20).map(|n| text(&format!("n{n}"), "x", "")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let view = column(
        "",
        &[
            &field("f", ""),
            &button("go", ""),
            &switch("toggle", "on", ""),
            &scroll("s", &lines),
        ],
    );
    let mut host = open(cx, &view);
    // Room for all but the lines, so that the wheel is over them.
    resize(&mut host, 200.0, 200.0);
    focus_on(&mut host, Some(node("f")));
    // The first key after the pointer draws the whole window once more: the ring of the focus shows
    // from then on.
    host.type_text("a");
    assert_eq!(during(&mut host, |host| host.type_text("b")), 1, "a letter");
    let next = during(&mut host, |host| {
        host.update(|_, window, cx| window.focus_next(cx));
    });
    assert_eq!(next, 1, "the focus");
    let at = host.bounds("area-s").center();
    host.cx().simulate_mouse_move(at, None, Default::default());
    host.settle();
    let wheel = during(&mut host, |host| {
        host.cx().simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.0), px(-20.0))),
            ..Default::default()
        });
        host.settle();
    });
    assert_eq!(wheel, 1, "a step of the wheel");
}

/// A draw goes by one look, however many parts and rows it draws one after the other.
#[gpui::test]
fn a_draw_asks_once_how_it_looks(cx: &mut TestAppContext) {
    let keys: Vec<String> = (0..9).map(|n| format!("r{n}")).collect();
    let rows: Vec<(&str, &str, &[&str])> =
        keys.iter().map(|key| (key.as_str(), "", &[][..])).collect();
    let mut all = vec![list("rows", &rows, "")];
    all.extend((0..100).map(|n| text(&format!("n{n}"), "x", "")));
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut host = open(cx, &column("", &[&scroll("s", &all)]));
    let before = host.read(|host, cx| (host.area(cx).draws, host.area(cx).looks));
    host.update(|host, _, cx| host.surface.area.update(cx, |_, cx| cx.notify()));
    let after = host.read(|host, cx| (host.area(cx).draws, host.area(cx).looks));
    assert_eq!(after, (before.0 + 1, before.1 + 1));
}

/// The first draw of a tree does not know how high what wraps is, nor whether the area scrolls. It
/// asks for others until it does, and they are few, however much is in it.
#[gpui::test]
fn a_new_tree_is_drawn_until_its_heights_are_known(cx: &mut TestAppContext) {
    let view = |count: usize| {
        let long = "many words ".repeat(20 * count);
        let rows: Vec<String> = (0..9 * count).map(|n| format!("r{n}")).collect();
        let rows: Vec<(&str, &str, &[&str])> =
            rows.iter().map(|key| (key.as_str(), "", &[][..])).collect();
        let wraps = text("w", &long, r#""wrap":true"#);
        column("", &[&wraps, &list("rows", &rows, ""), &text("t", "x", "")])
    };
    for count in [1, 4] {
        let mut host = open(cx, &text("before", "x", ""));
        let next = view(count);
        assert_eq!(during(&mut host, |host| show(host, &next)), 3, "{count}");
        host.assert_quiet();
        // The same tree again: what the last one saw is what it needs.
        assert_eq!(during(&mut host, |host| show(host, &next)), 1, "{count}");
    }
}

/// Neither the area nor a control of any kind asks for a frame or waits for a clock while nobody
/// does anything, with motion on too.
#[gpui::test]
fn an_area_at_rest_asks_for_nothing(cx: &mut TestAppContext) {
    let inside = switch("checkbox", "box", "");
    let view = column(
        "",
        &[
            &text("t", "x", r#""wrap":true"#),
            &button("go", ""),
            &field("f", r#""value":"x""#),
            &switch("toggle", "on", r#""value":true"#),
            &select("menu", &["a", "b"], r#""value":"a""#),
            &segmented("side", &["a", "b"], ""),
            &list("rows", &[("r", "", &[&inside])], r#""selected":"r""#),
            &tabs("tabs", "one", &[("one", &[&text("u", "x", "")])], ""),
            &scroll("s", &[&text("v", "x", "")]),
        ],
    );
    let mut host = open(cx, &view);
    host.assert_quiet();
    host.update_appearance(|appearance| appearance.reduced_motion = false);
    host.assert_quiet();
}

/// A caret blinks where the person writes, and that alone draws the area: twice in a second, in the
/// window that is the active one.
#[gpui::test]
fn a_caret_draws_the_area_when_it_blinks(cx: &mut TestAppContext) {
    const PHASE: Duration = Duration::from_millis(500);

    let mut host = open(cx, &field("f", r#""value":"x""#));
    host.activate();
    host.update_appearance(|appearance| appearance.reduced_motion = false);
    host.assert_quiet();
    focus_on(&mut host, Some(node("f")));
    host.assert_quiet_except_timers(&[PHASE]);
    for _ in 0..2 {
        assert_eq!(during(&mut host, |host| host.elapse(PHASE)), 1);
    }
    // One that is scrolled away blinks for nobody.
    let mut all = vec![field("f", r#""value":"x""#)];
    all.extend((0..200).map(|n| text(&format!("n{n}"), "x", "")));
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    show(&mut host, &column("", &all));
    focus_on(&mut host, Some(node("f")));
    host.elapse(PHASE);
    wheel(&mut host, -900.0);
    assert!(host.exists("area-f"));
    host.elapse(PHASE);
    assert_eq!(during(&mut host, |host| host.elapse(PHASE * 10)), 0);
    host.assert_quiet();
}
