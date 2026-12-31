//! What an area does with a tree that needs more room than it has. That is 200 by 100 unless a test
//! says another size.

use geppui::testing::ViewTest;
use gpui::{Bounds, Pixels, TestAppContext, px};

use super::places::{rect, scrolls_at};
use super::{Host, draws, focus_on, give, on_surface, open, resize, show};
use crate::testkit::{
    a_flag, button, code, column, field, list, rich, row, scroll, segmented, select, set, switch,
    tabs, text,
};
use crate::values::Values;

/// So many lines of 18, each a text under a key of `name` and its number.
fn lines(name: &str, count: usize) -> Vec<String> {
    (0..count)
        .map(|n| text(&format!("{name}{n}"), "x", ""))
        .collect()
}

fn of(nodes: &[String]) -> Vec<&str> {
    nodes.iter().map(String::as_str).collect()
}

/// A list of so many rows of 28.
fn rows(key: &str, count: usize) -> String {
    let keys: Vec<String> = (0..count).map(|n| format!("r{n}")).collect();
    let rows: Vec<(&str, &str, &[&str])> =
        keys.iter().map(|key| (key.as_str(), "", &[][..])).collect();
    list(key, &rows, "")
}

/// How much higher than the area its content is.
fn past(host: &ViewTest<Host>) -> f32 {
    host.read(|host, cx| f32::from(host.area(cx).bar.past()))
}

/// Without something in it that scrolls, what does not fit would be cut with no sign of it: for the
/// details of what a person is about to allow, that is a danger.
#[gpui::test]
fn an_area_whose_content_is_higher_scrolls(cx: &mut TestAppContext) {
    let all = lines("n", 10);
    let mut host = open(cx, &column("", &of(&all)));
    assert_eq!(past(&host), 80.0);
    // The bar has room of its own beside the content.
    assert_eq!(rect(&mut host, "area-n0"), (0.0, 0.0, 188.0, 18.0));
    // The area has the focus for the keys that scroll it, and Tab comes to it.
    host.update(|_, window, cx| window.focus_next(cx));
    assert!(on_surface(&mut host));
    host.press("end");
    assert_eq!(rect(&mut host, "area-n9"), (0.0, 82.0, 188.0, 18.0));
    // Another tree is scrolled as far as this one was.
    show(&mut host, &column("", &of(&lines("m", 10))));
    assert_eq!(rect(&mut host, "area-m9"), (0.0, 82.0, 188.0, 18.0));
}

/// The keyboard finds what is past the area's end: the area brings it into view.
#[gpui::test]
fn the_keyboard_brings_what_it_comes_to_into_view(cx: &mut TestAppContext) {
    let mut all = lines("n", 10);
    all.push(button("go", ""));
    let mut host = open(cx, &column("", &of(&all)));
    host.press("shift");
    for _ in 0..2 {
        host.update(|_, window, cx| window.focus_next(cx));
    }
    let (_, top, _, height) = rect(&mut host, "area-go");
    assert!(top >= 0.0 && top + height <= 100.0, "{top} and {height}");
}

/// An area whose content fits has no bar, and is no stop of Tab: its keys would do nothing.
#[gpui::test]
fn an_area_whose_content_fits_does_not_scroll(cx: &mut TestAppContext) {
    let mut all = lines("n", 4);
    all.push(button("go", ""));
    let mut host = open(cx, &column("", &of(&all)));
    assert_eq!(past(&host), 0.0);
    assert_eq!(rect(&mut host, "area-n0").2, 200.0);
    host.update(|_, window, cx| window.focus_next(cx));
    assert!(!on_surface(&mut host));
    // One line more, and it does.
    resize(&mut host, 200.0, 99.0);
    assert_eq!(past(&host), 1.0);
    focus_on(&mut host, None);
    resize(&mut host, 200.0, 100.0);
    assert_eq!(past(&host), 0.0);
}

