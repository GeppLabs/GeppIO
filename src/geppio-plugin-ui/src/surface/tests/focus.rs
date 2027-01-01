//! Where the focus is: where the person puts it, where a plugin asks for it to go, and where it
//! goes when what has it is gone.

use std::cell::Cell;

use geppio_plugin_api::view::{NodeKey, Target};
use geppui::layers;
use geppui::testing::ViewTest;
use gpui::{App, EntityInputHandler, InteractiveElement, IntoElement, TestAppContext, div};

use super::in_view::is_in_view;
use super::lists::scroll_to;
use super::{
    Host, application, draws, fill, focus_on, give, heard, in_surface, on_surface, open, pressed,
    resize, show, show_nothing, shown, turned, typed,
};
use crate::testkit::{
    a_flag, button, column, field, key, list, node, row, scroll, segmented, select, set, switch,
    tabs, text,
};
use crate::values::Values;

/// The node that has the focus, and its option.
fn focused(host: &mut ViewTest<Host>) -> Option<(Target, Option<NodeKey>)> {
    host.update(|host, window, cx| {
        let place = host.area(cx).kept.focused(window)?;
        Some((place.0.1.clone(), place.1.clone()))
    })
}

/// The rows `r0` to `r<count>`, each with the button `go`, and `off` disabled.
fn rows(count: usize, more: &str) -> String {
    let (go, off) = (button("go", ""), button("off", r#""disabled":true"#));
    let children = [go.as_str(), off.as_str()];
    let keys: Vec<String> = (0..count).map(|n| format!("r{n}")).collect();
    let rows: Vec<(&str, &str, &[&str])> = keys
        .iter()
        .map(|key| (key.as_str(), "", &children[..]))
        .collect();
    list("rows", &rows, more)
}

pub(super) fn in_row(row: &str, own: &str) -> Target {
    Target::in_row(key("rows"), key(row), key(own))
}

/// A button that has the focus and is gone, hidden or disabled in the next tree gives it to the
/// surface: a key pressed then acts on nothing.
#[gpui::test]
fn the_focus_of_what_is_gone_goes_to_the_surface(cx: &mut TestAppContext) {
    let view = |more: &str| column("", &[&button("go", more), &button("other", "")]);
    let mut host = open(cx, &view(""));
    let without = column("", &[&button("other", "")]);
    let other_kind = column("", &[&scroll("go", &[]), &button("other", "")]);
    let gone = [
        without,
        other_kind,
        view(r#""visible":false"#),
        view(r#""disabled":true"#),
    ];
    for next in gone {
        show(&mut host, &view(""));
        host.click("area-go");
        assert!(!on_surface(&mut host));
        heard(&mut host);
        show(&mut host, &next);
        assert!(on_surface(&mut host), "{next}");
        host.press("enter");
        host.press("space");
        assert_eq!(heard(&mut host), [], "{next}");
    }
}

/// The same when it is a value of the plugin that hides or disables the node, or one it is in.
#[gpui::test]
fn the_focus_of_what_a_value_hides_goes_to_the_surface(cx: &mut TestAppContext) {
    let hidden = row(
        r#""visible":{"bind":"status.on"}"#,
        &[&button("go", r#""disabled":{"bind":"status.off"}"#)],
    );
    let mut host = open(cx, &hidden);
    let on = set(&Values::default(), &[("on", a_flag(true))]);
    let off = set(&on, &[("off", a_flag(true))]);
    for next in [Values::default(), off] {
        give(&mut host, &on);
        host.click("area-go");
        assert!(!on_surface(&mut host));
        give(&mut host, &next);
        assert!(on_surface(&mut host), "{next:?}");
    }
}

/// A node that moves in the next tree is the same one, and keeps the focus.
#[gpui::test]
fn a_node_that_moves_keeps_the_focus(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&button("a", ""), &button("b", "")]));
    host.click("area-b");
    heard(&mut host);
    show(&mut host, &row("", &[&button("b", ""), &button("a", "")]));
    host.press("enter");
    assert_eq!(heard(&mut host), [pressed("b")]);
}

/// No tree takes the focus: it stays where the person left it, outside the area.
#[gpui::test]
fn a_tree_never_takes_the_focus(cx: &mut TestAppContext) {
    let mut host = open(cx, &button("a", ""));
    assert!(!in_surface(&mut host));
    show(&mut host, &button("b", ""));
    assert!(!in_surface(&mut host));
    host.click("area-b");
    assert!(in_surface(&mut host));
    show_nothing(&mut host);
    assert!(on_surface(&mut host));
}

/// The focus comes to what a person finds first in the node: for options side by side, the one that
/// is chosen, or the first that can be.
#[gpui::test]
fn a_plugin_moves_the_focus_to_a_node(cx: &mut TestAppContext) {
    let off = r#""options":[{"key":"a","label":{"data":"a"},"disabled":true},{"key":"b","label":{"data":"b"}}]"#;
    let first = format!(r#"{{"kind":"segmented","key":"first","label":{{"text":"go"}},{off}}}"#);
    let view = column(
        "",
        &[
            &button("button", ""),
            &field("field", ""),
            &switch("toggle", "toggle", ""),
            &switch("checkbox", "checkbox", ""),
            &select("select", &["a", "b"], ""),
            &segmented("side", &["a", "b", "c"], r#""value":"b""#),
            &first,
            &rows(2, ""),
            &tabs("tabs", "one", &[("one", &[])], ""),
            &scroll("scroll", &[&text("t", "x", "")]),
        ],
    );
    let mut host = open(cx, &view);
    let alone = [
        "button", "field", "toggle", "checkbox", "select", "rows", "tabs", "scroll",
    ];
    for own in alone {
        focus_on(&mut host, Some(node(own)));
        assert_eq!(focused(&mut host), Some((node(own), None)));
    }
    focus_on(&mut host, Some(node("side")));
    assert_eq!(focused(&mut host), Some((node("side"), Some(key("b")))));
    focus_on(&mut host, Some(node("first")));
    assert_eq!(focused(&mut host), Some((node("first"), Some(key("b")))));
    focus_on(&mut host, None);
    assert!(on_surface(&mut host));
    assert_eq!(heard(&mut host), [], "a plugin is not told what it did");
    // A key goes to it at once.
    focus_on(&mut host, Some(node("toggle")));
    host.press("space");
    assert_eq!(heard(&mut host), [turned("toggle", true)]);
}

/// A press with the mouse leaves the focus in the area, whatever it is on, also what keeps its
/// press for itself. An answer moves the focus only while it is in an area of its plugin, and what
/// works with the keyboard works with the mouse.
#[gpui::test]
fn a_press_on_whatever_is_in_the_area_leaves_the_focus_in_it(cx: &mut TestAppContext) {
    let view = column(
        "",
        &[
            &text("text", "x", ""),
            &button("button", ""),
            &button("icon", r#""icon":"git","iconOnly":true"#),
            &button("off", r#""disabled":true"#),
            &field("field", ""),
            &switch("toggle", "toggle", ""),
            &switch("checkbox", "checkbox", ""),
            &select("select", &["a", "b"], ""),
            &segmented("side", &["a", "b"], ""),
            &tabs("tabs", "one", &[("one", &[]), ("two", &[])], ""),
            &rows(2, ""),
        ],
    );
    let mut host = open(cx, &view);
    resize(&mut host, 400.0, 460.0);
    let press = |host: &mut ViewTest<Host>, id: &str| {
        host.update(|_, window, cx| window.blur(cx));
        assert!(!in_surface(host));
        host.click(id);
        assert!(in_surface(host), "{id}");
    };
    let all = [
        "area-text",
        "area-button",
        "area-icon",
        "area-field",
        "area-toggle",
        "area-toggle-label",
        "area-checkbox",
        "area-checkbox-label",
        "area-side-b",
        "area-tabs-tab-2",
        "area-rows-row-1",
        "area-rows-r0-go",
    ];
    for id in all {
        press(&mut host, id);
    }
    assert_eq!(
        focused(&mut host).map(|own| own.0),
        Some(in_row("r0", "go"))
    );
    // One that is turned off leaves the focus where it was, and nothing is told that a plugin could
    // answer.
    host.update(|_, window, cx| window.blur(cx));
    heard(&mut host);
    host.click("area-off");
    assert!(!in_surface(&mut host));
    assert_eq!(heard(&mut host), []);
    // The control itself has it, so that the keys act on what was pressed.
    press(&mut host, "area-checkbox");
    assert_eq!(focused(&mut host), Some((node("checkbox"), None)));
    // The menu of a choice gives it back to the choice.
    press(&mut host, "area-select");
    host.click("area-select-option-area-select-b");
    assert_eq!(focused(&mut host), Some((node("select"), None)));
}

/// Nobody is put where they can do nothing: the area has the focus then.
#[gpui::test]
fn a_node_that_nobody_can_act_on_does_not_get_the_focus(cx: &mut TestAppContext) {
    let hidden = row(r#""visible":false"#, &[&button("hidden", "")]);
    let closed = button("closed", "");
    let view = column(
        "",
        &[
            &button("go", ""),
            &button("off", r#""disabled":true"#),
            &hidden,
            &text("text", "x", ""),
            &tabs("tabs", "one", &[("one", &[]), ("two", &[&closed])], ""),
            &rows(1, ""),
        ],
    );
    let mut host = open(cx, &view);
    let nowhere = [
        node("off"),
        node("hidden"),
        node("text"),
        node("closed"),
        node("gone"),
        in_row("r0", "off"),
        in_row("r0", "gone"),
        in_row("gone", "go"),
        Target::row_of(key("rows"), key("gone")),
    ];
    for target in nowhere {
        focus_on(&mut host, Some(node("go")));
        assert!(!on_surface(&mut host));
        focus_on(&mut host, Some(target.clone()));
        assert!(on_surface(&mut host), "{target:?}");
    }
}

/// The list has the focus for its rows: the row is the one its keys are on, in view.
#[gpui::test]
fn a_focus_on_a_row_chooses_it_and_tells_nothing(cx: &mut TestAppContext) {
    let mut host = open(cx, &rows(50, ""));
    assert!(!host.exists("area-rows-r30-go"));
    let target = Target::row_of(key("rows"), key("r30"));
    focus_on(&mut host, Some(target.clone()));
    assert_eq!(focused(&mut host), Some((node("rows"), None)));
    let row = shown(&mut host, "area-rows-row-31");
    assert_eq!(row.states, ["selected"]);
    assert!(row.active_descendant);
    assert!(is_in_view(&mut host, "area-rows-row-31"));
    assert_eq!(heard(&mut host), []);
    host.press("enter");
    let activated = geppio_plugin_api::protocol::UiHappened::Activate {
        target: Some(target),
    };
    assert_eq!(heard(&mut host), [activated]);
}

/// A row that is far away is brought into view, and then what is in it can have the focus.
#[gpui::test]
fn a_focus_on_a_control_in_a_row_brings_the_row(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&button("go", ""), &rows(50, "")]));
    host.click("area-go");
    assert_eq!(heard(&mut host), [pressed("go")]);
    focus_on(&mut host, Some(in_row("r30", "go")));
    assert_eq!(focused(&mut host), Some((in_row("r30", "go"), None)));
    let own = shown(&mut host, "area-rows-r30-go").bounds;
    assert!(f32::from(own.top()) >= 28.0 && f32::from(own.bottom()) <= 100.0);
    host.press("enter");
    let activated = geppio_plugin_api::protocol::UiHappened::Activate {
        target: Some(in_row("r30", "go")),
    };
    assert_eq!(heard(&mut host), [activated]);
}

/// A row that the view has no room for is empty: its list keeps the focus that was to
/// go into it, and shows it.
#[gpui::test]
fn a_focus_into_a_row_that_is_not_drawn_stays_with_the_list(cx: &mut TestAppContext) {
    let long = vec![r#"{"kind":"text","text":{"text":"long"}}"#; 140];
    let go = button("go", "");
    let all = [("r0", "", &long[..]), ("r1", "", &[go.as_str()][..])];
    let mut host = open(
        cx,
        &column("", &[&button("go", ""), &list("rows", &all, "")]),
    );
    fill(&mut host);
    host.click("area-go");
    host.press("shift");
    let before = draws(&host);
    focus_on(&mut host, Some(in_row("r1", "go")));
    assert_eq!(draws(&host), before + 2);
    assert_eq!(focused(&mut host), Some((node("rows"), None)));
}

/// What reads the window finds one focus in each frame, and one row that a list or a strip is on:
/// the framework stops a program that says two. A list says it before its rows are drawn, so the
/// focus goes into a row after the frame; and what has the focus itself says it alone, not every
/// list in it.
#[gpui::test]
fn who_reads_the_window_finds_one_focus(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&button("go", ""), &rows(50, "")]));
    host.cx().simulate_accessibility_activation();
    host.settle();
    host.click("area-go");
    for target in [
        in_row("r30", "go"),
        Target::row_of(key("rows"), key("r2")),
        in_row("r2", "go"),
        in_row("r40", "go"),
    ] {
        focus_on(&mut host, Some(target.clone()));
        let on = target.key().as_str() == "go";
        let on = if on { target } else { node("rows") };
        assert_eq!(focused(&mut host), Some((on, None)));
    }
    let chosen = r#""selected":"r""#;
    let lists = [
        list("one", &[("r", "", &[])], chosen),
        list("two", &[("r", "", &[])], chosen),
    ];
    let lists = [lists[0].as_str(), lists[1].as_str()];
    let in_tabs = tabs("tabs", "part", &[("part", &lists)], "");
    for view in [column("", &lists), in_tabs, scroll("s", &lists)] {
        show(&mut host, &view);
        focus_on(&mut host, None);
        assert!(on_surface(&mut host), "{view}");
    }
    focus_on(&mut host, Some(node("s")));
    assert_eq!(focused(&mut host), Some((node("s"), None)));
}

/// A row that scrolls out of view takes what is in it along: its list gets the focus, so the keys
/// go on from there. A list that is hidden does not.
#[gpui::test]
fn the_focus_in_a_row_out_of_view_goes_to_its_list(cx: &mut TestAppContext) {
    let view = |more: &str| rows(50, more);
    let mut host = open(cx, &view(""));
    host.click("area-rows-r0-go");
    assert_eq!(focused(&mut host), Some((in_row("r0", "go"), None)));
    scroll_to(&mut host, 49);
    assert!(!host.exists("area-rows-r0-go"));
    assert_eq!(focused(&mut host), Some((node("rows"), None)));
    // The same when its row is gone, or hidden with the list.
    host.click("area-rows-r49-go");
    show(&mut host, &rows(49, ""));
    assert!(on_surface(&mut host), "the row is no more");
    host.click("area-rows-r48-go");
    show(&mut host, &view(r#""visible":false"#));
    assert!(on_surface(&mut host));
}

/// Tab goes from a list to what is in the row that its keys are on, and from there out of the list,
/// whatever the number of the rows.
#[gpui::test]
fn tab_goes_into_one_row_alone(cx: &mut TestAppContext) {
    let view = column(
        "",
        &[&button("before", ""), &rows(3, ""), &button("after", "")],
    );
    let mut host = open(cx, &view);
    let next = |host: &mut ViewTest<Host>| {
        host.update(|_, window, cx| window.focus_next(cx));
        focused(host).map(|(target, _)| target)
    };
    focus_on(&mut host, Some(node("before")));
    assert_eq!(next(&mut host), Some(node("rows")));
    // No row has the keys yet.
    assert_eq!(next(&mut host), Some(node("after")));
    focus_on(&mut host, Some(node("rows")));
    host.press("down down");
    assert_eq!(next(&mut host), Some(in_row("r1", "go")));
    assert_eq!(next(&mut host), Some(node("after")));
}

/// The same with what holds more than one place, or a focus of its own: options side by side and a
/// field.
#[gpui::test]
fn tab_passes_over_the_controls_of_the_other_rows(cx: &mut TestAppContext) {
    let (side, own) = (segmented("side", &["a", "b"], ""), field("f", ""));
    let rows: [(&str, &str, &[&str]); 2] = [("r0", "", &[&side, &own]), ("r1", "", &[&side, &own])];
    let rows = list("rows", &rows, r#""selected":"r1""#);
    let view = column("", &[&button("before", ""), &rows, &button("after", "")]);
    let mut host = open(cx, &view);
    focus_on(&mut host, Some(node("before")));
    let mut went = Vec::new();
    for _ in 0..5 {
        host.update(|_, window, cx| window.focus_next(cx));
        went.extend(focused(&mut host));
    }
    let side = |option: &str| (in_row("r1", "side"), Some(key(option)));
    let expected = [
        (node("rows"), None),
        side("a"),
        side("b"),
        (in_row("r1", "f"), None),
        (node("after"), None),
    ];
    assert_eq!(went, expected);
}

/// An empty list shows nothing that has the focus, so Tab passes over it.
#[gpui::test]
fn tab_passes_over_an_empty_list(cx: &mut TestAppContext) {
    let empty = list("rows", &[], "");
    let view = column("", &[&button("a", ""), &empty, &button("b", "")]);
    let mut host = open(cx, &view);
    focus_on(&mut host, Some(node("a")));
    host.update(|_, window, cx| window.focus_next(cx));
    assert_eq!(focused(&mut host), Some((node("b"), None)));
}

/// An area that shows one tree after another keeps nothing but what its last ones have: neither
/// the focus of a node, nor its field, its list, its titles, its place or its height.
#[gpui::test]
fn nothing_is_kept_of_what_is_gone(cx: &mut TestAppContext) {
    let view = |n: usize| {
        let of = |kind: &str| format!("{kind}{n}");
        let own = [
            field(&of("field"), ""),
            list(&of("list"), &[], ""),
            tabs(&of("tabs"), "one", &[("one", &[])], ""),
            scroll(&of("scroll"), &[]),
            text(&of("text"), "x", r#""wrap":true"#),
        ];
        column("", &own.each_ref().map(String::as_str))
    };
    let mut host = open(cx, &view(0));
    let kept = |host: &ViewTest<Host>| host.read(|host, cx| host.area(cx).kept.counts());
    assert_eq!(kept(&host), [4, 1, 1, 1, 1, 2]);
    for n in 1..6 {
        show(&mut host, &view(n));
        // The focuses and the heights of the draw before are let go by the next one.
        assert_eq!(kept(&host), [8, 1, 1, 1, 1, 4]);
        give(&mut host, &Values::default());
    }
}

/// An area whose tree is taken away starts anew with the next one.
#[gpui::test]
fn an_area_without_a_tree_keeps_nothing(cx: &mut TestAppContext) {
    let own = switch("toggle", "on", "");
    let mut host = open(cx, &own);
    host.click("area-on");
    assert_eq!(shown(&mut host, "area-on").states, ["on"]);
    show_nothing(&mut host);
    show(&mut host, &own);
    assert_eq!(shown(&mut host, "area-on").states, ["off"]);
}

/// The plugin's answer comes late, or was never asked for by the last thing that the person did:
/// they are somewhere else by then, and stay there.
#[gpui::test]
fn only_the_answer_to_the_last_act_moves_the_focus(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&button("a", ""), &button("b", "")]));
    host.click("area-a");
    host.click("area-b");
    heard(&mut host);
    let ask = |host: &mut ViewTest<Host>, act: u64| {
        host.update(|host, window, cx| {
            let target = Some(node("a"));
            host.surface.focus_on(target, act, window, cx);
        });
        focused(host).map(|(target, _)| target)
    };
    for act in [0, 1, 3] {
        assert_eq!(ask(&mut host, act), Some(node("b")), "{act}");
    }
    assert_eq!(ask(&mut host, 2), Some(node("a")));
    // The person did something between what was asked and the draw.
    host.update(|host, window, cx| {
        host.surface.focus_on(Some(node("b")), 2, window, cx);
        assert_eq!((application().act)(cx), 3);
    });
    assert_eq!(focused(&mut host).map(|own| own.0), Some(node("a")));
}

/// The person left the area since the act, by something that the application did not count: the
/// focus does not come back from where they are. An act done from elsewhere may bring it.
#[gpui::test]
fn the_focus_does_not_come_back_to_who_left(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&button("a", ""), &button("b", "")]));
    host.click("area-a");
    assert_eq!(heard(&mut host), [pressed("a")]);
    host.update(|_, window, cx| window.blur(cx));
    assert!(!in_surface(&mut host));
    focus_on(&mut host, Some(node("b")));
    assert!(!in_surface(&mut host));
    // The next act is a command that the person gave while they were elsewhere.
    host.update(|_, _, cx| (application().act)(cx));
    focus_on(&mut host, Some(node("b")));
    assert_eq!(focused(&mut host).map(|own| own.0), Some(node("b")));
}

/// The person presses a control of the application while a word is being composed in a field of the
/// area. The field tells the word then, and the answer to that does not take the keyboard back.
#[gpui::test]
fn a_word_that_is_told_late_does_not_bring_the_focus_back(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&field("f", ""), &button("b", "")]));
    host.update(|host, _, cx| {
        host.also = Some(Box::new(|_, _| {
            geppui::button("aside").label("Aside").into_any_element()
        }));
        cx.notify();
    });
    host.click("area-f");
    host.update(|host, window, cx| {
        let line = host.area(cx).kept.line(&node("f")).expect("the field");
        line.update(cx, |line, cx| {
            line.replace_and_mark_text_in_range(None, "k", None, window, cx);
        });
    });
    assert_eq!(heard(&mut host), [], "it is not a word yet");
    host.click("aside");
    assert_eq!(heard(&mut host), [typed("f", "k")]);
    focus_on(&mut host, Some(node("b")));
    let has = host.update(|_, window, cx| geppui::focus::focused(window, cx));
    assert_eq!(has.as_deref(), Some("aside"));
}

