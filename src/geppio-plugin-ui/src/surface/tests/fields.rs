//! A line to write in: what is typed in it, and what a tree corrects.

use geppio_plugin_api::protocol::UiHappened;
use geppio_plugin_api::view::Target;
use geppui::testing::ViewTest;
use gpui::{Role, TestAppContext};

use super::budget::once_drawn;
use super::{
    Host, data, fill, focus_on, give, heard, in_surface, name, on_surface, open, show, shown, typed,
};
use crate::draw::cost;
use crate::draw::fill::VIEW_COST;
use crate::testkit::{a_text, button, column, field, key, list, node, row, set, tabs, text};
use crate::values::Values;
use crate::words::{AGAIN_COST, IN_A_LINE, LINE_COST};

/// The node `own` in the row `row` of the list `rows`.
fn in_row(row: &str, own: &str) -> Target {
    Target::in_row(key("rows"), key(row), key(own))
}

/// What the field `name` says on screen.
fn written(host: &ViewTest<Host>, name: &str) -> Option<String> {
    host.read(|host, cx| host.area(cx).kept.written(&node(name), cx))
}

/// While an input method works on a word the area says so, and only of the field that the person is
/// in.
#[gpui::test]
fn a_word_that_is_being_composed_is_known(cx: &mut TestAppContext) {
    let mut host = open(cx, &column("", &[&field("f", ""), &field("g", "")]));
    let composes = |host: &mut ViewTest<Host>| {
        host.update(|host, window, cx| host.surface.composes(window, cx))
    };
    assert!(!composes(&mut host));
    host.click("area-f");
    host.press("a");
    assert!(!composes(&mut host));
    host.update(|host, window, cx| host.surface.compose("k", window, cx));
    assert!(composes(&mut host));
    host.click("area-g");
    assert!(!composes(&mut host));
}

