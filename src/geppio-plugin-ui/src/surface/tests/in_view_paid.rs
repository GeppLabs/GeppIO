//! What is laid flat, and what a view may cost of it: what is in view comes first, wherever that is, and
//! a sign says that there is more only when that alone is too much.

use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::in_view::{before_lines, is_in_view, lines, signs, wheel};
use super::places::{place, rect};
use super::{Host, fill, focus_on, open, resize, show};
use crate::draw::cost;
use crate::draw::fill::{DRAW_COST, VIEW_COST};
use crate::look::RING;
use crate::testkit::{button, column, list, node, rich, row, scroll, tabs, text};
use crate::words::{IN_A_LINE, LINE_COST};

/// So many rows of a line, each with so many texts of the longest.
fn long_rows(count: usize, texts: usize) -> Vec<String> {
    let long = |key: String| format!(r#"{{"kind":"text","key":"{key}","text":{{"text":"long"}}}}"#);
    let of = |n: usize| {
        let all: Vec<String> = (0..texts).map(|at| long(format!("n{n}x{at}"))).collect();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        row("", &all)
    };
    (0..count).map(of).collect()
}

/// What one of the texts costs again.
const LONG_AGAIN: usize = cost::TEXT_AGAIN + IN_A_LINE * cost::LETTERS_AGAIN / 100;
/// And a button that says "Go".
const BUTTON_AGAIN: usize = cost::BUTTON + 2 * LINE_COST + 2 * "Go".len();

/// What one of the rows costs again, as a part of what is laid flat.
fn long_row(texts: usize) -> usize {
    cost::PART + cost::STACK + texts * LONG_AGAIN
}

/// What is past the view is there only while assistive technology reads the window, a view of it, and
/// only as far as it is paid for: it never takes what is in view, nor makes a sign that there is
/// more.
#[gpui::test]
fn past_the_view_causes_no_ellipsis(cx: &mut TestAppContext) {
    let mut host = open(cx, &before_lines(&[], 200));
    assert!(host.exists("area-n5") && !host.exists("area-n8"));
    host.cx().simulate_accessibility_activation();
    fill(&mut host);
    assert!(host.exists("area-n10") && !host.exists("area-n14"));

    // Six of these are in view and six more are past it: two more than are paid for.
    assert!(10 * long_row(12) < VIEW_COST && 11 * long_row(12) > VIEW_COST);
    let all = long_rows(200, 12);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut host = open(cx, &column("", &all));
    host.cx().simulate_accessibility_activation();
    fill(&mut host);
    assert!(host.exists("area-n9x0") && !host.exists("area-n10x0"));
    assert_eq!(signs(&mut host), 0);
    wheel(&mut host, -(RING + 900.0));
    fill(&mut host);
    assert!(host.exists("area-n50x0") && host.exists("area-n59x0"));
    assert!(!host.exists("area-n60x0"));
    assert_eq!(signs(&mut host), 0);
}

/// A sign that there is more stands only where the view ends before all that is in it, and
/// once. What comes after it shows when a person goes there.
#[gpui::test]
fn an_ellipsis_moves_with_the_view(cx: &mut TestAppContext) {
    let lines: Vec<String> = (0..80)
        .map(|line| {
            let all: Vec<String> = (0..40)
                .map(|n| button(&format!("b{line}x{n}"), ""))
                .collect();
            let all: Vec<&str> = all.iter().map(String::as_str).collect();
            row("", &all)
        })
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut host = open(cx, &column("", &lines));
    fill(&mut host);
    // Two rows and a part of a third are what a view takes, and four are in it.
    assert!(host.exists("area-b1x39") && host.exists("area-b2x9"));
    assert!(!host.exists("area-b2x39") && !host.exists("area-b3x0"));
    assert_eq!(signs(&mut host), 1);
    // The person is in what comes after the sign: that is there, and needs no other one.
    focus_on(&mut host, Some(node("b3x39")));
    fill(&mut host);
    assert!(host.exists("area-b3x39") && !host.exists("area-b3x0"));
    assert!(host.exists("area-b2x9") && !host.exists("area-b2x39"));
    assert_eq!(signs(&mut host), 1);
    let mut host = open(cx, &column("", &lines));
    wheel(&mut host, -(RING + 56.0));
    fill(&mut host);
    assert!(host.exists("area-b3x39") && !host.exists("area-b4x39") && !host.exists("area-b1x0"));
    assert_eq!(signs(&mut host), 1);
    // The place of what is not drawn is there, so what scrolls is as long as all of it. Where the last
    // of it is in view it is more than a view takes too.
    host.update(|_, window, cx| window.focus_next(cx));
    host.press("end");
    fill(&mut host);
    assert!(host.exists("area-b77x39") && !host.exists("area-b79x0"));
    assert_eq!(place(&mut host, "area-at-78").1, 44.0);
    assert_eq!(signs(&mut host), 1);
}

/// Where there is no more left for the titles of `tabs`, the sign stands for the open tab too.
#[gpui::test]
fn a_sign_stands_for_the_open_tab_too(cx: &mut TestAppContext) {
    let titles = cost::PART + cost::TABS + 60 * (cost::TITLE + 2 * LINE_COST);
    for (rows, is_paid) in [(1, true), (5, false)] {
        let left = VIEW_COST - rows * long_row(16);
        // Something is left, so the titles are the first that the sign stands for.
        assert!(left > cost::PART && (is_paid || left < titles));
        let mut all = long_rows(rows, 16);
        let keys: Vec<String> = (0..60).map(|n| format!("t{n}")).collect();
        let each: Vec<(&str, &[&str])> = keys
            .iter()
            .map(|key| (key.as_str(), &[] as &[&str]))
            .collect();
        all.push(tabs("tabs", "t0", &each, ""));
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let mut host = open(cx, &column("", &all));
        fill(&mut host);
        assert_eq!(host.exists("area-tabs"), is_paid);
        assert_eq!(host.exists("area-t0"), is_paid);
        assert_eq!(signs(&mut host), usize::from(!is_paid));
    }
}

/// A page of few nodes and much text is gone through to its end as any other: nothing of it is cut,
/// and no sign says that there is more.
#[gpui::test]
fn a_page_of_much_text_has_an_end(cx: &mut TestAppContext) {
    let paragraph = "many words ".repeat(60);
    let all: Vec<String> = (0..40)
        .map(|n| text(&format!("p{n}"), &paragraph, r#""wrap":true"#))
        .collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    assert!(40 * (cost::TEXT + LINE_COST + paragraph.len()) > DRAW_COST);
    for view in [column("", &all), scroll("s", &all)] {
        let mut host = open(cx, &view);
        fill(&mut host);
        assert_eq!(signs(&mut host), 0);
        host.update(|_, window, cx| window.focus_next(cx));
        host.press("end");
        fill(&mut host);
        assert_eq!(signs(&mut host), 0);
        let last = rect(&mut host, "area-p39");
        assert_eq!(last.1 + last.3, 100.0);
    }
}

/// So many buttons side by side, each with a key of its own.
pub(super) fn buttons(key: &str, count: usize) -> String {
    let all: Vec<String> = (0..count)
        .map(|n| button(&format!("{key}x{n}"), ""))
        .collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    row("", &all)
}

/// A part pays for its own place among the others besides what is in it, or a view full of small
/// ones would be drawn at half the price.
#[gpui::test]
fn each_part_is_paid_for(cx: &mut TestAppContext) {
    let fits = VIEW_COST / (cost::PART + BUTTON_AGAIN);
    let all: Vec<String> = (0..fits + 20)
        .map(|n| button(&format!("b{n}"), ""))
        .collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut host = open(cx, &column("", &all));
    // All of them are in view.
    resize(&mut host, 200.0, 28.0 * (fits + 20) as f32);
    fill(&mut host);
    assert!(host.exists(&format!("area-b{}", fits - 1)));
    assert!(!host.exists(&format!("area-b{fits}")));
    assert_eq!(signs(&mut host), 1);
}

/// A `scroll` with a list of two rows in view, each of so many of the longest texts, and then lines
/// of four such texts.
fn with_heavy_rows(texts: usize) -> String {
    let inside = |row: &str| -> Vec<String> {
        let long =
            |n: usize| format!(r#"{{"kind":"text","key":"{row}{n}","text":{{"text":"long"}}}}"#);
        (0..texts).map(long).collect()
    };
    let (a, b) = (inside("a"), inside("b"));
    let [a, b] = [&a, &b].map(|own| own.iter().map(String::as_str).collect::<Vec<_>>());
    let rows = list("rows", &[("a", "", &a), ("b", "", &b)], "");
    let mut all = vec![rows];
    all.extend(long_rows(100, 4));
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    scroll("s", &all)
}

/// The rows of a list come last of what is in view, and before all that is not: what a reading may go
/// on to past the edge has only what they leave.
#[gpui::test]
fn rows_in_view_come_before_what_is_past_it(cx: &mut TestAppContext) {
    let row = 48 * LONG_AGAIN + cost::ROW_FILLED;
    // Three lines are in view under the two rows, and past it there would be five.
    let in_view = 2 * row + 3 * long_row(4);
    assert!(in_view < VIEW_COST && in_view + 5 * long_row(4) > VIEW_COST);
    let mut host = open(cx, &with_heavy_rows(48));
    host.cx().simulate_accessibility_activation();
    let is_whole = |host: &mut ViewTest<Host>| {
        fill(host);
        assert_eq!(signs(host), 0);
        assert!(host.exists("area-rows-b-b47") && host.exists("area-n2x0"));
        // As much of what is past it as is paid for.
        assert!(host.exists("area-n3x0") && !host.exists("area-n7x0"));
    };
    is_whole(&mut host);
    host.assert_quiet();
    // Neither does one see a sign that stays where the rows are new.
    show(&mut host, &with_heavy_rows(0));
    show(&mut host, &with_heavy_rows(48));
    is_whole(&mut host);
    host.assert_quiet();
}

/// What rows took is there for what is past the edge once they left the view: a step past a heavy list
/// ends with as much to read on as any draw after it has.
#[gpui::test]
fn what_rows_no_longer_need_goes_to_what_is_past_the_view(cx: &mut TestAppContext) {
    let mut host = open(cx, &with_heavy_rows(48));
    host.cx().simulate_accessibility_activation();
    fill(&mut host);
    wheel(&mut host, -300.0);
    fill(&mut host);
    let drawn = |host: &mut ViewTest<Host>| -> Vec<usize> {
        let lines = 0..100;
        lines
            .filter(|n| host.exists(&format!("area-n{n}x0")))
            .collect()
    };
    let after = drawn(&mut host);
    host.update(|_, _, cx| cx.notify());
    fill(&mut host);
    assert_eq!(after, drawn(&mut host));
    let mut is_past = |n: &usize| !is_in_view(&mut host, &format!("area-n{n}x0"));
    assert!(after.iter().any(&mut is_past));
    assert_eq!(signs(&mut host), 0);
    host.assert_quiet();
}

/// A light view after one that had more than there is room for is drawn once: nothing was left out of
/// it, so there is nothing that another draw could add.
#[gpui::test]
fn a_light_view_after_a_heavy_one_is_one_draw(cx: &mut TestAppContext) {
    let three = |row: &dyn Fn(usize) -> String| {
        let all = [row(0), row(1), row(2)];
        column("", &all.each_ref().map(String::as_str))
    };
    let heavy = three(&|n| buttons(&format!("b{n}"), 60));
    let light = three(&|_| row("", &[r#"{"kind":"divider"}"#; 30]));
    let mut host = open(cx, &heavy);
    fill(&mut host);
    assert_eq!(signs(&mut host), 1);
    let draws = |host: &ViewTest<Host>| host.read(|host, cx| host.area(cx).draws);
    let before = draws(&host);
    show(&mut host, &light);
    assert_eq!((draws(&host) - before, signs(&mut host)), (1, 0));
}

/// What the person is in and scrolled away takes nothing from rows in view: there is the way to it
/// alone.
#[gpui::test]
fn rows_in_view_come_before_what_has_the_focus(cx: &mut TestAppContext) {
    const TEXTS: usize = 56;

    // All of the part that has the focus and the rows together are more than a view takes.
    let rows = 2 * TEXTS * LONG_AGAIN;
    assert!(rows < VIEW_COST && rows + long_row(TEXTS) > VIEW_COST);
    let [first] = &long_rows(1, TEXTS)[..] else {
        panic!("it is one row");
    };
    let first = first.replacen(
        r#""children":["#,
        &format!(r#""children":[{},"#, button("go", "")),
        1,
    );
    let long = |n: usize| format!(r#"{{"kind":"text","key":"r{n}","text":{{"text":"long"}}}}"#);
    let long: Vec<String> = (0..TEXTS).map(long).collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    let rows = list("rows", &[("a", "", &long), ("b", "", &long)], "");
    let mut all = vec![first];
    all.extend(lines(20));
    all.push(rows);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut host = open(cx, &scroll("s", &all));
    focus_on(&mut host, Some(node("go")));
    wheel(&mut host, -2_000.0);
    fill(&mut host);
    assert!(is_in_view(&mut host, "area-rows-b-r55"));
    assert_eq!(signs(&mut host), 0);
    assert!(host.exists("area-go") && !host.exists("area-n0x0"));
    host.assert_quiet();
}

/// Where what is in view is more than a view takes, it is drawn alone, and the area is at rest: it does
/// not try again and again whether something is left for the rest. That comes again where there is.
#[gpui::test]
fn more_in_view_than_there_is_room_for_comes_to_rest(cx: &mut TestAppContext) {
    let mut all = vec![button("go", "")];
    all.extend(lines(20));
    all.extend((0..20).map(|n| buttons(&format!("b{n}"), 40)));
    all.extend(lines(20).iter().map(|own| own.replacen("\"n", "\"m", 1)));
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut host = open(cx, &column("", &all));
    host.cx().simulate_accessibility_activation();
    focus_on(&mut host, Some(node("go")));
    wheel(&mut host, -600.0);
    fill(&mut host);
    assert_eq!(signs(&mut host), 1);
    assert!(host.exists("area-go") && !is_in_view(&mut host, "area-go"));
    host.assert_quiet();
    wheel(&mut host, -9_000.0);
    fill(&mut host);
    assert!(is_in_view(&mut host, "area-m19") && host.exists("area-m10"));
    assert_eq!(signs(&mut host), 0);
    host.assert_quiet();
}

/// The keyboard is at the control of a code that a person scrolled away, and nothing is left for what is
/// out of view: it stays there, for a frame without its place would leave the keyboard nowhere.
#[gpui::test]
fn a_control_of_a_code_keeps_the_keyboard_past_a_full_view(cx: &mut TestAppContext) {
    let mut all = vec![rich("t", "```\nx\n```", "")];
    all.extend(lines(20));
    all.extend((0..20).map(|n| buttons(&format!("b{n}"), 40)));
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut host = open(cx, &column("", &all));
    host.update(|host, window, cx| {
        window.focus(&host.area(cx).focus.clone(), cx);
        window.focus_next(cx);
    });
    let focused = host.focused_control();
    assert_eq!(focused.as_deref(), Some("area-t-text-copy-0"));
    wheel(&mut host, -700.0);
    fill(&mut host);
    assert_eq!(signs(&mut host), 1);
    assert!(!is_in_view(&mut host, "area-t-text-copy-0"));
    let focused = host.focused_control();
    assert_eq!(focused.as_deref(), Some("area-t-text-copy-0"));
    host.assert_quiet();
}

/// What is out of view is drawn when all of it is paid for. That it is not is known before all of it
/// was looked at.
#[gpui::test]
fn a_price_goes_no_further_than_it_has_to(cx: &mut TestAppContext) {
    let all: Vec<String> = (0..60).map(|n| buttons(&format!("b{n}"), 60)).collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut host = open(cx, &row("", &[&column("", &all)]));
    let mut price = |most: usize| {
        host.update(|host, window, cx| {
            let area = host.surface.area.clone();
            area.update(cx, |area, cx| area.price(most, window, cx))
        })
    };
    let all = 3_600 * BUTTON_AGAIN + 62 * cost::STACK;
    assert_eq!(price(usize::MAX), all);
    assert_eq!(price(all), all);
    let some = price(1_000);
    assert!(some > 1_000 && some <= 1_000 + BUTTON_AGAIN, "{some}");
}