/// An area that is not on screen loses what was asked: it does not take the focus when the person
/// brings it back, much later.
#[gpui::test]
fn a_focus_is_not_kept_for_an_area_that_nobody_sees(cx: &mut TestAppContext) {
    let mut host = open(cx, &button("a", ""));
    let place = |host: &mut ViewTest<Host>, size: Option<(f32, f32)>| {
        host.update(|host, _, cx| {
            host.size = size;
            cx.notify();
        });
    };
    place(&mut host, None);
    focus_on(&mut host, Some(node("a")));
    place(&mut host, Some((200.0, 100.0)));
    assert!(host.exists("area-a"));
    assert!(!in_surface(&mut host));
    // One that comes on screen by the same act takes it.
    place(&mut host, None);
    host.update(|host, window, cx| {
        host.surface.focus_on(Some(node("a")), 0, window, cx);
        host.size = Some((200.0, 100.0));
        cx.notify();
    });
    assert_eq!(focused(&mut host).map(|own| own.0), Some(node("a")));
}

/// A dialog of the application has the keyboard while it is open: no plugin takes it from there.
#[gpui::test]
fn a_dialog_keeps_the_focus(cx: &mut TestAppContext) {
    let mut host = open(cx, &button("a", ""));
    host.update(|host, _, cx| {
        host.asks = true;
        cx.notify();
    });
    let before = host.focused_control();
    assert!(before.is_some(), "the dialog took the focus as it opened");
    focus_on(&mut host, Some(node("a")));
    focus_on(&mut host, None);
    assert!(!in_surface(&mut host));
    assert_eq!(host.focused_control(), before);
    host.update(|host, _, cx| {
        host.asks = false;
        cx.notify();
    });
    assert!(!in_surface(&mut host), "nothing waited for it to close");
    focus_on(&mut host, Some(node("a")));
    assert!(in_surface(&mut host));
}

