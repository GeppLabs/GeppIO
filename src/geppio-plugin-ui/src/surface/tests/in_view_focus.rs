//! Where the focus goes in what is laid flat: Tab and the plugin bring it to what is out of view and
//! was never built, and it is never on something that is not drawn.

use geppio_plugin_api::view::{NodeKey, Target};
use geppui::testing::ViewTest;
use gpui::{App, TestAppContext, Window};

use super::budget::once_drawn;
use super::in_view::{before_lines, built, focused, in_a_scroll, is_in_view, lines, wheel};
use super::{Host, focus_on, give, heard, on_surface, open, pressed, resize, show, typed};
use crate::draw::cost;
use crate::draw::fill::VIEW_COST;
use crate::testkit::{
    a_flag, button, column, field, key, list, node, prepared, row, scroll, segmented, select, set,
    switch, tabs, text,
};
use crate::values::Values;
use crate::words::IN_A_LINE;

/// Controls of every kind, each with so many lines after it.
fn controls(between: usize, with_a_list: bool) -> Vec<String> {
    let in_row = row("", &[&button("r1", ""), &button("r2", "")]);
    let off = button("off", r#""disabled":true"#);
    let in_tab = [button("t1", ""), button("t2", "")];
    let part = tabs(
        "tabs",
        "one",
        &[
            ("one", &[&in_tab[0], &in_tab[1]]),
            ("two", &[&button("no", "")]),
        ],
        "",
    );
    let go = [button("go", ""), button("last", "")];
    let go = [go[0].as_str(), go[1].as_str()];
    let rows: [(&str, &str, &[&str]); 3] = [("a", "", &go), ("b", "", &go), ("c", "", &go)];
    let mut own = vec![
        button("first", ""),
        in_row,
        off,
        switch("toggle", "on", ""),
        segmented("which", &["x", "y"], ""),
        part,
        field("f", ""),
        select("menu", &["a", "b"], ""),
    ];
    if with_a_list {
        own.push(list("rows", &rows, r#""selected":"b""#));
        own.push(button("after", ""));
    }
    let mut all = Vec::new();
    for (index, control) in own.into_iter().enumerate() {
        all.push(control);
        all.extend((0..between).map(|n| text(&format!("l{index}-{n}"), "x", "")));
    }
    all
}

/// What Tab comes to, one after the other, from the first control on until it is back there. Each is
/// in view, and no more than a frame after the key.
fn around(host: &mut ViewTest<Host>, back: bool) -> Vec<(Target, Option<NodeKey>)> {
    focus_on(host, Some(node("first")));
    host.press("shift");
    let mut went = Vec::new();
    for _ in 0..40 {
        host.update(|_, window, cx| {
            if back {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
        });
        // The area or the scroll has it for its keys.
        let Some(place) = focused(host) else {
            assert!(on_surface(host));
            continue;
        };
        if place.0 == node("s") {
            continue;
        }
        let key = place.0.key().as_str().to_owned();
        let id = match (&place.1, place.0.row()) {
            // The list may be higher than the area: what is seen is the row that has its keys.
            _ if key == "rows" => "area-rows-b-go".to_owned(),
            (Some(option), _) => format!("area-{key}-{}", option.as_str()),
            (None, Some(row)) => format!("area-rows-{}-{key}", row.as_str()),
            (None, None) => format!("area-{key}"),
        };
        assert!(is_in_view(host, &id), "{id}");
        went.push(place);
        if key == "first" {
            return went;
        }
    }
    panic!("it went {went:?}");
}

/// Tab goes through what is out of view and was never built as through what is there: the same
/// controls in the same order, both ways, each in view.
#[gpui::test]
fn tab_goes_through_what_is_not_built_in_its_order(cx: &mut TestAppContext) {
    for with_a_list in [false, true] {
        let of = |between: usize| {
            let all = controls(between, with_a_list);
            let all: Vec<&str> = all.iter().map(String::as_str).collect();
            if with_a_list {
                scroll("s", &all)
            } else {
                column("", &all)
            }
        };
        let mut whole = open(cx, &of(1));
        let mut flat = open(cx, &of(20));
        assert_eq!(built(&mut whole), 0);
        assert!(built(&mut flat) > 0);
        for back in [false, true] {
            let went = around(&mut whole, back);
            assert!(went.len() >= 10, "{went:?}");
            assert_eq!(around(&mut flat, back), went, "{back}");
        }
    }
}

/// The plugin moves the focus to a node that is out of view and was never built: it comes into view
/// with the focus, and a key acts on it. So does a control in a row of a list there.
#[gpui::test]
fn a_plugin_moves_the_focus_to_what_is_not_built(cx: &mut TestAppContext) {
    let go = button("go", "");
    let keys: Vec<String> = (0..30).map(|n| format!("r{n}")).collect();
    let go = [go.as_str()];
    let rows: Vec<(&str, &str, &[&str])> =
        keys.iter().map(|key| (key.as_str(), "", &go[..])).collect();
    let mut all = vec![button("here", "")];
    all.extend(lines(100));
    all.push(button("there", ""));
    all.push(segmented("which", &["x", "y"], r#""value":"y""#));
    all.push(field("f", ""));
    all.push(button("off", r#""disabled":true"#));
    let with_a_list = [&all[..], &[list("rows", &rows, "")]].concat();
    let of = |all: &[String]| -> Vec<String> { all.to_vec() };
    for (nodes, in_scroll) in [(of(&all), false), (with_a_list, true)] {
        let nodes: Vec<&str> = nodes.iter().map(String::as_str).collect();
        let view = if in_scroll {
            scroll("s", &nodes)
        } else {
            column("", &nodes)
        };
        let mut host = open(cx, &view);
        for (target, option, id) in [
            ("there", None, "area-there"),
            ("which", Some("y"), "area-which-y"),
            ("f", None, "area-f"),
            ("here", None, "area-here"),
        ] {
            focus_on(&mut host, Some(node(target)));
            assert_eq!(focused(&mut host), Some((node(target), option.map(key))));
            assert!(is_in_view(&mut host, id), "{id}");
        }
        host.press("enter");
        assert_eq!(heard(&mut host), [pressed("here")]);
        focus_on(&mut host, Some(node("off")));
        assert!(on_surface(&mut host));
        if !in_scroll {
            continue;
        }
        for row in ["r29", "r3"] {
            let target = Target::in_row(key("rows"), key(row), key("go"));
            focus_on(&mut host, Some(target.clone()));
            assert_eq!(focused(&mut host), Some((target, None)), "{row}");
            assert!(is_in_view(&mut host, &format!("area-rows-{row}-go")));
        }
    }
}

/// What the person is in stays when they scroll it away: a field goes on taking what they write, and
/// is in view again with it. A button keeps the focus for the next key of Tab.
#[gpui::test]
fn what_has_the_focus_stays_out_of_view(cx: &mut TestAppContext) {
    let first = [field("f", ""), button("one", ""), button("two", "")];
    let first = first.each_ref().map(String::as_str);
    for view in [before_lines(&first, 200), in_a_scroll(&first, 200)] {
        let mut host = open(cx, &view);
        host.click("area-f");
        host.type_text("a");
        wheel(&mut host, -1_500.0);
        assert!(!is_in_view(&mut host, "area-f"));
        assert!(!host.exists("area-n0") && host.exists("area-n80"));
        assert_eq!(focused(&mut host), Some((node("f"), None)));
        host.type_text("b");
        assert_eq!(heard(&mut host), [typed("f", "a"), typed("f", "ab")]);
        assert!(is_in_view(&mut host, "area-f"));
        focus_on(&mut host, Some(node("one")));
        wheel(&mut host, -1_500.0);
        assert_eq!(focused(&mut host), Some((node("one"), None)));
        host.update(|_, window, cx| window.focus_next(cx));
        assert_eq!(focused(&mut host), Some((node("two"), None)));
        assert!(is_in_view(&mut host, "area-two"));
    }
}

/// What has the focus and is hidden, disabled or gone gives it to the area where it is laid flat too,
/// be it in view or not.
#[gpui::test]
fn the_focus_of_what_is_gone_goes_to_the_area(cx: &mut TestAppContext) {
    let hides = r#""visible":{"bind":"status.on"}"#;
    let off = r#""disabled":{"bind":"status.off"}"#;
    let value = |field: &str, on: bool| set(&Values::default(), &[(field, a_flag(on))]);
    for (more, before, after) in [
        (hides, value("on", true), value("on", false)),
        (off, value("off", false), value("off", true)),
    ] {
        for away in [0.0, -900.0] {
            let own = button("go", more);
            let mut host = open(cx, &before_lines(&[&own], 200));
            give(&mut host, &before);
            focus_on(&mut host, Some(node("go")));
            wheel(&mut host, away);
            assert_eq!(focused(&mut host), Some((node("go"), None)));
            give(&mut host, &after);
            assert!(on_surface(&mut host), "{more} {away}");
        }
    }
    let mut host = open(cx, &before_lines(&[&button("go", "")], 200));
    focus_on(&mut host, Some(node("go")));
    show(&mut host, &before_lines(&[], 200));
    assert!(on_surface(&mut host));
}

/// So many texts, each as long as a line shows, and what one costs again.
fn heavy(count: usize) -> (Vec<String>, usize) {
    let long = "x".repeat(IN_A_LINE);
    let all = (0..count).map(|n| text(&format!("h{n}"), &long, ""));
    (all.collect(), once_drawn(long.len()))
}

/// Tab and the plugin come to a control that stands in a row after more than a whole view takes, and
/// it is drawn and takes a key: nothing between two others is passed over.
#[gpui::test]
fn the_focus_comes_to_a_control_after_much_text(cx: &mut TestAppContext) {
    let (mut inside, each) = heavy(132);
    assert!(inside.len() * each > VIEW_COST);
    inside.push(button("deep", ""));
    let inside: Vec<&str> = inside.iter().map(String::as_str).collect();
    let mut all = vec![button("first", "")];
    all.extend(lines(50));
    all.push(row("", &inside));
    all.extend(lines(50).iter().map(|own| own.replacen("\"n", "\"m", 1)));
    all.push(button("last", ""));
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    for view in [column("", &all), scroll("s", &all)] {
        let mut host = open(cx, &view);
        focus_on(&mut host, Some(node("first")));
        let goes = |host: &mut ViewTest<Host>, back: bool| {
            host.update(|_, window, cx| {
                if back {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
            });
        };
        let is_on = |host: &mut ViewTest<Host>, key: &str| {
            assert_eq!(focused(host), Some((node(key), None)));
            assert!(is_in_view(host, &format!("area-{key}")), "{key}");
            host.press("enter");
            assert_eq!(heard(host), [pressed(key)]);
        };
        goes(&mut host, false);
        is_on(&mut host, "deep");
        goes(&mut host, false);
        is_on(&mut host, "last");
        goes(&mut host, true);
        is_on(&mut host, "deep");
        goes(&mut host, true);
        is_on(&mut host, "first");
        focus_on(&mut host, Some(node("deep")));
        is_on(&mut host, "deep");
    }
}

/// A control in a `scroll` has the focus only where it is drawn, also when what is around the
/// `scroll` took nearly all that a view may cost.
#[gpui::test]
fn what_tab_comes_to_is_drawn_when_little_is_left(cx: &mut TestAppContext) {
    let (heavy, each) = heavy(129);
    let left = VIEW_COST - 2 * cost::PART - cost::STACK - cost::SCROLL - heavy.len() * each;
    let line = cost::PART + cost::TEXT_AGAIN;
    // The lines in view of the `scroll`, which is 192 high, are more than is left.
    assert!(left < 10 * line, "{left}");
    let heavy: Vec<&str> = heavy.iter().map(String::as_str).collect();
    let mut all = vec![row("", &heavy)];
    let mut inside = lines(100);
    inside.push(button("far", ""));
    let inside: Vec<&str> = inside.iter().map(String::as_str).collect();
    all.push(scroll("s", &inside));
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut host = open(cx, &column("", &all));
    resize(&mut host, 200.0, 300.0);
    focus_on(&mut host, Some(node("s")));
    host.update(|_, window, cx| window.focus_next(cx));
    assert_eq!(focused(&mut host), Some((node("far"), None)));
    assert!(host.exists("area-far"));
    host.press("enter");
    assert_eq!(heard(&mut host), [pressed("far")]);
}

/// Tab comes to a control that was to be built, and in the same frame what it is in is gone: the area
/// takes the focus, and the next key goes on from there.
#[gpui::test]
fn a_focus_on_its_way_is_not_lost(cx: &mut TestAppContext) {
    let first = button("first", "");
    let mut inside = lines(100);
    inside.push(button("far", ""));
    let inside: Vec<&str> = inside.iter().map(String::as_str).collect();
    let hidden = scroll("s", &inside).replacen('{', r#"{"visible":{"bind":"status.on"},"#, 1);
    let long = column("", &[&[first.as_str()][..], &inside[..]].concat());
    let in_scroll = column("", &[&first, &hidden]);
    let is_on = |on: bool| set(&Values::default(), &[("on", a_flag(on))]);
    type Act<'a> = &'a dyn Fn(&mut Host, &mut Window, &mut App);
    let goes: Act<'_> = &|host, _, cx| {
        let off = std::sync::Arc::new(is_on(false));
        host.surface.set(off, cx);
    };
    let comes: Act<'_> = &|host, _, cx| {
        let few = column("", &[&first, &text("t", "x", "")]);
        host.surface.show(Some(prepared(&few)), cx);
    };
    for (view, from, act) in [
        (&long, "first", comes),
        (&in_scroll, "s", comes),
        (&in_scroll, "s", goes),
    ] {
        let mut host = open(cx, view);
        give(&mut host, &is_on(true));
        focus_on(&mut host, Some(node(from)));
        host.update(|host, window, cx| {
            window.focus_next(cx);
            let area = host.area(cx);
            assert!(area.focus.contains_focused(window, cx) && !area.focus.is_focused(window));
            assert!(area.kept.focused(window).is_none(), "it is on its way");
            act(host, window, cx);
        });
        assert!(on_surface(&mut host), "{from}");
        host.assert_quiet();
    }
}
