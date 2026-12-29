//! Where the nodes of a tree go, and how much room each takes. The area has room for 200 by 100.

use geppui::testing::ViewTest;
use gpui::{Bounds, Pixels, Role, TestAppContext};

use super::{Host, open, resize, shown};
use crate::look::RING;
use crate::testkit::{
    button, column, field, list, row, scroll, segmented, select, switch, tabs, text,
};

/// Two hundred letters: wider than the area in any font of the tests.
fn wide() -> String {
    "w".repeat(200)
}

/// Where the node `id` is, from the corner of the room that the area has for its tree, and how large.
pub(super) fn rect(host: &mut ViewTest<Host>, id: &str) -> (f32, f32, f32, f32) {
    numbers(host.bounds(id))
}

/// The same, of the place of a `scroll`: what scrolls reaches past it at each side by the room of the
/// ring.
pub(super) fn scrolls_at(host: &mut ViewTest<Host>, id: &str) -> (f32, f32, f32, f32) {
    let (x, y, width, height) = rect(host, id);
    let both = 2.0 * RING;
    (x + RING, y + RING, width - both, height - both)
}

/// The same, of a stack: it says nothing, so only a test finds it.
pub(super) fn place(host: &mut ViewTest<Host>, id: &'static str) -> (f32, f32, f32, f32) {
    let place = host.cx().debug_bounds(id);
    numbers(place.unwrap_or_else(|| panic!("{id} is not drawn")))
}

fn numbers(Bounds { origin, size }: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    let number = |length: Pixels| f32::from(length);
    (
        number(origin.x) - RING,
        number(origin.y) - RING,
        number(size.width),
        number(size.height),
    )
}