/// An area with a list in whose row `r1` the plugin puts the focus, in the frame in which the
/// application draws what `opens` says.
fn into_a_row_while(
    cx: &mut TestAppContext,
    opens: impl FnOnce(&mut Host, &mut App),
) -> ViewTest<Host> {
    let mut host = open(cx, &column("", &[&button("go", ""), &rows(3, "")]));
    host.click("area-go");
    host.update(|host, window, cx| {
        opens(host, cx);
        let act = (application().last)(cx);
        let target = Some(in_row("r1", "go"));
        host.surface.focus_on(target, act, window, cx);
        cx.notify();
    });
    host
}

/// The focus goes into a row after the frame, and a dialog that opens in that frame takes the
/// keyboard then: it keeps it, though nobody could know of it when the plugin asked.
#[gpui::test]
fn a_dialog_that_opens_in_the_same_frame_keeps_the_focus(cx: &mut TestAppContext) {
    let mut host = into_a_row_while(cx, |host, _| host.asks = true);
    assert!(!in_surface(&mut host));
    assert!(host.focused_control().is_some(), "the dialog has it");
}

/// So does whatever else takes it, without a layer over the area.
#[gpui::test]
fn what_takes_the_focus_in_the_same_frame_keeps_it(cx: &mut TestAppContext) {
    let mut host = into_a_row_while(cx, |host, cx| {
        let (own, took) = (cx.focus_handle(), Cell::new(false));
        host.also = Some(Box::new(move |window, cx| {
            if !took.replace(true) {
                let own = own.clone();
                window.defer(cx, move |window, cx| window.focus(&own, cx));
            }
            div().track_focus(&own).into_any_element()
        }));
    });
    assert!(!in_surface(&mut host));
}

