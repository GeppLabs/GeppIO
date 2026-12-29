//! What gets narrower in a row that has no room for all that is in it: texts, before what a person
//! presses.

use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::places::{place, rect};
use super::{Host, fill, first_frame, next_frame, open, resize};
use crate::testkit::{button, column, field, list, row, segmented, select, switch, tabs, text};

/// A text that is wider than any area of the tests.
fn long(key: &str) -> String {
    text(key, &"w".repeat(200), "")
}

/// A control of `kind` that says "o" so many times.
fn says(kind: &str, key: &str, count: usize) -> String {
    let label = "o".repeat(count);
    let turns = matches!(kind, "toggle" | "checkbox");
    let more = if turns { r#","value":false"# } else { "" };
    format!(r#"{{"kind":"{kind}","key":"{key}","label":{{"data":"{label}"}}{more}}}"#)
}

/// Ten buttons with an icon alone, 28 wide each.
fn ten_icons() -> Vec<String> {
    let own = |n| button(&format!("i{n}"), r#""icon":"add","iconOnly":true"#);
    (0..10).map(own).collect()
}

/// Where the text before `node` ends in a row of `width`, and where the one after it starts: the
/// place of the node is between the two.
fn between(cx: &mut TestAppContext, first: &str, node: &str, width: f32) -> (f32, f32) {
    let mut host = open(cx, &row("", &[first, node, &text("end", "x", "")]));
    resize(&mut host, width, 100.0);
    fill(&mut host);
    let (first, end) = (rect(&mut host, "area-t"), rect(&mut host, "area-end"));
    assert!(end.0 + end.2 <= width + 0.01, "{node}: {end:?}");
    (first.0 + first.2, end.0)
}

/// Each kind that a person presses or takes in at a glance, and a group of them, is as wide beside a
/// text that has no room as beside one that has.
#[gpui::test]
fn a_control_keeps_its_width_beside_a_long_text(cx: &mut TestAppContext) {
    let (one, two) = (button("one", ""), button("two", r#""icon":"add""#));
    let pair = [one.as_str(), two.as_str()];
    let badge = r#"{"kind":"badge","key":"k","text":{"data":"some words"}}"#;
    let kinds = [
        button("k", ""),
        says("button", "k", 20),
        button("k", r#""icon":"add""#),
        button("k", r#""icon":"add","iconOnly":true"#),
        badge.to_owned(),
        r#"{"kind":"icon","icon":"add"}"#.to_owned(),
        r#"{"kind":"divider"}"#.to_owned(),
        select("k", &["a", "b"], ""),
        switch("toggle", "k", ""),
        switch("checkbox", "k", ""),
        segmented("k", &["a", "b"], ""),
        row(r#""gap":4,"padding":2"#, &pair),
        column(r#""gap":4"#, &pair),
        row("", &[&row("", &pair), &column("", &[badge])]),
    ];
    for node in kinds {
        let (from, to) = between(cx, &text("t", "x", ""), &node, 600.0);
        let wide = to - from;
        assert!(wide > 0.9, "{node}");
        let (from, to) = between(cx, &long("t"), &node, 240.0);
        assert!(
            (to - from - wide).abs() < 0.01,
            "{node}: {wide}, {from}, {to}"
        );
        // On the other side of it too.
        let mut host = open(cx, &row("", &[&text("a", "x", ""), &node, &long("t")]));
        resize(&mut host, 240.0, 100.0);
        let (before, after) = (rect(&mut host, "area-a"), rect(&mut host, "area-t"));
        let own = after.0 - before.0 - before.2;
        assert!((own - wide).abs() < 0.01, "{node}: {wide} and {own}");
    }
}

/// What gives way with the texts: what holds one, a control whose text is longer than a button can
/// be, and a field, which has a least width. Beside each a button keeps its own.
#[gpui::test]
fn what_holds_a_text_gives_way_before_a_button(cx: &mut TestAppContext) {
    let go = button("go", "");
    let mut host = open(cx, &row("", &[&go]));
    let wide = rect(&mut host, "area-go").2;
    let inside = [long("in"), button("beside", "")];
    let inside = [inside[0].as_str(), inside[1].as_str()];
    let keys: Vec<String> = (0..20).map(|n| format!("option{n}")).collect();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    for node in [
        column("", &inside),
        row("", &inside),
        says("toggle", "k", 60),
        says("checkbox", "k", 60),
        segmented("k", &keys, ""),
        field("k", ""),
        list("k", &[("r", "", &inside[..1])], ""),
        column(r#""grow":true"#, &inside),
    ] {
        let mut host = open(cx, &row("", &[&node, &go]));
        let own = rect(&mut host, "area-go");
        assert!((own.2 - wide).abs() < 0.01, "{node}: {wide}, {own:?}");
        assert!((own.0 + own.2 - 200.0).abs() < 0.01, "{node}: {own:?}");
    }
    // In a row in a row the button is the last to give way too.
    let mut host = open(cx, &row("", &[&row("", &inside), &go]));
    let alone = open(cx, &row("", &[&button("beside", "")]));
    let (own, mut alone) = (rect(&mut host, "area-beside"), alone);
    assert!((own.2 - rect(&mut alone, "area-beside").2).abs() < 0.01);
}

/// Each of `ids` starts where the one before it ends, or after that.
fn beside_each_other(host: &mut ViewTest<Host>, ids: &[String]) -> Vec<f32> {
    let all: Vec<_> = ids.iter().map(|id| rect(host, id)).collect();
    for two in all.windows(2) {
        assert!(two[1].0 >= two[0].0 + two[0].2 - 0.01, "{all:?}");
    }
    all.iter().map(|own| own.2).collect()
}

/// Controls that need more room together than the row has are cut, all of them, and none is drawn over
/// another; when there is not even room for the least of each, the last ones are past its end.
#[gpui::test]
fn controls_wider_than_their_row_are_cut(cx: &mut TestAppContext) {
    for (count, is_past) in [(4, false), (12, true)] {
        let keys: Vec<String> = (0..count).map(|n| format!("b{n}")).collect();
        let ids: Vec<String> = keys.iter().map(|key| format!("area-{key}")).collect();
        let all: Vec<String> = keys.iter().map(|key| says("button", key, 20)).collect();
        let mut all: Vec<&str> = all.iter().map(String::as_str).collect();
        let long = long("t");
        all.insert(0, &long);
        let mut host = open(cx, &row("", &all));
        assert_eq!(rect(&mut host, "area-t").2, 0.0, "it gave all that it had");
        let widths = beside_each_other(&mut host, &ids);
        let most = if is_past { 28.0 } else { 50.0 };
        assert!(
            widths.iter().all(|own| (own - most).abs() < 0.01),
            "{widths:?}"
        );
    }
    // A group of them gives way as they do, and no further.
    let pair = |key: &str| {
        let two = [0, 1].map(|n| says("button", &format!("{key}{n}"), 20));
        row(&format!(r#""key":"{key}""#), &[&two[0], &two[1]])
    };
    let mut host = open(cx, &row("", &[&pair("p"), &pair("q")]));
    let ids = ["p0", "p1", "q0", "q1"].map(|key| format!("area-{key}"));
    let widths = beside_each_other(&mut host, &ids);
    assert!(
        widths.iter().all(|own| (own - 50.0).abs() < 0.01),
        "{widths:?}"
    );
    resize(&mut host, 60.0, 100.0);
    beside_each_other(&mut host, &ids);
    assert_eq!(place(&mut host, "area-p").2, 56.0);
    // So does one with a text in it, before all of them: nothing of it is drawn over what is next.
    let inside = [long("t"), says("button", "in", 20)];
    let mixed = row(r#""key":"m""#, &[&inside[0], &inside[1]]);
    let mut host = open(cx, &row("", &[&mixed, &pair("p"), &pair("q")]));
    let ids = ["in", "p0", "p1", "q0", "q1"].map(|key| format!("area-{key}"));
    let widths = beside_each_other(&mut host, &ids);
    assert!((widths[0] - 28.0).abs() < 0.01, "{widths:?}");
}

/// What is in the open one of `tabs` is never drawn over what stands beside them: they are no
/// narrower than that needs, whether it is in a row, in one in another or alone.
#[gpui::test]
fn controls_in_tabs_stay_in_them(cx: &mut TestAppContext) {
    let all = [0, 1, 2, 3].map(|n| says("button", &format!("b{n}"), 20));
    let all = row("", &all.each_ref().map(String::as_str));
    let hidden = says("button", "other", 20);
    let of = |inside: &str| tabs("k", "a", &[("a", &[inside]), ("b", &[&hidden])], "");
    let go = button("go", "");
    let ids = ["b0", "b1", "b2", "b3", "go"].map(|key| format!("area-{key}"));
    for node in [of(&all), of(&column("", &[&all])), row("", &[&of(&all)])] {
        for (more, wide) in [(None, 200.0), (Some(long("t")), 200.0), (None, 150.0)] {
            let mut children = vec![node.as_str(), go.as_str()];
            children.extend(more.as_deref());
            let mut host = open(cx, &row("", &children));
            resize(&mut host, wide, 100.0);
            let widths = beside_each_other(&mut host, &ids);
            assert!(widths[..4].iter().all(|own| *own > 27.9), "{widths:?}");
        }
    }
    // With room they take what the rest leaves, as before.
    let mut host = open(cx, &row("", &[&of(&text("in", "x", "")), &go]));
    let own = rect(&mut host, "area-go");
    assert!((own.0 + own.2 - 200.0).abs() < 0.01, "{own:?}");
}

/// A row that wraps gives each its width while there is a line for it, as before.
#[gpui::test]
fn a_row_that_wraps_goes_on_in_another_line(cx: &mut TestAppContext) {
    let (one, two) = (says("button", "one", 20), says("button", "two", 20));
    let mut host = open(cx, &row(r#""wrap":true"#, &[&long("t"), &one, &two]));
    assert_eq!(rect(&mut host, "area-t").2, 200.0);
    let (one, two) = (rect(&mut host, "area-one"), rect(&mut host, "area-two"));
    assert_eq!((one.1, two.1, one.2), (18.0, 46.0, two.2));
    // One in a row that has less than the least of all its controls together does too.
    let icons = ten_icons();
    let icons: Vec<&str> = icons.iter().map(String::as_str).collect();
    let mut host = open(cx, &row("", &[&row(r#""wrap":true"#, &icons), &long("t")]));
    let (first, last) = (rect(&mut host, "area-i0"), rect(&mut host, "area-i9"));
    assert_eq!((last.0, last.1), (2.0 * 28.0, first.1 + 28.0));
}

/// The place of what waits for its turn stands beside a text as the node will, and so does one of a
/// group: what a person reads there moves little when the node comes.
#[gpui::test]
fn a_place_that_waits_keeps_its_width(cx: &mut TestAppContext) {
    let signs: String = (0..60).filter_map(|n| char::from_u32(0x4e00 + n)).collect();
    let signs = text("first", &signs, "");
    let of = |node: &str| column("", &[&signs, &row("", &[&long("t"), node])]);
    let fresh = ["one", "two"].map(|key| says("button", key, 12));
    let pair = [fresh[0].as_str(), fresh[1].as_str()];
    let badge = says("badge", "badge", 60).replace("label", "text");
    let icons = ten_icons();
    let icons: Vec<&str> = icons.iter().map(String::as_str).collect();
    for (node, id) in [
        (fresh[0].clone(), "area-one"),
        (says("button", "long", 100), "area-long"),
        (badge, "area-badge"),
        (row(r#""gap":4"#, &pair), "area-two"),
        (column("", &pair), "area-two"),
        (tabs("k", "a", &[("a", &[&row("", &icons)])], ""), "area-i9"),
    ] {
        let before = [text("first", "x", ""), row("", &[&long("t")])];
        let mut host = open(cx, &column("", &before.each_ref().map(String::as_str)));
        resize(&mut host, 400.0, 400.0);
        fill(&mut host);
        first_frame(&mut host, &of(&node));
        assert!(!host.exists(id), "it waits");
        let before = rect(&mut host, "area-t").2;
        while next_frame(&mut host) {}
        assert!(host.exists(id));
        let after = rect(&mut host, "area-t").2;
        assert!(before < 360.0, "{before} and {after}: {node}");
        assert!(
            (before - after).abs() < 60.0,
            "{before} and {after}: {node}"
        );
    }
}