#[gpui::test]
fn a_column_puts_its_children_one_under_the_other(cx: &mut TestAppContext) {
    let mut host = open(
        cx,
        &column(
            r#""gap":4,"padding":10"#,
            &[
                &text("a", "x", ""),
                &text("b", "x", r#""variant":"caption""#),
            ],
        ),
    );
    // As wide as the column, inside its padding.
    assert_eq!(rect(&mut host, "area-a"), (10.0, 10.0, 180.0, 18.0));
    assert_eq!(rect(&mut host, "area-b"), (10.0, 32.0, 180.0, 16.0));
}

#[gpui::test]
fn a_row_puts_its_children_side_by_side_in_the_middle(cx: &mut TestAppContext) {
    let mut host = open(
        cx,
        &row(
            r#""gap":4"#,
            &[&text("a", "x", r#""variant":"caption""#), &button("go", "")],
        ),
    );
    let (text, button) = (rect(&mut host, "area-a"), rect(&mut host, "area-go"));
    assert_eq!(button.0, text.0 + text.2 + 4.0);
    assert_eq!(button.3, 28.0);
    assert_eq!(text.1, 6.0, "in the middle of the button's height");
}

#[gpui::test]
fn align_and_justify_put_the_children_where_they_say(cx: &mut TestAppContext) {
    let at = |cx: &mut TestAppContext, more: &str| {
        let inner = button("go", "");
        let mut host = open(cx, &row(&format!(r#""grow":true,{more}"#), &[&inner]));
        let (x, y, width, height) = rect(&mut host, "area-go");
        (x, y, 200.0 - x - width, 100.0 - y - height)
    };
    let (left, top, _, _) = at(cx, r#""align":"start""#);
    assert_eq!((left, top), (0.0, 0.0));
    let (_, _, right, bottom) = at(cx, r#""align":"end","justify":"end""#);
    assert_eq!((right, bottom), (0.0, 0.0));
    let (left, top, right, bottom) = at(cx, r#""justify":"center""#);
    assert!((left - right).abs() <= 1.0, "{left} and {right}");
    assert!((top - bottom).abs() <= 1.0, "{top} and {bottom}");
}

/// The free space goes to the ones that grow, in equal parts whatever they hold: a text that
/// changes moves nothing beside it.
#[gpui::test]
fn what_grows_shares_the_free_space_in_equal_parts(cx: &mut TestAppContext) {
    let short = column(r#""key":"left","grow":true"#, &[&text("a", "x", "")]);
    let long = column(r#""key":"right","grow":true"#, &[&text("b", &wide(), "")]);
    let mut host = open(cx, &row("", &[&short, &long]));
    assert_eq!(place(&mut host, "area-left").2, 100.0);
    assert_eq!(place(&mut host, "area-right").2, 100.0);
    assert_eq!(rect(&mut host, "area-b").2, 100.0);
}

/// A text that does not fit is cut where its row ends, and pushes nothing out of the area.
#[gpui::test]
fn a_long_text_pushes_nothing_out(cx: &mut TestAppContext) {
    let mut host = open(cx, &row("", &[&text("a", &wide(), ""), &button("go", "")]));
    let (text, button) = (rect(&mut host, "area-a"), rect(&mut host, "area-go"));
    assert_eq!(text.3, 18.0, "one line");
    assert!(button.0 + button.2 <= 200.0, "{button:?}");
    assert!(text.0 + text.2 <= button.0, "{text:?} and {button:?}");
}

/// `wrap` goes on in other lines; a line feed starts one in both, and an empty line has its
/// height.
#[gpui::test]
fn a_text_has_as_many_lines_as_it_says(cx: &mut TestAppContext) {
    let height = |cx: &mut TestAppContext, data: &str, more: &str| {
        let mut host = open(cx, &column("", &[&text("a", data, more)]));
        rect(&mut host, "area-a").3
    };
    let wrap = r#""wrap":true"#;
    assert_eq!(height(cx, &wide(), ""), 18.0);
    assert!(height(cx, &wide(), wrap) >= 36.0);
    // A line that is cut takes nothing from the next one.
    assert_eq!(height(cx, &format!(r"{}\nb", wide()), ""), 36.0);
    for more in ["", wrap] {
        assert_eq!(height(cx, r"a\n\nb", more), 54.0, "{more:?}");
    }
}

/// A hidden node takes no room, nor does the space beside it.
#[gpui::test]
fn a_hidden_node_takes_no_room(cx: &mut TestAppContext) {
    let hidden = text("b", "x", r#""visible":false"#);
    let children = [&text("a", "x", ""), &hidden, &text("c", "x", "")];
    let mut host = open(cx, &column(r#""gap":4"#, &children.map(String::as_str)));
    assert!(!host.exists("area-b"));
    assert_eq!(rect(&mut host, "area-c").1, 22.0);
}

#[gpui::test]
fn a_divider_goes_across_its_stack(cx: &mut TestAppContext) {
    let line = r#"{"kind":"divider"}"#;
    let mut host = open(
        cx,
        &column("", &[&text("a", "x", ""), line, &text("b", "x", "")]),
    );
    assert_eq!(rect(&mut host, "area-b").1, 19.0);
    let between = [&button("a", ""), &line.to_owned(), &button("b", "")];
    let mut host = open(cx, &row("", &between.map(String::as_str)));
    let (a, b) = (rect(&mut host, "area-a"), rect(&mut host, "area-b"));
    assert_eq!(b.0, a.0 + a.2 + 1.0);
}

/// A scroll is as high as what it holds up to the room that the rest leaves it, at any depth.
#[gpui::test]
fn a_scroll_takes_the_room_that_is_left(cx: &mut TestAppContext) {
    let lines: Vec<String> = (0..10).map(|n| text(&format!("n{n}"), "x", "")).collect();
    let of = |count: usize| {
        let lines: Vec<&str> = lines[..count].iter().map(String::as_str).collect();
        scroll("s", &lines)
    };
    let height = |cx: &mut TestAppContext, view: &str| {
        let mut host = open(cx, view);
        let (_, y, _, height) = scrolls_at(&mut host, "area-s");
        assert_eq!(rect(&mut host, "area-foot").1, y + height);
        height
    };
    let foot = text("foot", "x", "");
    assert_eq!(height(cx, &column("", &[&of(2), &foot])), 36.0);
    assert_eq!(height(cx, &column("", &[&of(10), &foot])), 82.0);
    let deeper = column("", &[&column("", &[&of(10)]), &foot]);
    assert_eq!(height(cx, &deeper), 82.0);
    let in_a_row = column("", &[&row("", &[&of(10), &button("go", "")]), &foot]);
    assert_eq!(height(cx, &in_a_row), 82.0);
    let grows = column(r#""grow":true"#, &[&of(10)]);
    let that_grows = column("", &[&row("", &[&grows, &button("go", "")]), &foot]);
    assert_eq!(height(cx, &that_grows), 82.0);
}

/// What holds a scroll that does not show has nothing that scrolls: it keeps its height, or its
/// lines would be drawn over what comes after it.
#[gpui::test]
fn a_hidden_scroll_gives_no_room(cx: &mut TestAppContext) {
    let lines: Vec<String> = (0..10).map(|n| text(&format!("n{n}"), "x", "")).collect();
    let hidden = r#"{"kind":"scroll","key":"s","visible":false,"children":[]}"#;
    let mut inside: Vec<&str> = lines.iter().map(String::as_str).collect();
    inside.push(hidden);
    let foot = text("foot", "x", "");
    let mut host = open(cx, &column("", &[&column("", &inside), &foot]));
    assert_eq!(rect(&mut host, "area-foot").1, 180.0);
}

/// Without a scroll, nothing is squeezed: what does not fit is past the area's end, and the area
/// scrolls to it.
#[gpui::test]
fn what_does_not_scroll_keeps_its_height(cx: &mut TestAppContext) {
    let lines: Vec<String> = (0..10).map(|n| text(&format!("n{n}"), "x", "")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut host = open(cx, &column("", &[&column("", &lines)]));
    assert_eq!(rect(&mut host, "area-n9"), (0.0, 162.0, 188.0, 18.0));
}

/// A button and a badge are as wide as what they say in a column too, whatever it does with its
/// children: across the area, a badge would be a bar and a button a line of its own.
#[gpui::test]
fn a_button_and_a_badge_are_as_wide_as_their_texts(cx: &mut TestAppContext) {
    let badge = r#"{"kind":"badge","key":"badge","text":{"data":"x"}}"#;
    let icon = button("icon", r#""icon":"add","iconOnly":true"#);
    let nodes = [&button("go", ""), badge, &icon];
    let mut host = open(cx, &row("", &nodes));
    let beside = ["area-go", "area-badge", "area-icon"].map(|id| rect(&mut host, id));
    assert_eq!((beside[2].2, beside[2].3), (28.0, 28.0));
    for align in ["stretch", "start"] {
        let mut host = open(cx, &column(&format!(r#""align":"{align}""#), &nodes));
        for (id, beside) in std::iter::zip(["area-go", "area-badge", "area-icon"], beside) {
            let (x, _, width, height) = rect(&mut host, id);
            assert_eq!(
                (x, width, height),
                (0.0, beside.2, beside.3),
                "{align}: {id}"
            );
        }
    }
}

/// What says that there is nothing is in the middle of its place, with its buttons.
#[gpui::test]
fn what_says_that_there_is_nothing_is_in_the_middle(cx: &mut TestAppContext) {
    let view = format!(
        r#"{{"kind":"empty","key":"none","title":{{"data":"x"}},"body":{{"data":"y"}},"icon":"bell","children":[{}]}}"#,
        button("go", "")
    );
    let mut host = open(cx, &view);
    resize(&mut host, 200.0, 200.0);
    assert_eq!(
        shown(&mut host, "area-none-title").role,
        Some(Role::Heading)
    );
    for id in ["area-none-title", "area-none-detail", "area-go"] {
        let (x, _, width, _) = rect(&mut host, id);
        let (left, right) = (x, 200.0 - x - width);
        assert!((left - right).abs() <= 1.0, "{id}: {left} and {right}");
    }
}

/// The end, from the area's top, of what `view` takes with a line of 18 under it.
fn height(cx: &mut TestAppContext, view: &str) -> f32 {
    let mut host = open(cx, &column("", &[view, &text("foot", "x", "")]));
    rect(&mut host, "area-foot").1
}

/// A field is as wide as its column, or takes what the rest of its row leaves.
#[gpui::test]
fn a_field_takes_the_room_across(cx: &mut TestAppContext) {
    assert_eq!(height(cx, &field("f", "")), 28.0);
    let mut host = open(cx, &column("", &[&field("f", "")]));
    // Its text is inside the frame, 8 and a line of 1 from each side.
    let (x, _, width, _) = rect(&mut host, "area-f");
    assert_eq!((x, width), (9.0, 182.0));
    let mut host = open(cx, &row("", &[&field("f", ""), &button("go", "")]));
    let button = rect(&mut host, "area-go");
    assert_eq!(button.0 + button.2, 200.0);
    let (x, _, width, _) = rect(&mut host, "area-f");
    assert_eq!(x + width + 9.0, button.0);
}

/// The control, a space of 8 and its label, which is cut when there is no more room.
#[gpui::test]
fn a_switch_stands_before_its_label(cx: &mut TestAppContext) {
    for kind in ["toggle", "checkbox"] {
        let long = format!(
            r#"{{"kind":"{kind}","key":"on","label":{{"data":"{}"}},"value":true}}"#,
            wide()
        );
        for view in [switch(kind, "on", ""), long] {
            let mut host = open(cx, &row("", &[&view, &button("go", "")]));
            let (own, label) = (rect(&mut host, "area-on"), rect(&mut host, "area-on-label"));
            assert_eq!(label.0, own.0 + own.2 + 8.0);
            let go = rect(&mut host, "area-go");
            assert!(go.0 + go.2 <= 200.0, "{kind}: {go:?}");
        }
    }
    let mut host = open(cx, &switch("checkbox", "on", ""));
    let (_, _, width, height) = rect(&mut host, "area-on");
    assert_eq!((width, height), (14.0, 14.0));
}

/// A `select` is 180 wide while there is that much, and as high as the other controls.
#[gpui::test]
fn a_select_has_one_width(cx: &mut TestAppContext) {
    let own = select("n", &["a", "b"], r#""value":"a""#);
    let mut host = open(cx, &column("", &[&own]));
    assert_eq!(rect(&mut host, "area-n"), (0.0, 0.0, 180.0, 28.0));
    let mut host = open(
        cx,
        &row("", &[&own, &button("one", ""), &button("two", "")]),
    );
    let two = rect(&mut host, "area-two");
    assert!(two.0 + two.2 <= 200.0, "{two:?}");
    assert!(rect(&mut host, "area-n").2 < 180.0);
}

/// Options side by side that do not fit are cut where their place ends, and push nothing.
#[gpui::test]
fn options_side_by_side_stay_in_the_area(cx: &mut TestAppContext) {
    let keys: Vec<String> = (0..20).map(|n| format!("option{n}")).collect();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    let side = segmented("n", &keys, "");
    let mut host = open(cx, &row("", &[&side, &button("go", "")]));
    let go = rect(&mut host, "area-go");
    assert!(go.0 + go.2 <= 200.0, "{go:?}");
    // Nor do they go on under what comes after them.
    let mut host = open(cx, &row("", &[&side, &text("t", "xxxx", "")]));
    host.click("area-t");
    assert!(host.read(|host, _| host.heard.is_empty()));
}

/// A list is as high as its rows, 28 each while a line of text is all there is in one, up to the
/// room that the rest leaves it; past it, it scrolls.
#[gpui::test]
fn a_list_is_as_high_as_its_rows(cx: &mut TestAppContext) {
    let inside = text("t", "x", "");
    let of = |count: usize| {
        let keys: Vec<String> = (0..count).map(|n| format!("r{n}")).collect();
        let rows: Vec<(&str, &str, &[&str])> =
            keys.iter().map(|key| (key.as_str(), "", &[][..])).collect();
        list("rows", &rows, "")
    };
    assert_eq!(height(cx, &of(0)), 0.0);
    assert_eq!(height(cx, &of(2)), 56.0);
    assert_eq!(height(cx, &of(50)), 82.0);
    let line: [(&str, &str, &[&str]); 1] = [("r", "", &[&inside, &button("go", "")])];
    let mut host = open(cx, &list("rows", &line, ""));
    let (own, words) = (
        rect(&mut host, "area-rows-row-1"),
        rect(&mut host, "area-rows-r-t"),
    );
    // The highest thing in it, 4 above and under, and the line that shows the keys. The list
    // keeps 15 at its right for its bar.
    assert_eq!((own.2, own.3), (185.0, 38.0));
    assert_eq!((words.0, words.1), (9.0, 10.0));
}

/// The titles in a line of 28, cut at 200, and the open part under it.
#[gpui::test]
fn a_part_is_under_the_titles(cx: &mut TestAppContext) {
    let inside = text("t", "x", "");
    let mut host = open(cx, &tabs("tabs", "one", &[("one", &[&inside])], ""));
    assert_eq!(rect(&mut host, "area-tabs"), (0.0, 0.0, 200.0, 28.0));
    assert_eq!(rect(&mut host, "area-t"), (0.0, 28.0, 200.0, 18.0));
    let long = format!(
        r#"{{"kind":"tabs","key":"tabs","label":{{"text":"go"}},"value":"t","children":[{{"kind":"tab","key":"t","label":{{"data":"{}"}}}}]}}"#,
        wide()
    );
    let mut host = open(cx, &long);
    assert_eq!(rect(&mut host, "area-tabs-tab-1").2, 220.0);
    // What scrolls in the open part takes the room that is left, as anywhere, and keeps the height
    // of two rows.
    let lines: Vec<String> = (0..10).map(|n| text(&format!("n{n}"), "x", "")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let part = scroll("s", &lines);
    assert_eq!(
        height(cx, &tabs("tabs", "one", &[("one", &[&part])], "")),
        28.0 + 56.0
    );
}