/// A layer that has the keyboard without taking the focus: the list keeps what it got, and nothing
/// goes on into its row.
#[gpui::test]
fn a_layer_that_opens_in_the_same_frame_stops_the_focus(cx: &mut TestAppContext) {
    let mut host = into_a_row_while(cx, |host, cx| {
        let panel = cx.focus_handle();
        host.also = Some(Box::new(move |_, _| {
            let own = div().track_focus(&panel);
            layers::layer("above", layers::Band::DIALOG, own)
                .exclusive(&panel)
                .into_any_element()
        }));
    });
    assert_eq!(focused(&mut host), Some((node("rows"), None)));
}

/// The draw that moves the focus drew the nodes as if it were where it was, so there is one more:
/// it comes by itself, not with the next thing that happens in the window.
#[gpui::test]
fn what_has_the_focus_shows_it_at_once(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&button("go", ""), &rows(3, "")]));
    host.click("area-go");
    // The keyboard was used last, so what has the focus shows it.
    host.press("shift");
    let before = draws(&host);
    focus_on(&mut host, Some(Target::row_of(key("rows"), key("r1"))));
    assert_eq!(draws(&host), before + 2);
    assert!(shown(&mut host, "area-rows-row-2").active_descendant);
    let before = draws(&host);
    focus_on(&mut host, Some(in_row("r1", "go")));
    // The list is drawn with the focus on it, and then what is in its row takes it.
    assert_eq!(draws(&host), before + 2);
    assert_eq!(focused(&mut host), Some((in_row("r1", "go"), None)));
}
