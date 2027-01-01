//! What scrolls and holds much is laid flat, and only what is in view of it is built: it looks and
//! reads as it does when all of it is there. The area is 200 by 100 unless a test says another size, and
//! a line is 18 high.

use geppio_plugin_api::view::{Kind, NodeKey, Target};
use geppui::automation::Shown;
use geppui::testing::ViewTest;
use gpui::{
    App, InputEvent, Keystroke, Role, ScrollDelta, ScrollEvent, TestAppContext, Window, point, px,
};

use super::places::rect;
use super::{
    AREA, Host, draws, focus_on, give, on_surface, open, open_with, prepared, resize, show,
    show_nothing, shown,
};
use crate::look::RING;
use crate::prepared::FEW;
use crate::testkit::{
    a_text, button, code, column, copy_button, field, list, node, rich, row, scroll, segmented,
    select, set, switch, tabs, text,
};
use crate::values::Values;

/// So many texts of a line.
pub(super) fn lines(count: usize) -> Vec<String> {
    (0..count)
        .map(|n| text(&format!("n{n}"), "x", ""))
        .collect()
}

/// A column of `first`, and then of so many lines.
pub(super) fn before_lines(first: &[&str], count: usize) -> String {
    let lines = lines(count);
    let rest = lines.iter().map(String::as_str);
    let all: Vec<&str> = first.iter().copied().chain(rest).collect();
    column("", &all)
}

/// The same in a `scroll`.
pub(super) fn in_a_scroll(first: &[&str], count: usize) -> String {
    before_lines(first, count).replacen(r#""column""#, r#""scroll","key":"s""#, 1)
}

/// The node that has the focus, and its option.
pub(super) fn focused(host: &mut ViewTest<Host>) -> Option<(Target, Option<NodeKey>)> {
    host.update(|host, window, cx| {
        let place = host.area(cx).kept.focused(window)?;
        Some((place.0.1.clone(), place.1.clone()))
    })
}

/// Whether it is between the top and the bottom of the area.
pub(super) fn is_in_view(host: &mut ViewTest<Host>, id: &str) -> bool {
    let (_, top, _, height) = rect(host, id);
    top >= -RING && top + height <= 100.0 + RING
}

/// How many signs say that there is more, alone or at the end of a text that is cut.
pub(super) fn signs(host: &mut ViewTest<Host>) -> usize {
    let all = host.elements().into_iter();
    all.filter(|own| {
        own.name
            .as_deref()
            .is_some_and(|name| name.ends_with('\u{2026}'))
    })
    .count()
}

/// The parts that one draw of the area builds.
pub(super) fn built(host: &mut ViewTest<Host>) -> usize {
    host.settle();
    host.update(|host, _, cx| {
        host.surface.area.update(cx, |area, cx| {
            (area.draws, area.parts) = (0, 0);
            cx.notify();
        });
    });
    host.read(|host, cx| {
        let area = host.area(cx);
        assert_eq!(area.draws, 1);
        area.parts
    })
}

/// Turns the wheel over the area.
pub(super) fn wheel(host: &mut ViewTest<Host>, by: f32) {
    let position = point(px(20.0), px(50.0));
    host.cx()
        .simulate_mouse_move(position, None, Default::default());
    host.cx().simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(by))),
        ..Default::default()
    });
    host.settle();
}

