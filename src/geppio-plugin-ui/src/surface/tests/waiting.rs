//! What a frame that has not enough for all that is new leaves for a later one, and what it does not:
//! the order, the room of what waits, and what a person is in.

use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::filling::{HEBREW, LATIN, frames, of_signs, page, said, tall};
use super::places::rect;
use super::{
    Host, fill, first_frame, focus_on, in_surface, listed, name, next_frame, on_surface, show, told,
};
use crate::draw::cost;
use crate::draw::fill::{DRAW_COST, NEW_COST, TAKE_COST, VIEW_COST};
use crate::testkit::{button, column, node, prepared, row, scroll, switch, text};
use crate::words::LINE_COST;

/// So many signs, from the one of the number `from` on: 45 of them are more than a frame.
fn signs(from: u32, count: u32) -> String {
    let all = (from..from + count).map(|own| 0x4e00 + own);
    all.filter_map(char::from_u32).collect()
}

/// A button that says `label`.
fn says(key: &str, label: &str) -> String {
    format!(r#"{{"kind":"button","key":"{key}","label":{{"data":"{label}"}}}}"#)
}

/// Does `look` in each frame of what was just shown, from the first one on.
fn in_each_frame(host: &mut ViewTest<Host>, mut look: impl FnMut(&mut ViewTest<Host>)) -> usize {
    let mut count = 1;
    loop {
        look(host);
        if !next_frame(host) {
            return count;
        }
        count += 1;
    }
}

/// A full view of a large tree leaves something for what is new, and that is more than one thing.
#[gpui::test]
fn a_full_view_of_a_large_tree_goes_on(cx: &mut TestAppContext) {
    let (rows, across, new) = (36, 10, 30);
    let hidden: Vec<String> = (0..1_600)
        .map(|n| text(&format!("h{n}"), "x", ""))
        .collect();
    let hidden: Vec<&str> = hidden.iter().map(String::as_str).collect();
    let hidden = column(r#""visible":false"#, &hidden);
    let view = |of: usize| {
        let mut own = page(rows, across, LATIN, 40);
        for n in 0..of {
            own = own.replacen(
                &format!(r#""{}""#, said(n, LATIN, 40)),
                &format!(r#""{}""#, said(n + 5_000, LATIN, 40)),
                1,
            );
        }
        column("", &[&own, &hidden])
    };
    let mut host = tall(cx, rows);
    show(&mut host, &view(0));
    fill(&mut host);
    let first = first_frame(&mut host, &view(new));
    let one = cost::TEXT + LINE_COST + 40;
    let taking = TAKE_COST * prepared(&view(new)).nodes().len();
    assert!(first.again + taking + NEW_COST > DRAW_COST, "{first:?}");
    assert!(
        first.new > NEW_COST - one && first.new <= NEW_COST,
        "{first:?}"
    );
}

/// The first new thing of a frame has a whole draw where that is more than what is left: a control is
/// drawn whole or not at all.
#[gpui::test]
fn a_control_that_costs_much_comes_into_a_full_view(cx: &mut TestAppContext) {
    let texts = page(30, 10, LATIN, 40);
    let mut host = tall(cx, 43);
    show(&mut host, &column("", &[&texts]));
    fill(&mut host);
    let first = first_frame(
        &mut host,
        &column("", &[&texts, &says("go", &signs(0, 30))]),
    );
    assert!(
        first.again > VIEW_COST / 2 && first.new + first.again > DRAW_COST,
        "{first:?}"
    );
    assert!(host.exists("area-go"));
}

/// A control with more signs than a whole draw pays for comes after some frames that draw those alone.
#[gpui::test]
fn a_control_with_too_many_signs_comes_in_the_end(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    show(&mut host, &says("go", &signs(0, 100)));
    fill(&mut host);
    assert!(host.exists("area-go"));
    let count = told(&mut host).len();
    assert!((3..8).contains(&count), "{count}");
}

/// What comes after something that waits does too, though there would be enough for it.
#[gpui::test]
fn nothing_new_comes_before_what_waits(cx: &mut TestAppContext) {
    let view = [
        text("first", &signs(0, 33), ""),
        says("go", &signs(100, 20)),
        text("after", "new", ""),
    ];
    let mut host = tall(cx, 43);
    let first = first_frame(&mut host, &listed(&view));
    assert!(
        host.exists("area-first") && DRAW_COST - first.new > 1_000,
        "{first:?}"
    );
    in_each_frame(&mut host, |host| {
        assert_eq!(host.exists("area-after"), host.exists("area-go"));
    });
    assert!(host.exists("area-after"));
}

/// Nor does what is past the edge of the view, for who reads there, before all in view is there.
#[gpui::test]
fn what_is_past_the_edge_comes_last(cx: &mut TestAppContext) {
    let mut all: Vec<String> = (0..3)
        .map(|n| says(&format!("b{n}"), &signs(100 * n, 30)))
        .collect();
    all.extend((0..150).map(|n| text(&format!("n{n}"), &said(n, LATIN, 10), "")));
    let mut host = tall(cx, 43);
    host.cx().simulate_accessibility_activation();
    fill(&mut host);
    first_frame(&mut host, &listed(&all));
    let count = in_each_frame(&mut host, |host| {
        assert!(host.exists("area-n0") || !host.exists("area-n60"));
    });
    assert!(count > 3 && host.exists("area-n60"), "{count}");
}

/// A text that is at more places than in the last frame is drawn again at each, which was not counted:
/// there is as much less for what is new.
#[gpui::test]
fn one_text_at_more_places_leaves_less_for_what_is_new(cx: &mut TestAppContext) {
    let same = said(9_000, LATIN, 100);
    let same = |key: String| text(&key, &same, "");
    let mut host = tall(cx, 40);
    show(&mut host, &same("a".to_owned()));
    fill(&mut host);
    told(&mut host);
    let rows: Vec<String> = (0..40)
        .map(|n| {
            let own = [0, 1, 2].map(|at| same(format!("s{n}x{at}")));
            let new = text(&format!("t{n}"), &said(n, LATIN, 300), "");
            row("", &[&own[0], &own[1], &own[2], &new])
        })
        .collect();
    show(&mut host, &listed(&rows));
    assert!(frames(&mut host) > 1);
}

/// A key that another kind of node has now is another node.
#[gpui::test]
fn a_node_of_another_kind_is_new(cx: &mut TestAppContext) {
    let mut host = tall(cx, 4);
    show(&mut host, &column("", &[&button("n", "")]));
    fill(&mut host);
    let own = first_frame(&mut host, &column("", &[&switch("toggle", "n", "")]));
    assert!(own.new > cost::SWITCH, "{own:?}");
}

/// At another zoom each letter is another one, and nothing of the view is known.
#[gpui::test]
fn a_view_at_another_zoom_is_new(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    show(&mut host, &page(43, 1, HEBREW, 40));
    fill(&mut host);
    told(&mut host);
    host.update_appearance(|own| own.zoom = 1.25);
    let again = told(&mut host).remove(0);
    assert!(again.new > 30 * (cost::TEXT + LINE_COST + 40), "{again:?}");
    assert_eq!(again.again, 0, "{again:?}");
}

/// Where the view ends does not wait for the frames in which it fills: what is still to come counts
/// with all that is in it.
#[gpui::test]
fn the_end_of_a_view_stays_where_it_is(cx: &mut TestAppContext) {
    let buttons = |n: usize| {
        let own = [0, 1, 2, 3, 4].map(|at| button(&format!("b{n}x{at}"), ""));
        row("", &own.each_ref().map(String::as_str))
    };
    let mut all = vec![text("first", &signs(0, 60), "")];
    all.extend((0..60).map(buttons));
    let mut host = tall(cx, 60);
    first_frame(&mut host, &listed(&all));
    let mut ends = Vec::new();
    in_each_frame(&mut host, |host| {
        ends.push(rect(host, "area-not-shown").1);
    });
    let end = ends[ends.len() - 1];
    assert!(ends.len() > 2 && end > 200.0, "{ends:?}");
    // It is in a row, or in the place of the next one while that row waits.
    assert!(ends.iter().all(|own| (own - end).abs() <= 28.0), "{ends:?}");
}

/// What a person is in does not go for a frame, nor what it is in, whatever is new above it.
#[gpui::test]
fn what_has_the_focus_does_not_wait(cx: &mut TestAppContext) {
    let go = button("go", "");
    let mut host = tall(cx, 43);
    show(&mut host, &column("", &[&text("t", "x", ""), &go]));
    focus_on(&mut host, Some(node("go")));
    fill(&mut host);
    assert!(in_surface(&mut host) && !on_surface(&mut host));
    // It is in another row, which was not there.
    first_frame(
        &mut host,
        &column("", &[&of_signs(16, 40), &row("", &[&go])]),
    );
    let count = in_each_frame(&mut host, |host| assert!(host.exists("area-go")));
    assert!(count > 8, "{count}");
    assert!(in_surface(&mut host) && !on_surface(&mut host));
}

/// A `scroll` that waits gives way as it does once it is there: nothing under it goes out of view.
#[gpui::test]
fn a_scroll_that_waits_gives_way(cx: &mut TestAppContext) {
    let under = text("under", "x", "");
    let lines: Vec<String> = (0..50).map(|n| text(&format!("n{n}"), "y", "")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut host = tall(cx, 43);
    show(&mut host, &column("", &[&text("first", "x", ""), &under]));
    fill(&mut host);
    let view = [
        &text("first", &signs(0, 60), ""),
        &scroll("s", &lines),
        &under,
    ];
    first_frame(&mut host, &column("", &view.map(String::as_str)));
    assert!(!host.exists("area-s"), "it waits");
    in_each_frame(&mut host, |host| {
        let own = rect(host, "area-under");
        assert!(own.1 > 700.0 && own.1 + own.3 <= 774.5, "{own:?}");
    });
    assert!(host.exists("area-s"));
}

/// What is beside a control that waits stays about where it is to be.
#[gpui::test]
fn a_control_that_waits_has_its_width(cx: &mut TestAppContext) {
    let end = text("end", "x", "");
    let mut host = tall(cx, 43);
    let before = row("", &[&button("a", ""), &end]);
    show(&mut host, &column("", &[&text("first", "x", ""), &before]));
    fill(&mut host);
    let own = row("", &[&says("b", "abcdefghijklmnopqrst"), &end]);
    first_frame(
        &mut host,
        &column("", &[&text("first", &signs(0, 60), ""), &own]),
    );
    assert!(!host.exists("area-b"), "it waits");
    let mut places = Vec::new();
    in_each_frame(&mut host, |host| places.push(rect(host, "area-end").0));
    let last = places[places.len() - 1];
    assert!(host.exists("area-b") && last > 100.0, "{places:?}");
    assert!(
        places.iter().all(|own| (own - last).abs() < 30.0),
        "{places:?}"
    );
}

/// The area forgets its signs when they are too many, also in the middle of a text: though what a frame
/// has does not bring that one as far any more, nothing of it goes, and it goes on.
#[gpui::test]
fn a_text_goes_on_after_its_signs_were_forgotten(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    first_frame(&mut host, &text("t", &signs(0, 200), ""));
    for _ in 0..3 {
        assert!(next_frame(&mut host));
    }
    host.read(|host, _| host.surface.area.clone())
        .update(host.cx(), |area, _| area.fill.forgets_its_signs());
    let mut says = Vec::new();
    loop {
        says.push(name(&mut host, "area-t").map_or(0, |own| own.chars().count()));
        if !next_frame(&mut host) {
            break;
        }
    }
    assert!(says.is_sorted() && says[0] > 100, "{says:?}");
    assert_eq!(says.last(), Some(&200), "{says:?}");
}
