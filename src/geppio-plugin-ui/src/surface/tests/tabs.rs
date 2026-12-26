//! Parts of which one shows at a time.

use geppui::testing::ViewTest;
use gpui::{Role, TestAppContext};

use super::{Host, chose, focus_on, give, heard, name, open, show, shown};
use crate::testkit::{a_flag, button, field, node, set, tabs, text};
use crate::values::Values;

/// The tabs `one` and `two`, each with a text under its key.
fn two(open: &str, more: &str) -> String {
    let (one, two) = (text("in-one", "x", ""), text("in-two", "x", ""));
    tabs("tabs", open, &[("one", &[&one]), ("two", &[&two])], more)
}

/// Which of the parts shows.
fn parts(host: &mut ViewTest<Host>) -> (bool, bool) {
    (host.exists("area-2-in-one"), host.exists("area-2-in-two"))
}

#[gpui::test]
fn one_part_shows_at_a_time(cx: &mut TestAppContext) {
    let mut host = open(cx, &two("one", ""));
    assert_eq!(parts(&mut host), (true, false));
    assert_eq!(name(&mut host, "area-tabs").as_deref(), Some("Go"));
    let part = shown(&mut host, "area-one");
    assert_eq!(part.role, Some(Role::TabPanel));
    assert_eq!(part.name.as_deref(), Some("one"));
    host.click("area-tabs-tab-2");
    assert_eq!(heard(&mut host), [chose("tabs", "two")]);
    assert_eq!(parts(&mut host), (false, true));
    assert_eq!(shown(&mut host, "area-tabs-tab-2").states, ["selected"]);
    host.click("area-tabs-tab-2");
    assert_eq!(heard(&mut host), [], "it is open already");
    host.press("left");
    assert_eq!(heard(&mut host), [chose("tabs", "one")]);
    assert_eq!(parts(&mut host), (true, false));
    // The plugin opens another one, and is not told.
    show(&mut host, &two("two", r#""revision":1"#));
    assert_eq!(parts(&mut host), (false, true));
    assert_eq!(heard(&mut host), []);
}

/// The open tab stays the open one while a value hides it: nothing of it shows, and nobody is told
/// that another was chosen.
#[gpui::test]
fn an_open_tab_that_hides_shows_nothing(cx: &mut TestAppContext) {
    let tab = |key: &str, more: &str| {
        let inside = text(&format!("in-{key}"), "x", "");
        format!(
            r#"{{"kind":"tab","key":"{key}","label":{{"data":"{key}"}}{more},"children":[{inside}]}}"#
        )
    };
    let hides = tab("two", r#","visible":{"bind":"status.on"}"#);
    let view = format!(
        r#"{{"kind":"tabs","key":"tabs","label":{{"text":"go"}},"value":"two","children":[{},{hides}]}}"#,
        tab("one", "")
    );
    let mut host = open(cx, &view);
    let on = set(&Values::default(), &[("on", a_flag(true))]);
    assert_eq!(parts(&mut host), (false, false));
    assert!(host.exists("area-tabs-tab-1") && !host.exists("area-tabs-tab-2"));
    give(&mut host, &on);
    assert_eq!(parts(&mut host), (false, true));
    give(&mut host, &Values::default());
    assert_eq!(parts(&mut host), (false, false));
    assert_eq!(heard(&mut host), []);
}

/// What was typed in a tab is there when it opens again, unless a tree left it out meanwhile.
#[gpui::test]
fn a_closed_tab_keeps_what_was_typed(cx: &mut TestAppContext) {
    let own = field("f", "");
    let view = |inside: &[&str]| tabs("tabs", "one", &[("one", inside), ("two", &[])], "");
    let mut host = open(cx, &view(&[&own]));
    let written = |host: &mut ViewTest<Host>| {
        host.click("area-tabs-tab-1");
        host.read(|host, cx| host.area(cx).kept.written(&node("f"), cx))
    };
    host.click("area-f");
    host.type_text("x");
    host.click("area-tabs-tab-2");
    assert!(!host.exists("area-f"));
    show(&mut host, &view(&[&own]));
    assert_eq!(written(&mut host).as_deref(), Some("x"));
    host.click("area-tabs-tab-2");
    show(&mut host, &view(&[]));
    show(&mut host, &view(&[&own]));
    assert_eq!(written(&mut host).as_deref(), Some(""));
}

/// The keys go from the titles to what the open tab holds.
#[gpui::test]
fn tab_goes_from_the_titles_to_the_part(cx: &mut TestAppContext) {
    let (first, second) = (button("first", ""), button("second", ""));
    let view = tabs(
        "tabs",
        "two",
        &[("one", &[&first]), ("two", &[&second])],
        "",
    );
    let mut host = open(cx, &view);
    focus_on(&mut host, Some(node("tabs")));
    host.update(|_, window, cx| window.focus_next(cx));
    host.press("enter");
    assert_eq!(heard(&mut host), [super::pressed("second")]);
}