/// The bar takes room from what it is beside, which may be lower for it: here a line holds two
/// others than without a bar. A bar that went by the draw before alone would come and go for ever,
/// so it stays while the tree and the size are the same. The area draws once more to be passed over
/// by Tab, since beside its bar nothing is past its end.
#[gpui::test]
fn a_bar_that_showed_stays(cx: &mut TestAppContext) {
    // Without the bar the first two are on a line, and then the last one: 56 and 56. With it the
    // first one is alone on its line, which is low, and the others are on the next: 18 and 56.
    let high = |key: &str| {
        let (one, two) = (button(key, ""), button(&format!("{key}-2"), ""));
        column("", &[&one, &two])
    };
    let (low, one, two) = (
        text("low", "xxxxxxxxxxxxxxxx", ""),
        high("one"),
        high("two"),
    );
    let lines = row(r#""wrap":true"#, &[&low, &one, &two]);
    let fits = text("fits", "x", "");
    for (view, after, takes) in [
        (lines.clone(), column("", &[&fits]), 3),
        (scroll("s", &[&lines]), scroll("s", &[&fits]), 2),
    ] {
        let mut host = open(cx, &view);
        resize(&mut host, 640.0, 480.0);
        let first = rect(&mut host, "area-one");
        let (first, second) = (first.0 + first.2, rect(&mut host, "area-two").2);
        assert!(
            second + 12.0 < first - second,
            "the last two fit beside a bar"
        );
        // The first two fit, and not beside a bar; the area is between the two heights.
        let before = draws(&host);
        resize(&mut host, first + 1.0, 90.0);
        assert_eq!(draws(&host) - before, takes, "{view}");
        host.assert_quiet();
        assert_eq!(past(&host), 0.0);
        host.update(|_, window, cx| window.focus_next(cx));
        assert!(!on_surface(&mut host), "its keys would do nothing");
        assert_eq!(rect(&mut host, "area-one").1, 18.0, "beside the bar");
        assert_eq!(rect(&mut host, "area-two").1, 18.0);
        // One of another size has its own, and so has another tree: this one fits without a bar.
        resize(&mut host, first + 1.0, 112.0);
        host.assert_quiet();
        assert_eq!(rect(&mut host, "area-one").1, 0.0);
        resize(&mut host, first + 1.0, 90.0);
        show(&mut host, &after);
        host.assert_quiet();
        assert_eq!(rect(&mut host, "area-fits").2, first + 1.0);
    }
}

/// A bar goes with what it was for: a value that hides that, or a tab that is no longer open,
/// leaves no bar beside the rest.
#[gpui::test]
fn a_bar_goes_with_what_it_was_for(cx: &mut TestAppContext) {
    let hides = |view: String| view.replacen('{', r#"{"visible":{"bind":"status.on"},"#, 1);
    let fits = text("fits", "x", "");
    let on = set(&Values::default(), &[("on", a_flag(true))]);
    // The second time it is laid flat.
    for count in [10, 100] {
        let high = hides(column("", &of(&lines("n", count))));
        for view in [column("", &[&fits, &high]), scroll("s", &[&fits, &high])] {
            let mut host = open(cx, &view);
            give(&mut host, &on);
            assert_eq!(rect(&mut host, "area-fits").2, 188.0, "{view}");
            give(&mut host, &Values::default());
            assert_eq!(rect(&mut host, "area-fits").2, 200.0, "{view}");
            host.assert_quiet();
        }
        let (many, fits) = (lines("n", count), [fits.as_str()]);
        let parts = [("high", &of(&many)[..]), ("low", &fits[..])];
        let mut host = open(cx, &tabs("t", "high", &parts, ""));
        assert_eq!(rect(&mut host, "area-n0").2, 188.0);
        host.click("area-t-tab-2");
        assert_eq!(rect(&mut host, "area-fits").2, 200.0);
        host.assert_quiet();
    }
}

/// A column that grows is as high as the area, and a higher one as high as what it holds.
#[gpui::test]
fn what_grows_fills_the_area(cx: &mut TestAppContext) {
    let foot = text("foot", "x", "");
    let between = r#""grow":true,"justify":"between""#;
    let mut host = open(cx, &column(between, &[&text("t", "x", ""), &foot]));
    assert_eq!(rect(&mut host, "area-foot").1, 82.0);
    assert_eq!(past(&host), 0.0);
}

/// The node that comes after another starts where that one ends.
fn in_order(host: &mut ViewTest<Host>, ids: &[&str]) {
    let all: Vec<Bounds<Pixels>> = ids.iter().map(|id| host.bounds(id)).collect();
    for (at, two) in all.windows(2).enumerate() {
        assert!(
            two[1].top() >= two[0].bottom() - px(0.01),
            "{} is drawn over {}: {two:?}",
            ids[at + 1],
            ids[at]
        );
    }
}

/// What scrolls gives way to what does not, down to the height of two rows; the area scrolls for
/// the rest. Nothing is ever drawn over what comes after it.
#[gpui::test]
fn what_scrolls_keeps_the_height_of_two_rows(cx: &mut TestAppContext) {
    let foot = text("foot", "x", "");
    let inside = lines("in", 10);
    type Place = fn(&mut ViewTest<Host>, &str) -> (f32, f32, f32, f32);
    let kinds: [(String, Place); 2] = [
        (scroll("s", &of(&inside)), scrolls_at),
        (rows("s", 10), rect),
    ];
    for (own, place) in kinds {
        for (above, height, higher) in [
            (0, 82.0, 0.0),
            (1, 64.0, 0.0),
            (2, 56.0, 10.0),
            (8, 56.0, 118.0),
        ] {
            let head = column("", &of(&lines("n", above)));
            let mut host = open(cx, &column("", &[&head, &own, &foot]));
            let (_, top, _, own) = place(&mut host, "area-s");
            assert_eq!((top, own), (18.0 * above as f32, height), "under {above}");
            assert_eq!(past(&host), higher, "under {above}");
            assert!(rect(&mut host, "area-foot").1 >= top + own - 0.01);
        }
    }
    // One that holds less is no higher than that, also when it held more before.
    let head = column("", &of(&lines("n", 8)));
    let short: [(String, Place, f32); 2] = [
        (scroll("s", &[&text("t", "x", "")]), scrolls_at, 18.0),
        (rows("s", 1), rect, 28.0),
    ];
    for (own, place, height) in short {
        let mut host = open(cx, &column("", &[&head, &own, &foot]));
        assert_eq!(place(&mut host, "area-s").3, height);
        assert_eq!(past(&host), 144.0 + height + 18.0 - 100.0);
        for (count, height) in [(2, 36.0), (1, 18.0), (0, 0.0), (10, 82.0), (1, 18.0)] {
            let own = scroll("s", &of(&inside[..count]));
            show(&mut host, &column("", &[&own, &foot]));
            assert_eq!(scrolls_at(&mut host, "area-s").3, height, "{count} lines");
            assert_eq!(past(&host), 0.0, "{count} lines");
            // Its bar has room of its own while there is one.
            if count > 0 {
                let wide = if count == 10 { 188.0 } else { 200.0 };
                assert_eq!(rect(&mut host, "area-in0").2, wide, "{count} lines");
            }
        }
    }
}

/// Of two parts that hold something that scrolls, the one that needs little is not squeezed under
/// what it needs because the other could be long.
#[gpui::test]
fn a_long_list_squeezes_nothing_beside_it(cx: &mut TestAppContext) {
    let short = [&lines("n", 4)[..], &[rows("short", 1)]].concat();
    let first = column(r#""gap":2,"padding":3"#, &of(&short));
    let second = column("", &[&rows("long", 200), &text("foot", "x", "")]);
    let mut host = open(cx, &column("", &[&first, &second]));
    resize(&mut host, 200.0, 300.0);
    let ids = ["area-n0", "area-n3", "area-short", "area-long", "area-foot"];
    in_order(&mut host, &ids);
    // Four lines and a row, four spaces of 2 and one of 3 at each side.
    assert_eq!(rect(&mut host, "area-long").1, 114.0);
    assert_eq!(rect(&mut host, "area-long").3, 300.0 - 114.0 - 18.0);
    // In a tab, and side by side.
    let part = tabs("tabs", "one", &[("one", &[&first])], "");
    let mut host = open(cx, &column("", &[&part, &second]));
    resize(&mut host, 200.0, 300.0);
    in_order(
        &mut host,
        &["area-tabs", "area-n0", "area-n3", "area-short", "area-long"],
    );
    let side = row("", &[&first, &text("beside", "x", "")]);
    let mut host = open(cx, &column("", &[&side, &second]));
    resize(&mut host, 200.0, 300.0);
    in_order(
        &mut host,
        &["area-n0", "area-n3", "area-short", "area-long"],
    );
}

/// The height of each kind is what the area counts on beside something that scrolls: with room for
/// it and two rows nothing is past the end, and with a pixel less one is.
#[gpui::test]
fn the_height_of_every_kind_is_known(cx: &mut TestAppContext) {
    let wide = "wide words ".repeat(12);
    let grown = column(r#""grow":true"#, &[&text("t", "x", "")]);
    let kinds = [
        (
            column(
                r#""gap":3,"padding":5"#,
                &[&text("t", "x", ""), &text("u", "x", "")],
            ),
            49.0,
        ),
        (
            row(
                r#""gap":3,"padding":5"#,
                &[&text("t", "x", ""), &button("go", "")],
            ),
            38.0,
        ),
        (
            row(
                r#""align":"stretch""#,
                &[&text("t", "x", ""), &button("go", "")],
            ),
            28.0,
        ),
        (
            row("", &[r#"{"kind":"divider"}"#, &text("t", "x", "")]),
            18.0,
        ),
        (
            row(r#""align":"stretch""#, &[&grown, &text("t", "x", "")]),
            18.0,
        ),
        (r#"{"kind":"divider"}"#.to_owned(), 1.0),
        (text("k", "x", ""), 18.0),
        (text("k", r"x\ny", ""), 36.0),
        (text("k", "x", r#""variant":"caption""#), 16.0),
        (text("k", "x", r#""variant":"heading""#), 20.0),
        (text("k", "x", r#""variant":"code""#), 18.0),
        (rich("k", "# x", ""), 24.0),
        (
            rich("k", "x\n\n---\n\nx", ""),
            20.0 + 8.0 + 1.0 + 8.0 + 20.0,
        ),
        // Its top line, a line and the place of its bar.
        (code("k", "x", ""), 32.0 + 18.0 + 12.0),
        (r#"{"kind":"icon","icon":"add"}"#.to_owned(), 16.0),
        (r#"{"kind":"badge","text":{"data":"x"}}"#.to_owned(), 18.0),
        (button("k", ""), 28.0),
        (button("k", r#""icon":"add","iconOnly":true"#), 28.0),
        (field("k", ""), 28.0),
        (switch("toggle", "k", ""), 18.0),
        (switch("checkbox", "k", ""), 18.0),
        (select("k", &["a"], ""), 28.0),
        (segmented("k", &["a", "b"], ""), 26.0),
        (tabs("k", "a", &[("a", &[&text("t", "x", "")])], ""), 46.0),
        (rows("k", 1), 28.0),
        // Three lines, each of them at its end: the last one starts after the one above it.
        (
            row(
                r#""wrap":true,"gap":8,"justify":"end""#,
                &[
                    &select("a", &["a"], ""),
                    &select("b", &["a"], ""),
                    r#"{"kind":"icon","icon":"add"}"#,
                ],
            ),
            88.0,
        ),
    ];
    for (view, height) in kinds {
        let view = column("", &[&view, &rows("rows", 50)]);
        let mut host = open(cx, &view);
        for (room, higher) in [(56.0, 0.0), (55.0, 1.0)] {
            resize(&mut host, 200.0, height + room);
            assert_eq!(past(&host), higher, "{height} and {room}: {view}");
        }
    }
    // What goes on in other lines is as high as the width makes it.
    let buttons: Vec<String> = (0..12).map(|n| button(&format!("b{n}"), "")).collect();
    let wraps = [
        text("k", &wide, r#""wrap":true"#),
        format!(
            r#"{{"kind":"empty","key":"k","title":{{"data":"x"}},"body":{{"data":"{wide}"}}}}"#
        ),
        row(
            r#""key":"k","wrap":true,"gap":4,"padding":2"#,
            &of(&buttons),
        ),
    ];
    for view in wraps {
        let view = column("", &[&view, &rows("rows", 50)]);
        let mut host = open(cx, &view);
        for width in [200.0, 120.0, 400.0] {
            resize(&mut host, width, 600.0);
            let height = rect(&mut host, "area-rows").1;
            assert!(
                height > 28.0,
                "it has more than one line at {width}: {view}"
            );
            for (room, higher) in [(56.0, 0.0), (55.0, 1.0)] {
                resize(&mut host, width, height + room);
                assert_eq!(past(&host), higher, "{height} and {room}: {view}");
            }
        }
    }
}

/// A height that depends on the width is known after one draw, so there is a second one, and no
/// more: not for a tree that has it again, nor for one with nothing that scrolls.
#[gpui::test]
fn a_height_that_was_not_known_costs_one_more_draw(cx: &mut TestAppContext) {
    let wide = "wide words ".repeat(12);
    let long = text("t", &wide, r#""wrap":true"#);
    let mut host = open(cx, &text("t", "x", ""));
    resize(&mut host, 200.0, 400.0);
    let count = |host: &mut ViewTest<Host>, view: &str| {
        let before = draws(host);
        show(host, view);
        draws(host) - before
    };
    assert_eq!(count(&mut host, &column("", &[&long])), 1);
    let beside = column("", &[&long, &rows("rows", 3)]);
    // The list says its height a frame after the first, as the library's own does.
    assert_eq!(count(&mut host, &beside), 2);
    assert_eq!(count(&mut host, &beside), 1);
    assert!(host.exists("area-rows-row-3"));
}
