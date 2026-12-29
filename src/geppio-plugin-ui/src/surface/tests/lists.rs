//! A list: which of its rows are drawn, how one is chosen and activated, and what goes on in them.

use std::ops::RangeInclusive;

use geppio_plugin_api::protocol::UiHappened;
use geppio_plugin_api::view::Target;
use geppui::ScrollTo;
use geppui::testing::ViewTest;
use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext};

use super::filling::tall;
use super::places::rect;
use super::{
    Host, chose, draws, fill, focus_on, give, heard, name, next_frame, one_frame, open, show,
    shown, turned,
};
use crate::act::{Did, Seen};
use crate::testkit::{
    a_flag, a_text, button, column, field, key, list, node, prepared, row, scroll, set, text,
};
use crate::values::Values;

/// The list `rows` of these rows, each with these nodes in it.
fn of(keys: &[&str], children: &[&str], more: &str) -> String {
    let rows: Vec<(&str, &str, &[&str])> = keys.iter().map(|key| (*key, "", children)).collect();
    list("rows", &rows, more)
}

/// The rows `r0` to `r<count>`, each with these nodes in it.
fn many(count: usize, children: &[&str], more: &str) -> String {
    let keys: Vec<String> = (0..count).map(|n| format!("r{n}")).collect();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    of(&keys, children, more)
}

fn activated(row: &str) -> UiHappened {
    UiHappened::Activate {
        target: Some(Target::row_of(key("rows"), key(row))),
    }
}

/// The rows that were drawn, by the number of each.
fn drawn(host: &mut ViewTest<Host>) -> Vec<usize> {
    let all = host.elements().into_iter();
    all.filter_map(|own| own.id.strip_prefix("area-rows-row-")?.parse().ok())
        .collect()
}

/// The rows that are chosen, by the number of each.
fn chosen(host: &mut ViewTest<Host>) -> Vec<usize> {
    let all = host.elements().into_iter();
    all.filter(|own| own.states.contains(&"selected"))
        .filter_map(|own| own.id.strip_prefix("area-rows-row-")?.parse().ok())
        .collect()
}

/// Scrolls the list `rows` to the row at `index`, as the wheel would.
pub(super) fn scroll_to(host: &mut ViewTest<Host>, index: usize) {
    host.update(|host, _, cx| {
        host.surface.area.update(cx, |area, cx| {
            let state = area.kept.state_of("rows").expect("it is drawn");
            state.scroll_to(index, ScrollTo::Nearest);
            cx.notify();
        });
    });
}

fn double_click(host: &mut ViewTest<Host>, id: &str) {
    let position = host.bounds(id).center();
    press(host, position, 1..=2);
    host.settle();
}

