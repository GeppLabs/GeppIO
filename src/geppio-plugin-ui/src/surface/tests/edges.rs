//! The room for the ring of a control at each edge of what cuts what is in it: the area, and a
//! `scroll`. The ring is drawn around the bounds of the control, so the room is all there is to it.

use geppui::testing::ViewTest;
use gpui::{Bounds, Pixels, TestAppContext, point, px, size};

use super::{Host, fill, focus_on, open, resize};
use crate::look::RING;
use crate::testkit::{AREA, button, column, field, node, row, scroll, switch, text};

/// The ring of a switch or a checkbox, the widest of the controls, as the library draws it.
const DRAWN: f32 = 3.0;

/// How much `inside` leaves free at each edge of `around`: left, above, right and below.
fn free(around: Bounds<Pixels>, inside: Bounds<Pixels>) -> [f32; 4] {
    let edges = [
        inside.left() - around.left(),
        inside.top() - around.top(),
        around.right() - inside.right(),
        around.bottom() - inside.bottom(),
    ];
    edges.map(f32::from)
}

/// So many lines, which make what they are in be laid flat when they are many.
fn lines(count: usize) -> Vec<String> {
    (0..count)
        .map(|n| text(&format!("n{n}"), "x", ""))
        .collect()
}

/// A checkbox at the first edges, `lines` under it, and one at the last ones.
fn at_the_edges(count: usize) -> Vec<String> {
    let mut all = vec![switch("checkbox", "first", "")];
    all.extend(lines(count));
    let last = switch("checkbox", "last", "");
    all.push(row(r#""justify":"end""#, &[&last]));
    all
}

fn of(nodes: &[String]) -> Vec<&str> {
    nodes.iter().map(String::as_str).collect()
}

/// The keyboard puts the focus on `key`, which brings it into view.
fn comes_to(host: &mut ViewTest<Host>, key: &str) {
    host.press("shift");
    focus_on(host, Some(node(key)));
    fill(host);
}

/// The ring of the checkbox `id` is all in `around`.
fn has_its_ring(host: &mut ViewTest<Host>, id: &str, around: Bounds<Pixels>) {
    let own = host.bounds(id);
    let free = free(around, own);
    assert!(free.iter().all(|free| *free >= DRAWN), "{id}: {free:?}");
}

/// A control at each edge of the area has the room of its ring there, wherever the area is scrolled
/// to and whether it is laid out as a whole or flat.
#[gpui::test]
fn the_ring_has_room_at_each_edge_of_the_area(cx: &mut TestAppContext) {
    const { assert!(RING >= DRAWN) };
    for count in [1, 10, 200] {
        let mut host = open(cx, &column("", &of(&at_the_edges(count))));
        fill(&mut host);
        let area = host.bounds(AREA);
        assert_eq!(area.size, size(px(206.0), px(106.0)));
        assert_eq!(host.bounds("area-first").origin.x, px(RING));
        has_its_ring(&mut host, "area-first", area);
        for (key, id) in [("last", "area-last"), ("first", "area-first")] {
            comes_to(&mut host, key);
            has_its_ring(&mut host, id, area);
        }
    }
    // What is as wide as the area is so between the two.
    let mut host = open(cx, &column("", &[&field("f", ""), &button("go", "")]));
    let area = host.bounds(AREA);
    let [left, _, right, _] = free(area, host.bounds("area-f"));
    // The frame of a field is 9 around its text.
    assert_eq!((left - 9.0, right - 9.0), (RING, RING));
}

/// What scrolls in an area takes no more room for it: what is in it is where its place is, and what is
/// beside it too.
#[gpui::test]
fn the_ring_has_room_at_each_edge_of_a_scroll(cx: &mut TestAppContext) {
    for (count, high) in [(1, 54.0), (10, 82.0), (200, 82.0)] {
        let own = scroll("s", &of(&at_the_edges(count)));
        let foot = text("foot", "x", "");
        let mut host = open(cx, &column("", &[&own, &foot]));
        fill(&mut host);
        let own = host.bounds("area-s");
        assert_eq!(own.origin, point(px(0.0), px(0.0)), "{count}");
        assert_eq!(own.size, size(px(206.0), px(high + 6.0)), "{count}");
        assert_eq!(host.bounds("area-foot").top(), px(3.0 + high), "{count}");
        assert_eq!(host.bounds("area-first").left(), px(RING));
        has_its_ring(&mut host, "area-first", own);
        comes_to(&mut host, "last");
        has_its_ring(&mut host, "area-last", own);
    }
}

/// One that is laid flat and shows little is as high as that, and keeps no room for more.
#[gpui::test]
fn a_flat_scroll_is_as_high_as_what_it_shows(cx: &mut TestAppContext) {
    let hidden = column(r#""visible":false"#, &of(&lines(200)));
    let own = scroll("s", &[&text("t", "x", ""), &hidden]);
    let after: Vec<String> = (0..8).map(|n| text(&format!("m{n}"), "x", "")).collect();
    let mut all = vec![own.as_str()];
    all.extend(after.iter().map(String::as_str));
    let mut host = open(cx, &column("", &all));
    fill(&mut host);
    let (own, after) = (host.bounds("area-s"), host.bounds("area-m0"));
    assert_eq!(own.size.height, px(18.0 + 2.0 * RING));
    assert_eq!(after.top(), px(RING + 18.0));
}

/// One in another, beside something and in a row: each reaches as far as the one around it lets it.
#[gpui::test]
fn a_scroll_in_a_scroll_has_the_room_too(cx: &mut TestAppContext) {
    let inner = scroll("in", &[&switch("checkbox", "on", "")]);
    let outer = scroll("out", &[&inner, &text("t", "x", "")]);
    let mut host = open(cx, &row("", &[&outer, &button("go", "")]));
    resize(&mut host, 300.0, 100.0);
    let around = [AREA, "area-out", "area-in"].map(|id| host.bounds(id));
    for around in around {
        has_its_ring(&mut host, "area-on", around);
    }
    let [area, outer, inner] = around;
    assert_eq!(outer.origin, area.origin);
    assert_eq!(inner.origin, area.origin);
}

/// A larger zoom has larger rings.
#[gpui::test]
fn the_room_goes_with_the_zoom(cx: &mut TestAppContext) {
    let mut host = open(cx, &switch("checkbox", "on", ""));
    host.update_appearance(|own| own.zoom = 2.0);
    let edges = free(host.bounds(AREA), host.bounds("area-on"));
    assert_eq!(edges[0], 2.0 * RING);
}
