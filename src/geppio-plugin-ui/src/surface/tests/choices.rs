//! One of some options, in a menu and side by side.

use geppui::testing::ViewTest;
use gpui::{InputEvent, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext};

use super::{Host, chose, focus_on, give, heard, name, open, resize, show, shown};
use crate::testkit::{a_flag, button, choice, column, node, prepared, row, segmented, select, set};
use crate::values::Values;

/// A choice of `kind` between `a`, `b` that nobody can choose, `c`, and `d` while no value says
/// otherwise.
fn with_some_off(kind: &str, more: &str) -> String {
    let option =
        |key: &str, more: &str| format!(r#"{{"key":"{key}","label":{{"data":"{key}"}}{more}}}"#);
    let options = [
        option("a", ""),
        option("b", r#","disabled":true"#),
        option("c", ""),
        option("d", r#","disabled":{"bind":"status.off"}"#),
    ]
    .join(",");
    format!(r#"{{"kind":"{kind}","key":"n","label":{{"text":"go"}},"options":[{options}]{more}}}"#)
}

/// The option of the menu of `n` that is chosen, with the menu open.
fn in_menu(host: &mut ViewTest<Host>) -> Vec<String> {
    let all = host.elements().into_iter();
    all.filter(|own| own.id.starts_with("area-n-option-") && own.states.contains(&"selected"))
        .filter_map(|own| own.name.map(|name| name.to_string()))
        .collect()
}

#[gpui::test]
fn an_option_beside_the_others_is_chosen_once(cx: &mut TestAppContext) {
    let mut host = open(cx, &segmented("n", &["a", "b", "c"], ""));
    for id in ["area-n-a", "area-n-b", "area-n-c"] {
        assert_eq!(shown(&mut host, id).states, ["off"], "{id}: none is chosen");
    }
    host.click("area-n-b");
    assert_eq!(heard(&mut host), [chose("n", "b")]);
    assert_eq!(shown(&mut host, "area-n-b").states, ["on"]);
    host.click("area-n-b");
    assert_eq!(heard(&mut host), [], "it is chosen already");
}

/// The menu names the plugin, since it leaves the area, and has every option; the one that a person
/// chooses is told and stays.
#[gpui::test]
fn a_menu_says_whose_it_is_and_what_is_chosen(cx: &mut TestAppContext) {
    let mut host = open(cx, &select("n", &["a", "b"], r#""value":"a""#));
    assert!(!host.exists("area-n-caption"));
    host.click("area-n");
    assert_eq!(name(&mut host, "area-n-caption").as_deref(), Some("Notes"));
    assert_eq!(in_menu(&mut host), ["a"]);
    host.click("area-n-option-area-n-b");
    assert_eq!(heard(&mut host), [chose("n", "b")]);
    assert!(!host.exists("area-n-caption"), "it is closed");
    host.click("area-n");
    assert_eq!(in_menu(&mut host), ["b"]);
    host.click("area-n-option-area-n-b");
    assert_eq!(heard(&mut host), [], "it is chosen already");
}

/// The option that a person chose is the one that they saw. Two keys that differ only in what an id
/// cannot hold get theirs by their order, so a tree that comes between the last draw and the press
/// may give its id to the other.
#[gpui::test]
fn what_is_chosen_is_the_option_that_was_drawn(cx: &mut TestAppContext) {
    for (kind, id) in [
        ("segmented", "area-n-2-a-b-2"),
        ("select", "area-n-option-area-n-2-a-b-2"),
    ] {
        let of = |options: &[&str]| choice(kind, "n", options, "");
        let mut host = open(cx, &of(&["a.b", "a b"]));
        if kind == "select" {
            host.click("area-n");
        }
        let position = host.bounds(id).center();
        host.update(|host, window, cx| {
            let next = prepared(&of(&["a b", "a.b"]));
            drop(host.surface.show(Some(next), cx));
            let (button, modifiers) = (MouseButton::Left, Modifiers::none());
            let down = MouseDownEvent {
                button,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            let up = MouseUpEvent {
                button,
                position,
                modifiers,
                click_count: 1,
            };
            window.dispatch_event(down.to_platform_input(), cx);
            window.dispatch_event(up.to_platform_input(), cx);
        });
        assert_eq!(heard(&mut host), [chose("n", "a b")], "{kind}");
    }
}

/// An option that nobody can choose now is there, and neither a press nor a key chooses it.
#[gpui::test]
fn an_option_that_is_off_is_passed_over(cx: &mut TestAppContext) {
    let off = set(&Values::default(), &[("off", a_flag(true))]);
    let mut host = open(cx, &with_some_off("segmented", ""));
    host.click("area-n-b");
    assert_eq!(heard(&mut host), []);
    assert_eq!(shown(&mut host, "area-n-b").states, ["off", "disabled"]);
    host.click("area-n-d");
    assert_eq!(heard(&mut host), [chose("n", "d")]);
    host.click("area-n-a");
    heard(&mut host);
    give(&mut host, &off);
    host.click("area-n-d");
    assert_eq!(heard(&mut host), []);

    let mut host = open(cx, &with_some_off("select", r#","value":"a""#));
    host.click("area-n");
    host.press("escape down");
    assert_eq!(heard(&mut host), [chose("n", "c")]);
    host.press("down");
    assert_eq!(heard(&mut host), [chose("n", "d")]);
    host.press("up");
    heard(&mut host);
    give(&mut host, &off);
    host.press("down");
    assert_eq!(heard(&mut host), []);
}

#[gpui::test]
fn a_choice_that_is_disabled_answers_nothing(cx: &mut TestAppContext) {
    let off = r#""disabled":true"#;
    let view = column(
        "",
        &[
            &select("menu", &["a", "b"], off),
            &segmented("side", &["a", "b"], off),
        ],
    );
    let mut host = open(cx, &view);
    host.click("area-menu");
    assert!(!host.exists("area-menu-caption"));
    host.click("area-side-b");
    assert_eq!(heard(&mut host), []);
    assert!(shown(&mut host, "area-menu").states.contains(&"disabled"));
}

/// Nobody sees more of an option than its place holds: the rest is neither shaped nor paid for. Who
/// does not see it hears as much of it as its tooltip shows, which is a line too.
#[gpui::test]
fn a_long_option_is_cut_where_it_shows(cx: &mut TestAppContext) {
    let of = |length: usize| {
        let long = "x".repeat(length);
        format!(
            r#"{{"kind":"segmented","key":"s","label":{{"text":"go"}},"options":[{{"key":"a","label":{{"data":"{long}"}}}}]}}"#
        )
    };
    let mut host = open(cx, &of(64));
    let widest = host.bounds("area-s-a").size.width;
    show(&mut host, &of(4_000));
    assert_eq!(host.bounds("area-s-a").size.width, widest);
    let said = name(&mut host, "area-s-a").unwrap();
    assert_eq!(said.chars().count(), 256);
}

/// An option of a menu is one line, and no more of it is held than a person could see.
#[gpui::test]
fn a_menu_cuts_a_long_option(cx: &mut TestAppContext) {
    let long = "x".repeat(4_000);
    let view = format!(
        r#"{{"kind":"select","key":"n","label":{{"text":"go"}},"options":[{{"key":"a","label":{{"data":"{long}"}}}}]}}"#
    );
    let mut host = open(cx, &view);
    host.click("area-n");
    let said = name(&mut host, "area-n-option-area-n-a").unwrap();
    assert_eq!(said.chars().count(), 256);
}

/// In a place too narrow for all of them, the keyboard brings each option into view, and so does a
/// tree that chooses one.
#[gpui::test]
fn every_option_of_a_narrow_place_comes_into_view(cx: &mut TestAppContext) {
    let keys = ["one", "two", "three", "four", "five", "six"];
    let side = |more: &str| {
        let side = segmented("n", &keys, more);
        row("", &[&side, &button("go", "")])
    };
    let mut host = open(cx, &side(""));
    resize(&mut host, 160.0, 40.0);
    let in_view = |host: &mut ViewTest<Host>, key: &str| {
        let own = host.bounds(&format!("area-n-{key}"));
        let end = host.bounds("area-go").left();
        own.left() >= gpui::px(0.0) && own.right() <= end
    };
    assert!(!in_view(&mut host, "six"), "it is too narrow for them");
    focus_on(&mut host, Some(node("n")));
    for key in keys {
        assert!(in_view(&mut host, key), "{key}");
        host.press("right");
    }
    // After the last one comes the first.
    assert!(in_view(&mut host, "one"));
    show(&mut host, &side(r#""value":"six","revision":1"#));
    assert_eq!(shown(&mut host, "area-n-six").states, ["on"]);
    assert!(in_view(&mut host, "six"));
}