/// Presses at `position`, once for each of `counts`: the second one of a double click has 2.
fn press(host: &mut ViewTest<Host>, position: Point<Pixels>, counts: RangeInclusive<usize>) {
    for click_count in counts {
        host.cx().simulate_event(MouseDownEvent {
            position,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        host.cx().simulate_event(MouseUpEvent {
            position,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count,
        });
    }
}

/// A typed name is looked for in what the rows are called now, also when a value changed that the
/// tree does not read, for which nothing was drawn.
#[gpui::test]
fn a_typed_name_finds_a_row_after_a_value_that_does_not_show(cx: &mut TestAppContext) {
    let mut host = open(cx, &of(&["one", "two", "three"], &[], ""));
    host.click("area-rows-row-1");
    heard(&mut host);
    let before = draws(&host);
    give(
        &mut host,
        &set(&Values::default(), &[("clock", a_text("12:00"))]),
    );
    assert_eq!(draws(&host), before, "nothing shows it");
    host.type_text("t");
    assert_eq!(heard(&mut host), [chose("rows", "two")]);
}

/// The arrows, a typed name and a press choose a row, each time that it is another one; Enter and a
/// double click activate the one they are on.
#[gpui::test]
fn a_row_is_chosen_and_activated(cx: &mut TestAppContext) {
    let mut host = open(cx, &of(&["one", "two", "three"], &[], ""));
    assert!(chosen(&mut host).is_empty());
    host.click("area-rows-row-2");
    assert_eq!(heard(&mut host), [chose("rows", "two")]);
    assert_eq!(chosen(&mut host), [2]);
    host.click("area-rows-row-2");
    assert_eq!(heard(&mut host), [], "it is chosen already");
    host.press("down down");
    assert_eq!(
        heard(&mut host),
        [chose("rows", "three")],
        "and stays there"
    );
    host.press("enter");
    assert_eq!(heard(&mut host), [activated("three")]);
    host.type_text("o");
    assert_eq!(heard(&mut host), [chose("rows", "one")]);
    double_click(&mut host, "area-rows-row-3");
    assert_eq!(
        heard(&mut host),
        [chose("rows", "three"), activated("three")]
    );
}

/// A press on a control in a row, and a double one, are the control's: the row is neither chosen
/// nor activated.
#[gpui::test]
fn a_control_in_a_row_acts_alone(cx: &mut TestAppContext) {
    let mut host = open(cx, &of(&["a", "b"], &[&button("go", "")], ""));
    double_click(&mut host, "area-rows-b-go");
    let own = UiHappened::Activate {
        target: Some(Target::in_row(key("rows"), key("b"), key("go"))),
    };
    assert_eq!(heard(&mut host), [own.clone(), own]);
    assert!(chosen(&mut host).is_empty());
}

/// The same key in two rows is two controls, each with what the person did in it.
#[gpui::test]
fn each_row_has_its_own(cx: &mut TestAppContext) {
    let mark = r#"{"kind":"checkbox","key":"done","label":{"text":"go"},"value":false}"#;
    let mut host = open(cx, &of(&["a", "b"], &[mark], ""));
    host.click("area-rows-b-done");
    let UiHappened::Change { target, .. } = heard(&mut host).remove(0) else {
        panic!("it was turned");
    };
    assert_eq!(target, Target::in_row(key("rows"), key("b"), key("done")));
    assert_eq!(shown(&mut host, "area-rows-a-done").states, ["off"]);
    assert_eq!(shown(&mut host, "area-rows-b-done").states, ["on"]);
    // A press on the label is the control's too, and does not choose the row.
    host.click("area-rows-a-done-label");
    assert_eq!(heard(&mut host).len(), 1);
    assert_eq!(shown(&mut host, "area-rows-a-done").states, ["on"]);
    assert!(chosen(&mut host).is_empty());
}

/// The rows that are near what shows are drawn, and no other, whatever their number.
#[gpui::test]
fn only_the_rows_in_view_are_drawn(cx: &mut TestAppContext) {
    let line = text("t", "x", "");
    let mut host = open(cx, &many(2_000, &[&line], ""));
    // Four show, the last one in part, and the list has three more ready.
    assert_eq!(drawn(&mut host), (1..=7).collect::<Vec<_>>());
    // The same for one that is as high as its rows, in something that scrolls.
    let mut host = open(cx, &scroll("s", &[&many(2_000, &[&line], "")]));
    assert_eq!(drawn(&mut host), (1..=7).collect::<Vec<_>>());
    assert!(f32::from(host.bounds("area-rows").size.height) >= 56_000.0);
}

/// A tree that chooses a row brings it into view, once: the person may scroll away from it.
#[gpui::test]
fn a_row_that_a_tree_chooses_comes_into_view(cx: &mut TestAppContext) {
    let mut host = open(cx, &many(50, &[], ""));
    let at_r30 = many(50, &[], r#""selected":"r30","revision":1"#);
    show(&mut host, &at_r30);
    assert_eq!(chosen(&mut host), [31]);
    let own = host.bounds("area-rows-row-31");
    assert!(f32::from(own.top()) >= 0.0 && f32::from(own.bottom()) <= 100.0);
    scroll_to(&mut host, 0);
    assert!(!host.exists("area-rows-row-31"));
    show(&mut host, &at_r30);
    assert!(!host.exists("area-rows-row-31"), "nothing changed");
    assert_eq!(heard(&mut host), [], "a plugin is not told what it did");
}

/// A row that a value hides is still the one that is chosen: it is again when it shows. The keys
/// go on from where it was.
#[gpui::test]
fn a_chosen_row_that_hides_stays_chosen(cx: &mut TestAppContext) {
    let shows = r#""visible":{"bind":"status.on"}"#;
    let rows: [(&str, &str, &[&str]); 3] = [("a", "", &[]), ("b", shows, &[]), ("c", "", &[])];
    let mut host = open(cx, &list("rows", &rows, r#""selected":"b""#));
    let on = set(&Values::default(), &[("on", a_flag(true))]);
    assert!(chosen(&mut host).is_empty(), "it does not show yet");
    give(&mut host, &on);
    assert_eq!(chosen(&mut host), [2]);
    give(&mut host, &Values::default());
    assert_eq!((drawn(&mut host), chosen(&mut host)), (vec![1, 3], vec![]));
    give(&mut host, &on);
    assert_eq!(chosen(&mut host), [2]);
    assert_eq!(heard(&mut host), []);
}

/// A tree that sets the choice again and names no row leaves none chosen.
#[gpui::test]
fn a_tree_can_choose_no_row(cx: &mut TestAppContext) {
    let mut host = open(cx, &of(&["a", "b"], &[], r#""selected":"b""#));
    assert_eq!(chosen(&mut host), [2]);
    show(&mut host, &of(&["a", "b"], &[], r#""revision":1"#));
    assert!(chosen(&mut host).is_empty());
    assert_eq!(heard(&mut host), []);
}

/// What is in a row is the row's, wherever the row goes.
#[gpui::test]
fn a_row_that_moves_keeps_what_is_in_it(cx: &mut TestAppContext) {
    let own = field("f", "");
    let mut host = open(cx, &of(&["a", "b", "c"], &[&own], ""));
    host.click("area-rows-a-f");
    host.type_text("x");
    show(&mut host, &of(&["b", "a"], &[&own], ""));
    let of_row = |host: &ViewTest<Host>, row: &str| {
        let target = Target::in_row(key("rows"), key(row), key("f"));
        host.read(|host, cx| host.area(cx).kept.written(&target, cx))
    };
    assert_eq!(of_row(&host, "a").as_deref(), Some("x"));
    assert_eq!(of_row(&host, "b").as_deref(), Some(""));
    assert!(host.bounds("area-rows-a-f").top() > host.bounds("area-rows-b-f").top());
    // The keys are still in it.
    heard(&mut host);
    host.type_text("y");
    assert_eq!(heard(&mut host).len(), 1);
    assert_eq!(of_row(&host, "a").as_deref(), Some("xy"));
}

/// A value that a row shows is drawn without another tree, and so is one in its name.
#[gpui::test]
fn a_row_shows_what_is_set(cx: &mut TestAppContext) {
    let row = r#"{"kind":"listItem","key":"r","name":{"bind":"status.name","text":"go"},"children":[{"kind":"text","key":"t","text":{"bind":"status.text"}}]}"#;
    let view =
        format!(r#"{{"kind":"list","key":"rows","label":{{"text":"go"}},"children":[{row}]}}"#);
    let mut host = open(cx, &view);
    assert_eq!(name(&mut host, "area-rows-row-1").as_deref(), Some("Go"));
    let values = set(
        &Values::default(),
        &[("name", a_text("Ann")), ("text", a_text("now"))],
    );
    give(&mut host, &values);
    assert_eq!(name(&mut host, "area-rows-row-1").as_deref(), Some("Ann"));
    assert_eq!(name(&mut host, "area-rows-r-t").as_deref(), Some("now"));
}

/// A key acts on what has the focus: Space turns the switch in the row, and is not the list's.
#[gpui::test]
fn the_keys_of_a_control_in_a_row_are_its_own(cx: &mut TestAppContext) {
    let own = r#"{"kind":"toggle","key":"on","label":{"text":"go"},"value":false}"#;
    let view = column("", &[own, &of(&["a", "b"], &[own], "")]);
    let mut host = open(cx, &view);
    focus_on(&mut host, Some(node("on")));
    host.press("space");
    assert_eq!(heard(&mut host), [turned("on", true)]);
    let target = Target::in_row(key("rows"), key("b"), key("on"));
    focus_on(&mut host, Some(target.clone()));
    host.press("space down");
    let told = heard(&mut host);
    assert!(
        matches!(&told[..], [UiHappened::Change { target: own, .. }] if *own == target),
        "{told:?}"
    );
    assert!(chosen(&mut host).is_empty());
}

/// The requests that wait for an answer, each under the key of who asked, with `rm-all` chosen.
fn approvals(keys: &[&str]) -> String {
    of(keys, &[&text("what", "x", "")], r#""selected":"rm-all""#)
}

/// An approval that is gone was answered, or taken back. The one that comes to its place is another
/// one, which the person did not choose, so Enter does not activate it: it chooses it, and the
/// person sees what they are about to do.
#[gpui::test]
fn enter_never_activates_a_row_that_came_to_the_place_of_the_chosen_one(cx: &mut TestAppContext) {
    let mut host = open(cx, &approvals(&["read-file", "rm-all", "push"]));
    focus_on(&mut host, Some(node("rows")));
    host.press("enter");
    assert_eq!(heard(&mut host), [activated("rm-all")]);
    show(&mut host, &of(&["read-file", "push"], &[], ""));
    assert!(chosen(&mut host).is_empty());
    host.press("enter");
    assert_eq!(heard(&mut host), [chose("rows", "push")]);
    host.press("enter");
    assert_eq!(heard(&mut host), [activated("push")]);
}

/// The same when a value hides it: it is still the one that is chosen, and nobody sees it.
#[gpui::test]
fn enter_never_activates_for_a_chosen_row_that_hides(cx: &mut TestAppContext) {
    let shows = r#""visible":{"bind":"status.on"}"#;
    let rows: [(&str, &str, &[&str]); 2] = [("rm-all", shows, &[]), ("push", "", &[])];
    let mut host = open(cx, &list("rows", &rows, r#""selected":"rm-all""#));
    let on = set(&Values::default(), &[("on", a_flag(true))]);
    give(&mut host, &on);
    focus_on(&mut host, Some(node("rows")));
    give(&mut host, &Values::default());
    host.press("enter");
    assert_eq!(heard(&mut host), [chose("rows", "push")]);
}

/// A double click whose second press falls on another row, since one above it went between the two,
/// activates neither.
#[gpui::test]
fn a_double_click_is_on_one_row(cx: &mut TestAppContext) {
    let mut host = open(cx, &of(&["read-file", "rm-all", "push"], &[], ""));
    let at = host.bounds("area-rows-row-2").center();
    press(&mut host, at, 1..=1);
    host.settle();
    assert_eq!(heard(&mut host), [chose("rows", "rm-all")]);
    show(&mut host, &of(&["rm-all", "push"], &[], ""));
    press(&mut host, at, 2..=2);
    host.settle();
    let told = heard(&mut host);
    assert!(!told.contains(&activated("push")), "{told:?}");
    assert!(!told.contains(&activated("rm-all")), "{told:?}");
}

/// The area tells by itself no activation of a row but of the one that is chosen, by its key.
#[gpui::test]
fn only_the_row_that_is_chosen_is_activated(cx: &mut TestAppContext) {
    let mut host = open(cx, &approvals(&["read-file", "rm-all"]));
    let activate = |host: &mut ViewTest<Host>, number: u64| {
        host.update(|host, _, cx| {
            host.surface.area.update(cx, |area, cx| {
                let list = area.shown.as_ref().and_then(|tree| tree.root().same());
                let list = list.expect("it is a list").clone();
                let seen = Seen {
                    kind: list.0,
                    revision: Some(0),
                    run: 1,
                };
                area.did(&list, seen, Did::Activated(number), cx);
            });
        });
        heard(host)
    };
    assert_eq!(activate(&mut host, 1), []);
    assert_eq!(activate(&mut host, 2), [activated("rm-all")]);
    assert_eq!(activate(&mut host, 3), [], "no row has this number");
}

/// Draws the first frame alone in which the row at `index` is the first one in view.
fn comes_to(host: &mut ViewTest<Host>, index: usize) {
    one_frame(host, |surface, cx| {
        surface.area.update(cx, |area, cx| {
            let state = area.kept.state_of("rows").expect("it is drawn");
            state.scroll_to(index, ScrollTo::Top);
            cx.notify();
        });
    });
}

/// A row that waits for its turn has the room that what is in it is taken to need, and one that was
/// drawn before the height that it had: nothing under it goes up and down as it comes and goes.
#[gpui::test]
fn a_row_that_waits_keeps_its_place(cx: &mut TestAppContext) {
    // A few of these are a frame. The signs are taken to be wider than the letters of a test are, so
    // there are fewer lines than one knows before they are laid out. No two are the same text, which
    // would be there at once.
    let (word, signs) = ("a".repeat(50), "\u{4e00}".repeat(110));
    let own = |n: usize| {
        text(
            "t",
            &format!("{n:02} {word} {signs} {word}"),
            r#""wrap":true"#,
        )
    };
    let texts: Vec<String> = (0..60).map(own).collect();
    let keys: Vec<String> = (0..60).map(|n| format!("r{n}")).collect();
    let inside: Vec<[&str; 1]> = texts.iter().map(|own| [own.as_str()]).collect();
    let rows = std::iter::zip(&keys, &inside).map(|(key, own)| (key.as_str(), "", &own[..]));
    let next = prepared(&list("rows", &rows.collect::<Vec<_>>(), ""));
    let mut host = tall(cx, 43);
    let (row, inside) = ("area-rows-row-9", "area-rows-r8-t");
    // While it waits, and once it is there.
    let heights = |host: &mut ViewTest<Host>| {
        let (mut waits, mut is_there) = (Vec::new(), Vec::new());
        loop {
            if host.exists(row) {
                let height = rect(host, row).3;
                if host.exists(inside) {
                    is_there.push(height);
                } else {
                    waits.push(height);
                }
            }
            if !next_frame(host) {
                return (waits, is_there);
            }
        }
    };
    one_frame(&mut host, |surface, cx| surface.show(Some(next), cx));
    let (taken, had) = heights(&mut host);
    assert!(!taken.is_empty() && !had.is_empty(), "{taken:?}, {had:?}");
    let (taken, had) = (taken[taken.len() - 1], had[0]);
    assert!(
        taken > 28.0 && (taken - had).abs() < 40.0 && taken != had,
        "{taken}, {had}"
    );
    scroll_to(&mut host, 59);
    fill(&mut host);
    assert!(!host.exists(row));
    comes_to(&mut host, 0);
    let (waits, is_there) = heights(&mut host);
    assert!(!waits.is_empty() && !is_there.is_empty(), "{waits:?}");
    assert!(
        waits.iter().chain(&is_there).all(|own| *own == had),
        "{waits:?}, {is_there:?}, {had}"
    );
}

/// A row that the view ended in was never there whole, so nothing is known of how high it is.
#[gpui::test]
fn a_row_that_the_view_ends_in_tells_no_height(cx: &mut TestAppContext) {
    let line = |n: usize| {
        let own = (0..30).map(|at| text(&format!("t{n}x{at}"), &format!("{n}x{at}"), ""));
        let own: Vec<String> = own.collect();
        row("", &own.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let inside = |n: usize| {
        let lines = [line(3 * n), line(3 * n + 1), line(3 * n + 2)];
        column("", &lines.each_ref().map(String::as_str))
    };
    let inside: Vec<String> = (0..40).map(inside).collect();
    let keys: Vec<String> = (0..40).map(|n| format!("r{n}")).collect();
    let inside: Vec<[&str; 1]> = inside.iter().map(|own| [own.as_str()]).collect();
    let rows = std::iter::zip(&keys, &inside).map(|(key, own)| (key.as_str(), "", &own[..]));
    let mut host = tall(cx, 43);
    show(&mut host, &list("rows", &rows.collect::<Vec<_>>(), ""));
    fill(&mut host);
    let height =
        |host: &mut ViewTest<Host>, n: usize| rect(host, &format!("area-rows-row-{}", n + 1)).3;
    let whole = height(&mut host, 0);
    let end = (1..12).find(|n| height(&mut host, *n) < whole);
    let end = end.expect("the view ends in view");
    assert!(end > 4 && whole > 56.0, "{end}, {whole}");
    scroll_to(&mut host, 39);
    fill(&mut host);
    // Both wait, and nobody ever saw the next one.
    comes_to(&mut host, end - 3);
    assert!(!host.exists(&format!("area-rows-r{end}-t{}x0", 3 * end)));
    let both = [end, end + 1].map(|n| height(&mut host, n));
    assert!(both[0] == both[1] && both[0] > 56.0, "{both:?}, {whole}");
}