/// However many there are, a person goes through all of them, and a draw builds those in view. No
/// sign says that there is more: the bar does.
#[gpui::test]
fn a_thousand_texts_show_whole(cx: &mut TestAppContext) {
    for view in [before_lines(&[], 1_000), in_a_scroll(&[], 1_000)] {
        let mut host = open(cx, &view);
        let in_view = 100_usize.div_ceil(18) + 1;
        assert!(built(&mut host) <= in_view, "{}", built(&mut host));
        host.update(|_, window, cx| window.focus_next(cx));
        let mut seen = 0;
        while host.exists(&format!("area-n{seen}")) {
            while host.exists(&format!("area-n{seen}")) {
                let own = rect(&mut host, &format!("area-n{seen}"));
                assert_eq!((own.2, own.3), (188.0, 18.0));
                seen += 1;
            }
            assert_eq!(signs(&mut host), 0);
            host.press("pagedown");
        }
        assert_eq!(seen, 1_000);
        assert_eq!(rect(&mut host, "area-n999").1, 82.0);
        assert!(built(&mut host) <= in_view);
        host.press("home");
        assert_eq!(rect(&mut host, "area-n0").1, 0.0);
        host.assert_quiet();
    }
}

/// Nodes of every way to lie in a column, one of them in tabs in tabs.
fn of_every_way() -> Vec<String> {
    let long = "many words ".repeat(12);
    let side = row(
        r#""gap":4,"padding":4,"align":"center""#,
        &[&button("side", ""), &text("by", "x", "")],
    );
    let narrow = column(
        r#""align":"end","gap":2"#,
        &[
            &button("narrow", ""),
            &column("", &[&text("deep", "x", "")]),
        ],
    );
    let inner = tabs("in", "a", &[("a", &[&text("in-a", "x", "")])], "");
    let options = segmented("which", &["one", "two"], "");
    let outer = tabs(
        "out",
        "p",
        &[
            ("p", &[&text("in-p", "x", ""), &inner, &options]),
            ("q", &[]),
        ],
        "",
    );
    let spaced = column(
        r#""gap":8,"padding":12.5"#,
        &[&text("wraps", &long, r#""wrap":true"#), &side, &narrow],
    );
    vec![
        text("head", "x", r#""variant":"heading""#),
        spaced,
        r#"{"kind":"divider"}"#.to_owned(),
        outer,
        switch("toggle", "on", ""),
        select("menu", &["a", "b"], ""),
        field("f", ""),
        r#"{"kind":"empty","key":"none","title":{"data":"x"},"body":{"data":"y"}}"#.to_owned(),
    ]
}

/// What of the area is in view, but for its bar, whose length goes by heights that were not seen
/// yet when not all of it is built.
fn in_view(host: &mut ViewTest<Host>) -> Vec<(String, Option<Role>, [f32; 4])> {
    let all = host.elements().into_iter();
    let mut all: Vec<_> = all
        .filter(|own| !own.id.contains("scrollbar") && is_seen(own))
        .map(|own| {
            let id = own.id.to_string();
            let place = [
                own.bounds.left(),
                own.bounds.top(),
                own.bounds.size.width,
                own.bounds.size.height,
            ];
            // What an open tab holds is as high as what is built of it.
            let place = if own.role == Some(Role::TabPanel) {
                [0.0; 4]
            } else {
                place.map(f32::from)
            };
            (id, own.role, place)
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn is_seen(own: &Shown) -> bool {
    own.bounds.bottom() > px(0.0) && own.bounds.top() < px(100.0)
}

/// A tree with one node more than are laid out as a whole looks as it did, wherever it is scrolled
/// to: each node in view has the same place, and nothing else is there.
#[gpui::test]
fn the_65th_node_changes_no_place(cx: &mut TestAppContext) {
    let first = of_every_way();
    let first: Vec<&str> = first.iter().map(String::as_str).collect();
    let (mut few, mut lines) = (before_lines(&first, 0), 0);
    let mut one_more = few.clone();
    while !prepared(&one_more).is_flat() {
        few = one_more;
        lines += 1;
        one_more = before_lines(&first, lines);
    }
    // Some of these count more than a node for what they say.
    assert!((FEW - 8..=FEW).contains(&prepared(&few).pieces().count()));
    let mut whole = open(cx, &few);
    let mut flat = open(cx, &one_more);
    assert_eq!(built(&mut whole), 0);
    assert!(built(&mut flat) > 0);
    for host in [&mut whole, &mut flat] {
        focus_on(host, None);
        // The keys show where the focus is from here on.
        host.press("shift");
    }
    let mut seen = 0;
    for step in 0..12 {
        let (own, other) = (in_view(&mut whole), in_view(&mut flat));
        assert!(!own.is_empty());
        assert_eq!(own, other, "after {step} steps");
        seen += own.len();
        whole.press("down");
        flat.press("down");
    }
    assert!(seen > 60, "{seen}");
}

/// What the library keeps of a node by its place among the ids goes on when the column that it is in
/// is laid flat with the next tree, and when it is no more: a menu stays open, and how far the area
/// was scrolled.
#[gpui::test]
fn what_is_open_stays_open_at_the_65th_node(cx: &mut TestAppContext) {
    let menu = select("menu", &["a", "b"], "");
    let menu = column("", &[&column("", &[&menu])]);
    let mut host = open(cx, &before_lines(&[&menu], 20));
    wheel(&mut host, -10.0);
    host.click("area-menu");
    for lines in [30, 90, 95, 20] {
        show(&mut host, &before_lines(&[&menu], lines));
        assert!(host.exists("area-menu-caption"), "{lines}");
        assert_eq!(rect(&mut host, "area-n0").1, 18.0, "{lines}");
    }
}

/// An area draws its next tree at once with the bar that the last one had: neither what comes to be
/// laid flat nor what is no more shows without it for a frame, and Tab comes to the area in it.
#[gpui::test]
fn the_bar_does_not_go_for_a_frame(cx: &mut TestAppContext) {
    for (first, lines) in [(20, 90), (90, 20)] {
        let mut host = open(cx, &before_lines(&[], first));
        let before = draws(&host);
        show(&mut host, &before_lines(&[], lines));
        assert_eq!(draws(&host) - before, 1, "{lines}");
        assert_eq!(rect(&mut host, "area-n0").2, 188.0);
        host.update(|_, window, cx| {
            window.blur(cx);
            window.focus_next(cx);
        });
        assert!(on_surface(&mut host), "{lines}");
    }
}

/// What is laid flat has a height wherever it is, so a draw builds no more than is in view.
#[gpui::test]
fn what_is_laid_flat_has_a_height(cx: &mut TestAppContext) {
    let (long, line) = (in_a_scroll(&[], 500), text("line", "x", ""));
    for view in [
        before_lines(&[], 500),
        long.clone(),
        column("", &[&line, &long]),
        column("", &[&column("", &[&long, &line]), &line]),
        row("", &[&line, &column(r#""grow":true"#, &[&long])]),
        tabs("tabs", "one", &[("one", &[&long])], ""),
    ] {
        let mut host = open(cx, &view);
        let parts = built(&mut host);
        assert!((1..=7).contains(&parts), "{parts}: {}", &view[..90]);
        host.assert_quiet();
    }
    // What would have none there is laid out as a whole.
    let grows = column(r#""grow":true"#, &[&long]);
    for view in [
        list("rows", &[("a", "", &[&grows])], ""),
        row(r#""wrap":true"#, &[&line, &grows]),
    ] {
        assert_eq!(built(&mut open(cx, &view)), 0, "{}", &view[..90]);
    }
}

/// Something of every kind that a part can be, but for a text that goes on in other lines, each with
/// what it is.
fn parts_of_every_kind() -> Vec<(&'static str, String)> {
    let (x, go) = (text("x", "x", ""), button("go", ""));
    let two = [x.as_str(), go.as_str()];
    let empty = |more: &str| {
        format!(r#"{{"kind":"empty","key":"k","title":{{"data":"x"}},"children":[{more}]}}"#)
    };
    let full = empty(&go).replace(r#""title""#, r#""icon":"bell","body":{"data":"x"},"title""#);
    let as_wide = r#""gap":4,"padding":5,"align":"start""#;
    let in_tabs = tabs("tabs", "one", &[("one", &two), ("two", &[&x])], "");
    vec![
        ("text", x.clone()),
        ("heading", text("k", "x", r#""variant":"heading""#)),
        ("caption", text("k", "x", r#""variant":"caption""#)),
        ("lines", text("k", "x", "").replace("\"x\"", r#""x\nx""#)),
        ("a line that may wrap", text("k", "x", r#""wrap":true"#)),
        ("divider", r#"{"kind":"divider"}"#.to_owned()),
        ("richText", rich("k", "x", "")),
        ("a title", rich("k", "# x", "")),
        ("a smaller title", rich("k", "## x", "")),
        ("an item in a quotation", rich("k", "> - x", "")),
        ("a line between two parts", rich("k", "---", "")),
        ("a table", rich("k", "| x |\n| --- |\n| y |", "")),
        ("codeBlock", code("k", "x\ny", "")),
        ("a folded code", code("k", &"x\n".repeat(30), "")),
        (
            "copyButton",
            row(
                "",
                &[
                    &copy_button("k", "t"),
                    &rich("t", "x", r#""visible":false"#),
                ],
            ),
        ),
        ("icon", r#"{"kind":"icon","icon":"add"}"#.to_owned()),
        (
            "badge",
            r#"{"kind":"badge","text":{"data":"x"}}"#.to_owned(),
        ),
        ("empty", empty("")),
        ("empty with all that it may have", full),
        (
            "empty with a body that has no text yet",
            empty("").replace(r#""title""#, r#""body":{"bind":"status.none"},"title""#),
        ),
        ("button", go.clone()),
        ("textField", field("k", "")),
        ("toggle", switch("toggle", "k", "")),
        ("checkbox", switch("checkbox", "k", "")),
        ("select", select("k", &["a", "b"], "")),
        ("segmented", segmented("k", &["a", "b"], "")),
        ("list", list("k", &[("a", "", &[&x]), ("b", "", &[])], "")),
        ("row", row(r#""gap":4,"padding":5"#, &two)),
        (
            "row that goes on in another line",
            row(
                r#""gap":4,"wrap":true"#,
                &[&field("a", ""), &select("b", &["a"], ""), &field("c", "")],
            ),
        ),
        ("column", row("", &[&column(as_wide, &two)])),
        ("tabs", row("", &[&in_tabs])),
        ("scroll", row("", &[&scroll("k", &two)])),
    ]
}

/// A bar and a jump go by how high a part is taken to be before it was drawn: that is how high it is
/// drawn, whatever it is.
#[gpui::test]
fn a_part_is_as_high_as_it_is_taken_to_be(cx: &mut TestAppContext) {
    // The first part after the one above it, as it is drawn and as it is taken to be.
    let heights = |host: &mut ViewTest<Host>| {
        let (above, below) = (rect(host, "area-above"), rect(host, "area-n0"));
        let own = std::sync::Arc::new((Kind::Scroll, node("s")));
        let taken = host.update(|host, _, cx| {
            host.surface.area.update(cx, |area, _| {
                let laid = area.kept.scroll(&own).as_flat();
                let (_, laid) = laid.expect("it is laid flat");
                laid.part(1).height(below.2)
            })
        });
        (below.1 - above.1 - above.3, taken)
    };
    for (kind, view) in parts_of_every_kind() {
        let mut host = open(cx, &in_a_scroll(&[&text("above", "x", ""), &view], 100));
        resize(&mut host, 400.0, 640.0);
        let (drawn, taken) = heights(&mut host);
        assert!((drawn - taken).abs() < 1.0, "{kind}: {drawn}, not {taken}");
        if kind == "tabs" {
            // It goes by the tab that the person opened.
            host.click("area-tabs-tab-2");
            let (now, taken) = heights(&mut host);
            assert!(
                now < drawn && (now - taken).abs() < 1.0,
                "{now}, not {taken}"
            );
        }
    }
}

/// What is in view goes by one reading of the tree until that or a value is another one: a step of the
/// wheel reads none of it again.
#[gpui::test]
fn the_parts_are_worked_out_when_they_change(cx: &mut TestAppContext) {
    let bound = r#"{"kind":"text","key":"t","text":{"bind":"status.text"}}"#;
    let view = before_lines(&[bound], 200);
    let mut host = open(cx, &view);
    let laid = |host: &ViewTest<Host>| {
        host.read(|host, cx| {
            let (_, laid) = host.area(cx).bar.as_flat().expect("it is laid flat");
            laid
        })
    };
    let first = laid(&host);
    let before = draws(&host);
    wheel(&mut host, -40.0);
    assert_eq!(draws(&host) - before, 1);
    assert!(std::rc::Rc::ptr_eq(&laid(&host), &first));
    let values = set(&Values::default(), &[("text", a_text("now"))]);
    give(&mut host, &values);
    assert_eq!(draws(&host) - before, 2);
    let next = laid(&host);
    assert!(!std::rc::Rc::ptr_eq(&next, &first));
    show(&mut host, &view);
    assert!(!std::rc::Rc::ptr_eq(&laid(&host), &next));
}

/// What shows nothing yet takes no room, and it is there as soon as the plugin gives it something to
/// show, also as the first of all.
#[gpui::test]
fn what_a_value_brings_is_seen(cx: &mut TestAppContext) {
    let bound = |kind: &str| {
        format!(r#"{{"kind":"{kind}","key":"{kind}","text":{{"bind":"status.text"}}}}"#)
    };
    let first = [bound("badge"), bound("text")];
    let first = first.each_ref().map(String::as_str);
    let says = |text: &str| set(&Values::default(), &[("text", a_text(text))]);
    for view in [before_lines(&first, 200), in_a_scroll(&first, 200)] {
        for before in [Values::default(), says("")] {
            let mut host = open(cx, &view);
            give(&mut host, &before);
            assert!(!host.exists("area-badge"));
            give(&mut host, &says("now"));
            let (badge, text) = (rect(&mut host, "area-badge"), rect(&mut host, "area-text"));
            assert!(badge.3 > 0.0 && text.3 > 0.0, "{badge:?} {text:?}");
            assert!(text.1 >= badge.1 + badge.3);
            assert!(rect(&mut host, "area-n0").1 >= text.1 + text.3);
            give(&mut host, &before);
            assert!(!host.exists("area-badge"));
            // What a person reads further on stays where it is.
            wheel(&mut host, -200.0);
            let read = rect(&mut host, "area-n12");
            give(&mut host, &says("now"));
            assert_eq!(rect(&mut host, "area-n12"), read);
        }
    }
}

/// Whoever leaves the start in the very frame that brings something there is not held: they see what
/// they see when nothing comes.
#[gpui::test]
fn who_leaves_the_start_is_not_held_there(cx: &mut TestAppContext) {
    let step = |window: &mut Window, cx: &mut App| {
        let step = ScrollEvent {
            position: point(px(20.0), px(50.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-0.5))),
            ..Default::default()
        };
        window.dispatch_event(step.to_platform_input(), cx);
    };
    let press = |key: &'static str, window: &mut Window, cx: &mut App| {
        let key = Keystroke::parse(key).expect("it is a key");
        window.dispatch_keystroke(key, cx);
    };
    type Act<'a> = &'a dyn Fn(&mut Window, &mut App);
    let acts: [(&str, Act<'_>); 3] = [
        ("area-n2", &step),
        ("area-n2", &|window, cx| press("down", window, cx)),
        ("area-n199", &|window, cx| press("end", window, cx)),
    ];
    let badge = r#"{"kind":"badge","key":"badge","text":{"bind":"status.text"}}"#;
    let value = set(&Values::default(), &[("text", a_text("now"))]);
    for view in [before_lines(&[badge], 200), in_a_scroll(&[badge], 200)] {
        for (id, act) in acts {
            let [alone, with_a_value] = [false, true].map(|comes| {
                let mut host = open(cx, &view);
                wheel(&mut host, 0.0);
                host.update(|_, window, cx| window.focus_next(cx));
                let surface = host.read(|host, _| host.surface.clone());
                let value = std::sync::Arc::new(value.clone());
                host.cx().update(|window, cx| {
                    act(window, cx);
                    if comes {
                        surface.set(value, cx);
                    }
                });
                host.settle();
                assert!(!host.exists("area-badge"));
                rect(&mut host, id)
            });
            // The first of what is laid flat has the room of the ring above it, and is not the first
            // any more.
            let moved = alone.1 - with_a_value.1;
            assert!(moved == 0.0 || moved == RING, "{id}: {moved}");
            assert_eq!((with_a_value.0, with_a_value.3), (alone.0, alone.3), "{id}");
        }
    }
}

/// Assistive technology finds what the open tab holds in it, also when its parts are laid flat.
#[gpui::test]
fn an_open_tab_holds_its_parts(cx: &mut TestAppContext) {
    let inside = lines(100);
    let inside: Vec<&str> = inside.iter().map(String::as_str).collect();
    let view = tabs("tabs", "one", &[("one", &inside), ("two", &[])], "");
    let mut host = open(cx, &column("", &[&view]));
    assert!(built(&mut host) < 10);
    let part = shown(&mut host, "area-one");
    assert_eq!(part.role, Some(Role::TabPanel));
    assert_eq!(part.name.as_deref(), Some("one"));
    let first = shown(&mut host, "area-n0").bounds;
    assert!(part.bounds.contains(&first.center()));
    assert_eq!(rect(&mut host, "area-n0").1, 28.0);
    host.click("area-tabs-tab-2");
    // One that holds nothing is there too.
    assert_eq!(shown(&mut host, "area-two").role, Some(Role::TabPanel));
    assert!(!host.exists("area-one") && !host.exists("area-n0"));
}

/// Neither the area nor its bar keeps a node of a tree that is laid flat, or the values.
#[gpui::test]
fn nothing_is_kept_of_a_tree_that_was_laid_flat(cx: &mut TestAppContext) {
    let first = [field("f", ""), select("menu", &["a", "b"], "")];
    let first = first.each_ref().map(String::as_str);
    for view in [before_lines(&first, 200), in_a_scroll(&first, 200)] {
        let tree = prepared(&view);
        let kept = std::sync::Arc::downgrade(&tree);
        let mut host = open_with(cx, move |surface, cx| surface.show(Some(tree), cx));
        focus_on(&mut host, Some(node("f")));
        wheel(&mut host, -900.0);
        assert_eq!(kept.strong_count(), 1);
        show_nothing(&mut host);
        assert_eq!(kept.strong_count(), 0);
    }
}

/// A step of the wheel draws the area once, and a new tree no more often than one that is laid out as
/// a whole does.
#[gpui::test]
fn what_is_laid_flat_is_drawn_no_more_often(cx: &mut TestAppContext) {
    let wraps = text("w", &"many words ".repeat(30), r#""wrap":true"#);
    let mut host = open(cx, &before_lines(&[&wraps], 300));
    let during = |host: &mut ViewTest<Host>, act: &dyn Fn(&mut ViewTest<Host>)| {
        let before = draws(host);
        act(host);
        draws(host) - before
    };
    assert_eq!(during(&mut host, &|host| wheel(host, -20.0)), 1);
    let next = before_lines(&[&wraps, &button("go", "")], 300);
    assert!(during(&mut host, &|host| show(host, &next)) <= 2);
    assert_eq!(during(&mut host, &|host| show(host, &next)), 1);
    assert!(during(&mut host, &|host| resize(host, 150.0, 90.0)) <= 2);
    host.assert_quiet();
    assert!(host.exists(AREA));
}