/// Each change is told, and stays when the plugin answers an older one: that tree has the
/// `revision` that was applied last.
#[gpui::test]
fn what_is_typed_is_told_and_stays(cx: &mut TestAppContext) {
    let mut host = open(cx, &field("f", ""));
    assert_eq!(name(&mut host, "area-f").as_deref(), Some("Name"));
    host.click("area-f");
    host.type_text("ab");
    assert_eq!(heard(&mut host), [typed("f", "a"), typed("f", "ab")]);
    show(&mut host, &field("f", r#""value":"a""#));
    assert_eq!(written(&host, "f").as_deref(), Some("ab"));
    host.type_text("c");
    assert_eq!(heard(&mut host), [typed("f", "abc")]);
}

/// A tree that corrects what was typed, or clears the field, says so by another `revision`. The
/// plugin is not told what it did, and the person goes on writing.
#[gpui::test]
fn a_correction_is_written_in_the_field(cx: &mut TestAppContext) {
    let mut host = open(cx, &field("f", r#""value":"one""#));
    assert_eq!(written(&host, "f").as_deref(), Some("one"));
    host.click("area-f");
    host.press("end");
    host.type_text("!");
    assert_eq!(heard(&mut host), [typed("f", "one!")]);
    show(&mut host, &field("f", r#""value":"two","revision":1"#));
    assert_eq!(written(&host, "f").as_deref(), Some("two"));
    assert_eq!(heard(&mut host), []);
    host.press("end");
    host.type_text("?");
    assert_eq!(heard(&mut host), [typed("f", "two?")]);
    show(&mut host, &field("f", r#""revision":2"#));
    assert_eq!(written(&host, "f").as_deref(), Some(""));
}

/// A field is paid for by what the plugin writes in it. What the person writes shows whatever it
/// costs: it never goes from under their hands, nor when the plugin answers.
#[gpui::test]
fn what_a_person_writes_is_drawn_whatever_it_costs(cx: &mut TestAppContext) {
    const SIGN: &str = "\u{4e00}";
    let fits = (VIEW_COST - cost::FIELD - LINE_COST) / AGAIN_COST;
    let value = |count: usize| format!(r#""value":"{}","revision":1"#, SIGN.repeat(count));
    let mut host = open(cx, &field("f", &value(fits)));
    host.click("area-f");
    host.press("end");
    host.type_text(SIGN);
    host.type_text(SIGN);
    let whole = Some(SIGN.repeat(fits + 2));
    assert!(host.exists("area-f") && written(&host, "f") == whole);
    show(&mut host, &field("f", r#""revision":1"#));
    assert!(host.exists("area-f") && written(&host, "f") == whole);
    // Nor when they left it.
    focus_on(&mut host, None);
    show(&mut host, &field("f", r#""revision":1"#));
    assert!(on_surface(&mut host) && host.exists("area-f"));
    // The same from the plugin is more than a view takes.
    let given = field("g", &value(fits + 1));
    show(&mut host, &given);
    fill(&mut host);
    assert!(!host.exists("area-g") && host.exists("area-not-shown"));
}

/// The field that the person is in is drawn whole, whatever the plugin writes in it: a part of its
/// value would look like all of it. It costs what is after it nothing.
#[gpui::test]
fn the_field_that_the_person_is_in_stays_whatever_is_written_in_it(cx: &mut TestAppContext) {
    let fits = (VIEW_COST - cost::STACK - cost::FIELD - LINE_COST) / AGAIN_COST;
    let long = "\u{4e00}".repeat(fits + 9);
    let view = |more: &str| column("", &[&field("f", more), &button("after", "")]);
    let mut host = open(cx, &view(""));
    host.click("area-f");
    host.type_text("a");
    show(
        &mut host,
        &view(&format!(r#""value":"{long}","revision":1"#)),
    );
    assert_eq!(written(&host, "f").as_deref(), Some(long.as_str()));
    assert!(host.exists("area-f") && host.exists("area-after"));
    heard(&mut host);
    host.press("end");
    host.type_text("b");
    assert_eq!(heard(&mut host), [typed("f", &format!("{long}b"))]);
}

/// Nor does anything before it take its place: where texts grow, the one that the view ends in is cut,
/// what is after it is not drawn, and the field stays with its focus, in a stack and in the row of a
/// list.
#[gpui::test]
fn what_grows_before_the_field_does_not_take_it_away(cx: &mut TestAppContext) {
    const LETTERS: usize = 4_000;
    let each = once_drawn(LETTERS);
    let texts: Vec<String> = (0..=VIEW_COST / each)
        .map(|n| format!(r#"{{"kind":"text","key":"t{n}","text":{{"bind":"status.text"}}}}"#))
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let long = "x".repeat(LETTERS);
    let long = set(&Values::default(), &[("text", a_text(&long))]);
    let (own, after) = (field("f", ""), text("after", "x", ""));
    let stacked = column(
        "",
        &[
            &row("", &texts),
            &column("", &[&own, &after]),
            &after.replace("after", "last"),
        ],
    );
    let listed = |rows: &[(&str, &str, &[&str])]| column("", &[&list("rows", rows, "")]);
    let beside = [&texts[..], &[&own, &after]].concat();
    let beside = listed(&[("r", "", &beside)]);
    let above = listed(&[("a", "", &texts), ("r", "", &[&own, &after])]);
    let in_rows = ["area-rows-r-f", "area-rows-r-after"];
    for (view, target, ids) in [
        (stacked, node("f"), ["area-f", "area-after"]),
        (beside, in_row("r", "f"), in_rows),
        (above, in_row("r", "f"), in_rows),
    ] {
        let mut host = open(cx, &view);
        focus_on(&mut host, Some(target));
        host.type_text("a");
        heard(&mut host);
        assert!(ids.iter().all(|id| host.exists(id)), "{ids:?}");
        give(&mut host, &long);
        fill(&mut host);
        assert!(host.exists(ids[0]) && !host.exists(ids[1]), "{ids:?}");
        assert!(in_surface(&mut host) && !on_surface(&mut host), "{ids:?}");
        host.type_text("b");
        assert_eq!(heard(&mut host).len(), 1, "{ids:?}");
        // The text that was cut says that there is more; nothing says it again.
        let more = host.elements().into_iter();
        let more = more.filter(|own| own.id.ends_with("-not-shown"));
        assert_eq!(more.count(), 0, "{ids:?}");
    }
}

/// Only the field is free. What it is in is paid for like the rest, and past the end of the view there
/// is no more of it than the way to the field: of all the titles of a `tabs`, the open one with a sign.
/// So new titles in each tree cost a draw nothing, one `tabs` in another as deep as a tree goes: laid
/// out as a whole, in a row, and laid flat, where those in view alone are drawn.
#[gpui::test]
fn the_way_to_the_field_has_nothing_that_is_not_paid_for(cx: &mut TestAppContext) {
    const DEEP: usize = 7;
    let view = |title: &str, is_flat: bool| {
        let own = (0..DEEP).fold(field("f", ""), |inside, n| {
            let all = [("open", &[inside.as_str()][..]), ("one", &[]), ("two", &[])];
            tabs(&format!("t{n}"), "open", &all, "")
        });
        let own = ["open", "one", "two"].iter().fold(own, |own, key| {
            let label = |says: &str| format!(r#""label":{{"data":"{says}"}}"#);
            own.replace(&label(key), &label(title))
        });
        if is_flat { own } else { row("", &[&own]) }
    };
    let titles = |host: &mut ViewTest<Host>| -> Vec<f32> {
        let all = host.elements().into_iter();
        all.filter(|own| own.role == Some(Role::Tab))
            .map(|own| f32::from(own.bounds.size.width))
            .collect()
    };
    for is_flat in [false, true] {
        let mut host = open(cx, &view("x", is_flat));
        fill(&mut host);
        assert_eq!(titles(&mut host).len(), 3 * DEEP);
        focus_on(&mut host, Some(node("f")));
        for sign in ["\u{4e00}", "\u{4e01}"] {
            show(&mut host, &view(&sign.repeat(IN_A_LINE), is_flat));
            fill(&mut host);
            let left = titles(&mut host);
            let there = if is_flat { 1..DEEP } else { DEEP..DEEP + 1 };
            assert!(there.contains(&left.len()), "{is_flat}: {left:?}");
            assert!(left.iter().all(|width| *width < 60.0), "{left:?}");
            assert!(in_surface(&mut host) && !on_surface(&mut host));
            host.type_text("a");
            assert_eq!(heard(&mut host).len(), 1);
        }
    }
}

#[gpui::test]
fn enter_sends_what_the_field_holds(cx: &mut TestAppContext) {
    let mut host = open(cx, &field("f", r#""value":"x""#));
    host.click("area-f");
    host.press("enter");
    let sent = UiHappened::Submit {
        target: node("f"),
        value: data("x"),
    };
    assert_eq!(heard(&mut host), [sent]);
}

/// A field shows one line, and holds what it was given: what cannot be drawn in it is not lost
/// when the person writes beside it.
#[gpui::test]
fn a_field_gives_back_what_it_was_given(cx: &mut TestAppContext) {
    let mut host = open(cx, &field("f", r#""value":"a\nb\u202e""#));
    host.click("area-f");
    host.press("end");
    host.type_text("c");
    assert_eq!(heard(&mut host), [typed("f", "a\nb\u{202e}c")]);
}

/// A text of the contract is at most 4,096 units, so nobody types more than the plugin can be
/// told.
#[gpui::test]
fn a_field_holds_what_can_be_told(cx: &mut TestAppContext) {
    let value = format!(r#""value":"{}""#, "x".repeat(4_095));
    let mut host = open(cx, &field("f", &value));
    host.click("area-f");
    host.press("end");
    host.type_text("yz");
    let told = heard(&mut host);
    let full = format!("{}y", "x".repeat(4_095));
    assert_eq!(told, [typed("f", &full)]);
    assert_eq!(written(&host, "f").as_deref(), Some(full.as_str()));
}

#[gpui::test]
fn a_field_that_is_disabled_takes_nothing(cx: &mut TestAppContext) {
    let mut host = open(cx, &field("f", r#""value":"x","disabled":true"#));
    host.click("area-f");
    host.type_text("y");
    host.press("enter");
    assert_eq!(heard(&mut host), []);
    assert_eq!(written(&host, "f").as_deref(), Some("x"));
    assert_eq!(shown(&mut host, "area-f").states, ["disabled"]);
}

/// Two keys that differ only in what an id cannot hold get theirs by their order in the tree, so a
/// field that moves may have another one.
#[gpui::test]
fn the_ids_of_fields_follow_the_tree(cx: &mut TestAppContext) {
    let (dot, space) = (
        field("a.b", r#""value":"dot""#),
        field("a b", r#""value":"space""#),
    );
    let mut host = open(cx, &column("", &[&dot, &space]));
    show(&mut host, &column("", &[&space, &dot]));
    let first = host.bounds("area-2-a-b").top();
    assert!(first < host.bounds("area-2-a-b-2").top());
    host.click("area-2-a-b");
    host.press("end");
    host.type_text("!");
    assert_eq!(heard(&mut host), [typed("a b", "space!")]);
}
