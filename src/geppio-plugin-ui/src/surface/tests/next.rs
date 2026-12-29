//! What comes while a view fills: another tree, other values, a focus, and a person who scrolls.

use std::sync::Arc;

use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::filling::{of_signs, tall};
use super::in_view::{lines, wheel};
use super::{
    Host, draws, fill, first_frame, focus_on, give, happened, in_surface, listed, name, next_frame,
    on_surface, one_frame, show, show_by, show_nothing, shown, told,
};
use crate::draw::Told;
use crate::draw::fill::{DRAW_COST, NEW_COST, PATIENCE};
use crate::prepared::Run;
use crate::testkit::{
    RUN, a_text, button, column, list, node, prepared, scroll, set, switch, text,
};
use crate::values::Values;

/// `view`, a column, with `first` before what is in it.
fn after(first: &str, view: &str) -> String {
    view.replacen(r#""children":["#, &format!(r#""children":[{first},"#), 1)
}

/// Some texts that take a while, each about a frame, and one that says which of them it is.
fn slow(which: &str) -> String {
    after(&text("which", which, ""), &of_signs(16, 40))
}

/// The same with a button.
fn slow_with_a_button(which: &str) -> String {
    after(&button("go", ""), &slow(which))
}

fn which(host: &mut ViewTest<Host>) -> Option<String> {
    let is_there = host.exists("area-which");
    is_there.then(|| name(host, "area-which")).flatten()
}

/// What comes while a view fills waits until that is there, and the latest wins: one between is never
/// drawn. After so many frames it waits no longer.
#[gpui::test]
fn the_next_tree_waits_until_a_view_is_there(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    show(&mut host, &slow("first"));
    assert!(host.read(|host, cx| host.area(cx).fill.waits()));
    show(&mut host, &text("which", "second", ""));
    assert_eq!(which(&mut host).as_deref(), Some("first"));
    show(&mut host, &text("which", "third", ""));
    assert_eq!(which(&mut host).as_deref(), Some("first"));
    let before = draws(&host);
    fill(&mut host);
    assert_eq!(which(&mut host).as_deref(), Some("third"));
    assert!(draws(&host) - before < usize::from(PATIENCE));
    host.assert_quiet();

    // One that takes longer than anybody waits: the next is there after that, and goes on below.
    let long = |which: &str| after(&text("which", which, ""), &of_signs(20, 300));
    let mut host = tall(cx, 100);
    show(&mut host, &long("first"));
    told(&mut host);
    show(&mut host, &long("second"));
    let mut waited = told(&mut host).len();
    // It goes on where the one before it was, so what is above that may have its turn later.
    while which(&mut host).as_deref() == Some("first") {
        assert!(next_frame(&mut host), "it goes on");
        let [frame] = &told(&mut host)[..] else {
            panic!("it is one frame");
        };
        assert!(frame.new > 0, "{frame:?}");
        waited += 1;
        assert!(waited <= usize::from(PATIENCE), "{waited}");
    }
    assert!(waited + 8 > usize::from(PATIENCE), "{waited}");
    // One that does not have the text which that came to is drawn from its top.
    show(&mut host, &text("which", "third", ""));
    while which(&mut host).as_deref() != Some("third") {
        told(&mut host);
        assert!(next_frame(&mut host), "it goes on");
        assert!(told(&mut host).iter().all(|frame| frame.new > 0));
    }
}

/// The fill goes on where it was also when nothing new is there any more: when the text says what
/// another does that is there already, or when it is hidden, what comes after it has its turn in the
/// same frame. A node of another kind that is there now has it itself.
#[gpui::test]
fn a_fill_goes_on_after_a_node_that_is_not_new(cx: &mut TestAppContext) {
    let count = 20;
    let view = |which: &str, at: &str, own: &str| {
        let texts = of_signs(count, 300);
        let start = texts.find(&format!(r#"{{"kind":"text","key":"{at}""#));
        let start = start.expect("the text is there");
        let end = start + texts[start..].find(r#""wrap":true}"#).expect("it ends") + 12;
        let texts = [&texts[..start], own, &texts[end..]].concat();
        after(&text("which", which, ""), &texts)
    };
    let own = |kind: usize, at: &str| match kind {
        0 => text(at, "y", r#""visible":false"#),
        1 => text(at, "first", ""),
        _ => button(at, ""),
    };
    for kind in 0..3 {
        let mut host = tall(cx, 100);
        show(
            &mut host,
            &after(&text("which", "first", ""), &of_signs(count, 300)),
        );
        // The latest wins, so in the one that comes it is the text that waits which is not new.
        let (at, first) = until_the_next(&mut host, |at| view("second", at, &own(kind, at)));
        assert!(first.new > 0, "{first:?}");
        assert_eq!(host.exists(&at), kind > 0, "{at}");
        fill(&mut host);
        host.assert_quiet();
    }
}

/// The frames until a tree that waited too long takes the place of the first one, each with another
/// tree, which is `next` of the text that waits: that text, and what the last of them did.
fn until_the_next(host: &mut ViewTest<Host>, next: impl Fn(&str) -> String) -> (String, Told) {
    for _ in 0..=PATIENCE {
        let last = told(host).pop().expect("a frame was drawn");
        let mut waits = last.begun.iter().chain(&last.empty);
        let waits = waits.next().expect("it goes on").clone();
        let tree = prepared(&next(waits.rsplit('-').next().unwrap_or_default()));
        one_frame(host, |surface, cx| surface.show(Some(tree), cx));
        if which(host).as_deref() != Some("first") {
            let first = told(host).pop().expect("the other tree was drawn");
            return (waits, first);
        }
    }
    panic!("it waits longer than anybody does");
}

/// The rows of a list come after all the rest, also where the fill goes on: what is under the list and
/// is new waits for them.
#[gpui::test]
fn a_fill_goes_on_in_the_rows_of_a_list(cx: &mut TestAppContext) {
    let signs = of_signs(10, 300);
    let view = |which: &str| {
        let own = [
            text("which", which, ""),
            list("rows", &[("r", "", &[&signs])], ""),
            text("under", which, ""),
        ];
        column("", &own.each_ref().map(String::as_str))
    };
    let mut host = tall(cx, 100);
    show(&mut host, &view("first"));
    assert!(host.exists("area-under"));
    let (at, first) = until_the_next(&mut host, |_| view("second"));
    assert!(at.starts_with("area-rows-r-t"), "{at}");
    assert!(first.new > 0 && host.exists(&at), "{first:?}");
    assert_eq!(first.empty[..2], ["area-which", "area-under"], "{first:?}");
    fill(&mut host);
    assert_eq!(name(&mut host, "area-under").as_deref(), Some("second"));
    host.assert_quiet();
}

/// So do the parts of a `scroll` that is laid flat, and the rows of a list in it come after those.
#[gpui::test]
fn a_fill_goes_on_in_a_scroll(cx: &mut TestAppContext) {
    let signs = of_signs(10, 300);
    let rows = list("rows", &[("r", "", &[&signs])], "");
    for (own, left) in [
        (&signs, &["area-which", "area-under"][..]),
        (&rows, &["area-which", "area-under", "area-below"]),
    ] {
        let view = |which: &str| {
            let hidden: Vec<String> = (0..70)
                .map(|n| text(&format!("h{n}"), "x", r#""visible":false"#))
                .collect();
            let mut inside = vec![own.as_str()];
            let below = text("below", which, "");
            inside.push(&below);
            inside.extend(hidden.iter().map(String::as_str));
            let own = [
                text("which", which, ""),
                scroll("s", &inside),
                text("under", which, ""),
            ];
            column("", &own.each_ref().map(String::as_str))
        };
        let mut host = tall(cx, 100);
        show(&mut host, &view("first"));
        assert!(host.exists("area-under"));
        let (at, first) = until_the_next(&mut host, |_| view("second"));
        assert!(!left.contains(&at.as_str()) && at != "area-below", "{at}");
        assert!(first.new > 0 && host.exists(&at), "{first:?}");
        assert_eq!(first.empty[..left.len()], *left, "{first:?}");
        fill(&mut host);
        assert_eq!(name(&mut host, "area-under").as_deref(), Some("second"));
        host.assert_quiet();
    }
}

/// Values wait the same way, with the tree that shows them.
#[gpui::test]
fn the_next_values_wait_too(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    let bound = r#"{"kind":"text","key":"now","text":{"bind":"status.text","text":"go"}}"#;
    show(&mut host, &after(bound, &of_signs(43, 40)));
    let says = |text: &str| set(&Values::default(), &[("text", a_text(text))]);
    give(&mut host, &says("one"));
    give(&mut host, &says("two"));
    assert_eq!(name(&mut host, "area-now").as_deref(), Some("Go"));
    fill(&mut host);
    assert_eq!(name(&mut host, "area-now").as_deref(), Some("two"));
    host.assert_quiet();
}

/// Nothing waits after something that the person did, until a view is there: not the answer, nor what
/// comes before it.
#[gpui::test]
fn what_answers_a_person_does_not_wait(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    // More frames than the pointer and the plugin's answers take.
    let slow = |which: &str| {
        let own = after(&text("which", which, ""), &of_signs(40, 40));
        after(&button("go", ""), &own)
    };
    show(&mut host, &slow("first"));
    host.click("area-go");
    assert!(host.read(|host, cx| host.area(cx).fill.waits()));
    assert_eq!(happened(&mut host).len(), 1);
    for next in ["second", "third"] {
        show(&mut host, &slow(next));
        assert_eq!(which(&mut host).as_deref(), Some(next));
    }
    // Once a view is there what comes is no answer, also right after an act.
    fill(&mut host);
    host.click("area-go");
    let others = |which: &str| after(&text("which", which, ""), &of_signs(43, 60));
    show(&mut host, &others("fourth"));
    show(&mut host, &text("which", "fifth", ""));
    assert_eq!(which(&mut host).as_deref(), Some("fourth"));
}

/// Nothing waits when the tree goes, nor when the plugin starts again.
#[gpui::test]
fn what_ends_a_view_does_not_wait(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    show(&mut host, &slow("first"));
    let again = Run {
        number: RUN.number + 1,
        ..RUN
    };
    show_by(&mut host, &slow("second"), again);
    assert_eq!(which(&mut host).as_deref(), Some("second"));
    show_nothing(&mut host);
    assert!(!host.exists("area-which"));
    fill(&mut host);
    host.assert_quiet();
}

/// What the area kept for a tree goes with it at once too, also when that never came to fill the view.
#[gpui::test]
fn what_was_kept_goes_with_a_view_that_fills(cx: &mut TestAppContext) {
    let own = switch("toggle", "on", "");
    let mut host = tall(cx, 43);
    show(&mut host, &column("", &[&own]));
    host.click("area-on");
    fill(&mut host);
    show(&mut host, &after(&own, &slow("first")));
    assert!(host.read(|host, cx| host.area(cx).fill.waits()));
    assert_eq!(shown(&mut host, "area-on").states, ["on"]);
    one_frame(&mut host, |surface, cx| surface.show(None, cx));
    show(&mut host, &column("", &[&own]));
    assert_eq!(shown(&mut host, "area-on").states, ["off"]);
}

/// A focus that the plugin asks for goes with the tree that it was asked for: it is not given up
/// while that waits.
#[gpui::test]
fn a_focus_waits_with_its_tree(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    show(&mut host, &slow("first"));
    show(
        &mut host,
        &column("", &[&text("t", "x", ""), &button("go", "")]),
    );
    assert!(!host.exists("area-go"), "it waits");
    focus_on(&mut host, Some(node("go")));
    fill(&mut host);
    assert!(host.exists("area-go") && !on_surface(&mut host));
    let focused = host.update(|host, window, cx| {
        let own = host.area(cx).kept.focused(window);
        own.map(|(same, _)| same.1.clone())
    });
    assert_eq!(focused, Some(node("go")));
}

/// It waits no longer than what was to come does, also when that changes nothing that shows: the focus
/// goes where it was to, and does not stay to go there with another tree.
#[gpui::test]
fn a_focus_does_not_wait_for_values_that_change_nothing(cx: &mut TestAppContext) {
    let bound = r#"{"kind":"text","key":"now","text":{"bind":"status.text","text":"go"}}"#;
    let mut host = tall(cx, 43);
    first_frame(&mut host, &after(bound, &slow_with_a_button("first")));
    for text in [a_text("one"), None] {
        let own = Arc::new(set(&Values::default(), &[("text", text)]));
        one_frame(&mut host, |surface, cx| surface.set(own, cx));
    }
    focus_on(&mut host, Some(node("go")));
    assert!(!in_surface(&mut host), "it waits");
    fill(&mut host);
    assert_eq!(name(&mut host, "area-now").as_deref(), Some("Go"));
    assert!(in_surface(&mut host) && !on_surface(&mut host));
}

/// A person who scrolls through what was never drawn does not keep the next tree out, and no step is
/// more than a frame may cost.
#[gpui::test]
fn the_next_tree_comes_while_a_person_scrolls(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    show(
        &mut host,
        &after(&text("which", "first", ""), &of_signs(400, 40)),
    );
    let next = after(&text("which", "second", ""), &listed(&lines(400)));
    let next = prepared(&next);
    let tree = Arc::downgrade(&next);
    told(&mut host);
    one_frame(&mut host, |surface, cx| surface.show(Some(next), cx));
    let mut came = None;
    for step in 0..100 {
        wheel(&mut host, -60.0);
        for own in told(&mut host) {
            let most = DRAW_COST.max(own.again + NEW_COST);
            assert!(own.new + own.again <= most, "{own:?}");
        }
        let shown = host.read(|host, cx| host.area(cx).shown.clone());
        if came.is_none() && shown.is_some_and(|own| Arc::downgrade(&own).ptr_eq(&tree)) {
            came = Some(step);
        }
    }
    assert!(
        came.is_some_and(|step| step < usize::from(PATIENCE)),
        "{came:?}"
    );
    fill(&mut host);
    host.assert_quiet();
}

/// Neither the tree that a view was before nor one that another took the place of while it waited is
/// kept.
#[gpui::test]
fn nothing_is_kept_of_what_waited(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    let mut trees = Vec::new();
    for which in ["first", "second", "third"] {
        let own = prepared(&slow(which));
        trees.push(Arc::downgrade(&own));
        one_frame(&mut host, |surface, cx| surface.show(Some(own), cx));
    }
    let kept = || -> Vec<bool> {
        let all = trees.iter();
        all.map(|own| own.strong_count() > 0).collect()
    };
    host.cx().run_until_parked();
    assert_eq!(kept(), [true, false, true]);
    fill(&mut host);
    assert_eq!(which(&mut host).as_deref(), Some("third"));
    assert_eq!(kept(), [false, false, true]);
}

/// Who reads on past the edge of the view goes on reading it while a value in view changes.
#[gpui::test]
fn what_is_past_the_edge_stays_while_a_value_changes(cx: &mut TestAppContext) {
    let bound = r#"{"kind":"text","key":"now","text":{"bind":"status.text","text":"go"}}"#;
    let mut host = tall(cx, 43);
    show(&mut host, &after(bound, &listed(&lines(200))));
    host.cx().simulate_accessibility_activation();
    fill(&mut host);
    assert!(host.exists("area-n80"), "it is past the edge");
    for moment in 0..4 {
        let own = set(&Values::default(), &[("text", a_text(&moment.to_string()))]);
        let own = Arc::new(own);
        one_frame(&mut host, |surface, cx| surface.set(own, cx));
        loop {
            assert!(host.exists("area-n80"));
            if !next_frame(&mut host) {
                break;
            }
        }
        assert_eq!(name(&mut host, "area-now"), Some(moment.to_string()));
    }
}
