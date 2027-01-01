//! `copyButton`: when a person can copy the whole of a text, what goes to the clipboard, and what says that
//! it did.

use std::collections::HashSet;
use std::sync::{Arc, Weak};
use std::time::Duration;

use geppio_plugin_api::limits::{AREA_BLOCKS, UI_TEXT_UNITS};
use geppio_plugin_api::protocol::SourceValue;
use geppio_plugin_api::view::kind::Kind;
use geppui::testing::ViewTest;
use gpui::{
    App, ClipboardItem, InputEvent, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    Point, Role, TestAppContext, Window,
};

use super::focus::in_row;
use super::in_view::{before_lines, focused, is_in_view, lines, signs, wheel};
use super::in_view_paid::buttons;
use super::written::{wide, with};
use super::{
    AREA, Host, Lock, PLUGIN, Surface, a_text, application, draws, fill, focus_on, give, heard,
    name, node, on_surface, open, set, show, shown,
};
use crate::testkit::{a_flag, button, column, copy_button, list, of_field, rich, row, tabs};
use crate::values::Values;
use crate::written::MOST;

/// On while the plugin says so.
const WHEN: &str = r#"{"bind":"status.on"}"#;

/// The text of the field `a` with these fields more, the button that copies it, and then so many lines.
fn answer(more: &str, after: usize) -> String {
    let said = of_field("richText", "t", "a", more);
    before_lines(&[&said, &copy_button("copy", "t")], after)
}

/// Whether a person can press the button `id`.
fn is_on(host: &mut ViewTest<Host>, id: &str) -> bool {
    !shown(host, id).states.contains(&"disabled")
}

/// The id of the button that is there for `id` now.
fn button_of(host: &mut ViewTest<Host>, id: &str) -> String {
    let begins = format!("{id}-whole-");
    let mut all = host.elements().into_iter();
    let own = all.find(|own| own.id.starts_with(&begins));
    own.expect("it is there").id.to_string()
}

/// What is on the clipboard.
fn copied(host: &mut ViewTest<Host>) -> Option<String> {
    let own = host.cx().read_from_clipboard();
    own.and_then(|own| own.text())
}

/// The two halves of a press.
fn press_of(position: Point<Pixels>) -> (MouseDownEvent, MouseUpEvent) {
    let (button, modifiers) = (MouseButton::Left, Modifiers::none());
    let down = MouseDownEvent {
        button,
        position,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    let up = MouseUpEvent {
        button,
        position,
        modifiers,
        click_count: 1,
    };
    (down, up)
}

/// A press at once, with no draw between what was done before it in the same turn and it.
fn press_at(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let (down, up) = press_of(position);
    window.dispatch_event(down.to_platform_input(), cx);
    window.dispatch_event(up.to_platform_input(), cx);
}

/// What goes to the clipboard is the text as it was written, with its signs and with the marks that it
/// shows, and with no line break at its end. The plugin hears of nothing.
#[gpui::test]
fn the_whole_text_is_copied_as_it_was_written(cx: &mut TestAppContext) {
    for (nth, after) in [0, 100].into_iter().enumerate() {
        let said = format!("# Title {nth}\n\nSome *words*\u{202e}.\n\n```\nx\n```\n\n");
        let (mut host, ..) = with(cx, &answer("", after), &[("a", &said)]);
        let own = shown(&mut host, "area-copy-whole-1");
        assert_eq!(own.role, Some(Role::Button));
        assert_eq!(own.name.as_deref(), Some("a copyButton"));
        assert!(is_on(&mut host, "area-copy-whole-1"));
        host.click("area-copy-whole-1");
        let whole = format!("# Title {nth}\n\nSome *words*\u{fffd}.\n\n```\nx\n```");
        assert_eq!(copied(&mut host), Some(whole));
        assert_eq!(heard(&mut host), []);
    }
}

/// Nobody copies what they cannot see all of: a text that still grows, that is hidden or that is in
/// something hidden. The button is there and is on as soon as that is over.
#[gpui::test]
fn it_is_off_while_the_text_grows_or_is_hidden(cx: &mut TestAppContext) {
    let of = |more: String| of_field("richText", "t", "a", &more);
    let visible = format!(r#""visible":{WHEN}"#);
    let cases = [
        ("it grows", of(format!(r#""growing":{WHEN}"#)), true),
        ("it is hidden", of(visible.clone()), false),
        ("around it", column(&visible, &[&of(String::new())]), false),
    ];
    for (why, said, off) in cases {
        for after in [0, 100] {
            let view = before_lines(&[&said, &copy_button("copy", "t")], after);
            let (mut host, mut sets, tree) = with(cx, &view, &[("a", "x")]);
            for (flag, on) in [(off, false), (!off, true)] {
                let values = sets.set(&tree, &[("on", a_flag(flag))]);
                give(&mut host, &values);
                fill(&mut host);
                assert_eq!(is_on(&mut host, "area-copy-whole-1"), on, "{why}, {after}");
                if !on {
                    host.click("area-copy-whole-1");
                    assert_eq!(copied(&mut host), None, "{why}, {after}");
                }
            }
        }
    }
}

/// A text in a tab that is not the open one is as hidden as any other.
#[gpui::test]
fn it_is_off_for_a_text_in_a_closed_tab(cx: &mut TestAppContext) {
    let said = rich("t", "x", "");
    let own = tabs("tabs", "one", &[("one", &[]), ("two", &[&said])], "");
    for after in [0, 100] {
        let mut host = wide(cx, &before_lines(&[&own, &copy_button("copy", "t")], after));
        assert!(!is_on(&mut host, "area-copy-whole-1"), "{after}");
        host.click("area-tabs-tab-2");
        assert!(is_on(&mut host, "area-copy-whole-1"), "{after}");
        host.click("area-tabs-tab-1");
        assert!(!is_on(&mut host, "area-copy-whole-1"), "{after}");
    }
}

/// There is nothing to copy without words, nor before all of a text was read: what shows of it then is
/// what was read before. That alone draws nothing, and the button is off from the next draw on.
#[gpui::test]
fn it_is_off_until_there_are_words_and_all_of_them_were_read(cx: &mut TestAppContext) {
    let (mut host, mut sets, tree) = with(cx, &answer("", 0), &[]);
    for said in [None, a_text(""), a_text(" \n")] {
        let values = sets.set(&tree, &[("a", said)]);
        give(&mut host, &values);
        assert!(!is_on(&mut host, "area-copy-whole-1"));
    }
    let read = sets.set(&tree, &[("a", a_text("Some words"))]);
    give(&mut host, &read);
    assert!(is_on(&mut host, "area-copy-whole-1"));
    let more = [("a", a_text("Some words and more"))];
    give(&mut host, &set(&read, &more));
    assert_eq!(
        name(&mut host, "area-t-text-0").as_deref(),
        Some("Some words")
    );
    host.update(|host, _, cx| host.surface.area.update(cx, |_, cx| cx.notify()));
    assert!(!is_on(&mut host, "area-copy-whole-1"));
    host.click("area-copy-whole-1");
    assert_eq!(copied(&mut host), None);
    give(&mut host, &sets.set(&tree, &more));
    assert!(is_on(&mut host, "area-copy-whole-2"));
    give(&mut host, &Values::default());
    assert!(!is_on(&mut host, "area-copy-whole-1"));
}

/// It says that it copies the whole text, so it is off for one that is not shown to its end: because the
/// area has no room for the rest, or because it is longer than what is read of one.
#[gpui::test]
fn it_is_off_for_a_text_that_is_cut(cx: &mut TestAppContext) {
    let blocks = |count: usize| "a\n\n".repeat(count);
    let two = [
        copy_button("copy", "t"),
        copy_button("other", "u"),
        of_field("richText", "t", "a", ""),
        of_field("richText", "u", "b", ""),
    ];
    let two: Vec<&str> = two.iter().map(String::as_str).collect();
    let (few, rest) = (blocks(10), AREA_BLOCKS - 10);
    let (mut host, mut sets, tree) =
        with(cx, &column("", &two), &[("a", &few), ("b", &blocks(rest))]);
    let both = |host: &mut ViewTest<Host>| {
        ["area-copy-whole-1", "area-other-whole-1"].map(|id| is_on(host, id))
    };
    assert_eq!(both(&mut host), [true, true]);
    for (a, b, on) in [
        (10, rest + 1, [true, false]),
        (AREA_BLOCKS + 1, 1, [false, false]),
        (10, rest, [true, true]),
    ] {
        let values = sets.set(
            &tree,
            &[("a", a_text(&blocks(a))), ("b", a_text(&blocks(b)))],
        );
        give(&mut host, &values);
        fill(&mut host);
        assert_eq!(both(&mut host), on, "{a}, {b}");
    }
}

/// In a row of a list, or beside others in an area that is not laid flat, a text is drawn from its
/// first block on, and no scrolling goes past where the view ends. A text that a person cannot come
/// to the end of is not copied, and neither is one that stands after it.
#[gpui::test]
fn it_is_off_for_a_text_that_the_view_ends_in(cx: &mut TestAppContext) {
    let (said, copy) = (of_field("richText", "t", "a", ""), copy_button("copy", "t"));
    let rows = list("rows", &[("r", "", &[])], "");
    let (before, after) = (of_field("richText", "u", "b", ""), column("", &[&said]));
    let (short, long) = ("a\n\n".repeat(10), "a\n\n".repeat(400));
    for (view, id, field) in [
        (
            list("rows", &[("r", "", &[&column("", &[&copy, &said])])], ""),
            "area-rows-r-copy",
            "a",
        ),
        (
            column("", &[&row(r#""align":"start""#, &[&copy, &said]), &rows]),
            "area-copy",
            "a",
        ),
        (
            column("", &[&copy, &before, &after, &rows]),
            "area-copy",
            "b",
        ),
    ] {
        let (mut host, mut sets, tree) = with(cx, &view, &[("a", &short), ("b", &short)]);
        for (says, on) in [(&long, false), (&short, true), (&long, false)] {
            let values = sets.set(&tree, &[(field, a_text(says))]);
            give(&mut host, &values);
            fill(&mut host);
            assert_eq!(signs(&mut host), usize::from(!on), "{id}, {field}");
            let button = button_of(&mut host, id);
            assert_eq!(is_on(&mut host, &button), on, "{id}, {field}");
            host.update(|_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
            });
            host.click(&button);
            let now = if on { short.trim_end() } else { "before" };
            assert_eq!(copied(&mut host).as_deref(), Some(now), "{id}, {field}");
        }
        host.advance(Duration::from_secs(3));
        host.assert_quiet();
    }
    // Where the same text is laid flat each block of it comes into view by scrolling, so the button
    // is on before anybody did, and Tab stops at it.
    let view = column("", &[&copy, &row("", &[&said]), &rows]);
    let (mut host, _, _) = with(cx, &view, &[("a", &long)]);
    assert!(!is_on(&mut host, "area-copy-whole-1"));
    let (go, between) = (button("go", ""), lines(100));
    let mut flat = vec![&*go, &*copy];
    flat.extend(between.iter().map(String::as_str));
    flat.push(&said);
    show(&mut host, &column("", &flat));
    fill(&mut host);
    assert!(host.exists("area-n0") && !host.exists("area-n99"));
    let button = button_of(&mut host, "area-copy");
    assert!(is_on(&mut host, &button));
    host.click("area-go");
    host.press("tab");
    assert_eq!(focused(&mut host).map(|(own, _)| own), Some(node("copy")));
    // That a text ends there asks for another draw once, and only for a button that copies it.
    let ends = [vec![&*copy, &*said], vec![&*said]].map(|inside| {
        let view = list("rows", &[("r", "", &inside[..])], "");
        let (mut host, mut sets, tree) = with(cx, &view, &[("a", &short)]);
        give(&mut host, &sets.set(&tree, &[("a", a_text(&long))]));
        fill(&mut host);
        host.read(|host, cx| host.area(cx).ends)
    });
    assert_eq!(ends, [1, 0]);
}

/// The button has the keyboard, and a person scrolls it away with its text: what is not drawn of
/// that out of view says nothing of where the view ends.
#[gpui::test]
fn it_keeps_the_keyboard_out_of_view(cx: &mut TestAppContext) {
    let (said, copy) = (rich("t", "x", ""), copy_button("copy", "t"));
    let mut all = vec![row("", &[&copy, &said])];
    all.extend(lines(20));
    all.extend((0..20).map(|n| buttons(&format!("b{n}"), 40)));
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut host = open(cx, &column("", &all));
    host.click("area-copy-whole-1");
    wheel(&mut host, -700.0);
    fill(&mut host);
    assert_eq!(
        signs(&mut host),
        1,
        "nothing is left for what is out of view"
    );
    assert!(!is_in_view(&mut host, "area-copy-whole-1"));
    assert!(is_on(&mut host, "area-copy-whole-1"));
    assert_eq!(focused(&mut host).map(|(own, _)| own), Some(node("copy")));
    host.advance(Duration::from_secs(3));
    host.assert_quiet();
}

/// What a button copied is held so that another text is known from it. Of buttons that do not show
/// that has an end: the text is forgotten then, and whatever the button copies next is another one.
#[gpui::test]
fn buttons_hold_no_more_texts_than_there_is_room_for(cx: &mut TestAppContext) {
    const COUNT: usize = 14;
    let size = UI_TEXT_UNITS * '\u{4e00}'.len_utf8();
    let pairs: Vec<String> = (0..COUNT)
        .map(|n| {
            let said = of_field("richText", &format!("t{n}"), &format!("a{n}"), "");
            let when = format!(r#""visible":{{"bind":"status.on{n}"}}"#);
            column(
                &when,
                &[&copy_button(&format!("c{n}"), &format!("t{n}")), &said],
            )
        })
        .collect();
    let pairs: Vec<&str> = pairs.iter().map(String::as_str).collect();
    let (mut host, mut sets, tree) = with(cx, &column("", &pairs), &[]);
    let names: Vec<[String; 2]> = (0..COUNT)
        .map(|n| [format!("on{n}"), format!("a{n}")])
        .collect();
    let mut held: Vec<Weak<str>> = Vec::new();
    let mut is_shown: Option<usize> = None;
    // The first one shows again at the end, and then the one that was before it.
    for (n, is_another) in (0..COUNT)
        .map(|n| (n, false))
        .chain([(0, true), (COUNT - 1, false)])
    {
        let text = a_text(&"\u{4e00}".repeat(UI_TEXT_UNITS));
        if let Some(SourceValue::Text(own)) = &text {
            held.push(Arc::downgrade(own.raw()));
        }
        let mut fields = vec![(&*names[n][0], a_flag(true)), (&*names[n][1], text)];
        if let Some(last) = is_shown.replace(n) {
            fields.extend([(&*names[last][0], a_flag(false)), (&*names[last][1], None)]);
        }
        let values = sets.set(&tree, &fields);
        give(&mut host, &values);
        fill(&mut host);
        let nth = if is_another { 2 } else { 1 };
        assert!(is_on(&mut host, &format!("area-c{n}-whole-{nth}")), "{n}");
        drop((fields, values));
        host.cx().run_until_parked();
        let count = held.iter().filter(|own| own.strong_count() > 0).count();
        assert!(count * size <= MOST + 2 * size, "{count} after {n}");
    }
}

/// Two keys may differ only in what an id cannot say. Each of their buttons has an id of its own,
/// for each text that it copies, and none has that of a node.
#[gpui::test]
fn no_two_buttons_have_one_id(cx: &mut TestAppContext) {
    let all = [
        copy_button("copy", "t"),
        copy_button("Copy", "t"),
        button("copy-2", ""),
        button("copy-whole-1", ""),
        of_field("richText", "t", "a", ""),
    ];
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let (mut host, mut sets, tree) = with(cx, &column("", &all), &[("a", "one")]);
    for (nth, says) in [(1, "one"), (2, "two"), (3, "three")] {
        give(&mut host, &sets.set(&tree, &[("a", a_text(says))]));
        fill(&mut host);
        let ids: Vec<String> = host
            .elements()
            .iter()
            .map(|own| own.id.to_string())
            .collect();
        for id in ["area-copy", "area-copy-2"] {
            let own = format!("{id}-whole-{nth}");
            assert_eq!(
                ids.iter().filter(|other| **other == own).count(),
                1,
                "{own}"
            );
            assert!(!ids.iter().any(|other| other == id), "{id} is the node's");
        }
        let count = ids.len();
        assert_eq!(ids.into_iter().collect::<HashSet<_>>().len(), count);
    }
}

/// What a person copies is what they saw: a text that comes between the last draw and the press is not
/// it. Nor is a press lost when the area closes right after it.
#[gpui::test]
fn what_is_copied_is_what_was_drawn(cx: &mut TestAppContext) {
    let (mut host, mut sets, tree) = with(cx, &answer("", 0), &[("a", "seen")]);
    let next = Arc::new(sets.set(&tree, &[("a", a_text("another"))]));
    let at = host.bounds("area-copy-whole-1").center();
    host.update(|host, window, cx| {
        host.surface.set(next, cx);
        press_at(at, window, cx);
    });
    assert_eq!(copied(&mut host).as_deref(), Some("seen"));
    host.update(|host, window, cx| {
        press_at(at, window, cx);
        host.surface = Surface::new(AREA, PLUGIN, application(), |_, _| {}, cx);
        cx.notify();
    });
    assert!(!host.exists("area-copy-whole-2"));
    assert_eq!(copied(&mut host).as_deref(), Some("another"));
}

/// Nor is it lost when the plugin ends right after it. When that is there again the button says so
/// for a press of its own, for as long as after any other.
#[gpui::test(iterations = 10)]
fn a_press_is_carried_out_though_the_plugin_ends(cx: &mut TestAppContext) {
    let view = answer("", 0);
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", "one")]);
    let at = host.bounds("area-copy-whole-1").center();
    host.update(|host, window, cx| {
        press_at(at, window, cx);
        host.surface.show(None, cx);
    });
    assert_eq!(copied(&mut host).as_deref(), Some("one"));
    give(&mut host, &sets.set(&tree, &[("a", a_text("two"))]));
    show(&mut host, &view);
    fill(&mut host);
    assert!(!host.exists("area-copy-said"));
    host.advance(Duration::from_millis(1_500));
    host.click("area-copy-whole-1");
    assert_eq!(copied(&mut host).as_deref(), Some("two"));
    host.advance(Duration::from_millis(1_500));
    assert!(host.exists("area-copy-said"));
    host.advance(Duration::from_millis(600));
    assert!(!host.exists("area-copy-said"));
}

/// Another text is there before the press is carried out: nothing says that this one was copied.
/// Nor is it said of one that goes on.
#[gpui::test(iterations = 10)]
fn it_says_nothing_of_another_text(cx: &mut TestAppContext) {
    let (mut host, mut sets, tree) = with(cx, &answer("", 0), &[("a", "one")]);
    let next = Arc::new(sets.set(&tree, &[("a", a_text("two"))]));
    let at = host.bounds("area-copy-whole-1").center();
    host.update(|host, window, cx| {
        press_at(at, window, cx);
        host.surface.set(next, cx);
    });
    assert!(host.exists("area-copy-whole-2"));
    assert_eq!(copied(&mut host).as_deref(), Some("one"));
    assert!(!host.exists("area-copy-said"));
    let view = answer(&format!(r#""growing":{WHEN}"#), 0);
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", "one")]);
    host.click("area-copy-whole-1");
    assert!(host.exists("area-copy-said"));
    give(&mut host, &sets.set(&tree, &[("on", a_flag(true))]));
    assert!(host.exists("area-copy-whole-1") && !host.exists("area-copy-said"));
}

/// A person came to the button for one text, by the keyboard or with the pointer down, and another text
/// takes its place, or more of it comes: neither copies what they did not see.
#[gpui::test]
fn it_is_another_button_for_another_text(cx: &mut TestAppContext) {
    for after in [0, 100] {
        let (mut host, mut sets, tree) = with(cx, &answer("", after), &[("a", "one")]);
        host.click("area-copy-whole-1");
        let more = sets.set(&tree, &[("a", a_text("one and more"))]);
        give(&mut host, &more);
        fill(&mut host);
        assert!(on_surface(&mut host), "{after}");
        assert!(!host.exists("area-copy-said"), "it did not copy this one");
        host.press("enter");
        assert_eq!(copied(&mut host).as_deref(), Some("one"));
        host.click("area-copy-whole-2");
        assert_eq!(copied(&mut host).as_deref(), Some("one and more"));
        // The same text in another value leaves it as it is.
        give(
            &mut host,
            &sets.set(&tree, &[("a", a_text("one and more"))]),
        );
        fill(&mut host);
        assert_eq!(focused(&mut host).map(|(own, _)| own), Some(node("copy")));
        let next = sets.set(&tree, &[("a", a_text("two"))]);
        give(&mut host, &next);
        fill(&mut host);
        assert!(on_surface(&mut host), "{after}");
        host.press("enter");
        assert_eq!(copied(&mut host).as_deref(), Some("one and more"));
        let at = host.bounds("area-copy-whole-3").center();
        let (down, up) = press_of(at);
        host.update(|_, window, cx| {
            window.dispatch_event(down.to_platform_input(), cx);
        });
        give(&mut host, &sets.set(&tree, &[("a", a_text("three"))]));
        fill(&mut host);
        host.update(|_, window, cx| {
            window.dispatch_event(up.to_platform_input(), cx);
        });
        assert_eq!(copied(&mut host).as_deref(), Some("one and more"));
        host.click("area-copy-whole-4");
        assert_eq!(copied(&mut host).as_deref(), Some("three"));
    }
}

/// In a row another button leaves the focus to the list.
#[gpui::test]
fn another_button_in_a_row_does_not_have_the_focus(cx: &mut TestAppContext) {
    let copy = copy_button("copy", "t");
    let says = |text: &str| {
        let said = rich("t", text, "");
        list("rows", &[("a", "", &[said.as_str(), copy.as_str()])], "")
    };
    let mut host = wide(cx, &says("one"));
    let has_it = |host: &mut ViewTest<Host>| focused(host).map(|(own, _)| own);
    host.click("area-rows-a-copy-whole-1");
    assert_eq!(has_it(&mut host), Some(in_row("a", "copy")));
    show(&mut host, &says("two"));
    fill(&mut host);
    assert_eq!(has_it(&mut host), Some(node("rows")));
    host.press("enter");
    assert_eq!(copied(&mut host).as_deref(), Some("one"));
}

/// In a list each row has its own text. Of two presses before the first was carried out the last one
/// counts, and it alone says so, whichever of the two texts is ready first.
#[gpui::test(iterations = 10)]
fn the_last_press_counts(cx: &mut TestAppContext) {
    let rows = ["a", "b"].map(|own| (own, rich("t", own, "")));
    let copy = copy_button("copy", "t");
    let inside = rows
        .each_ref()
        .map(|(_, said)| [said.as_str(), copy.as_str()]);
    let rows: Vec<(&str, &str, &[&str])> = rows
        .iter()
        .zip(&inside)
        .map(|((key, _), inside)| (*key, "", &inside[..]))
        .collect();
    let mut host = wide(cx, &list("rows", &rows, ""));
    for order in [["a", "b"], ["b", "a"]] {
        let [first, last] = order;
        let at = order.map(|own| {
            host.bounds(&format!("area-rows-{own}-copy-whole-1"))
                .center()
        });
        host.update(|_, window, cx| {
            for at in at {
                press_at(at, window, cx);
            }
        });
        assert_eq!(copied(&mut host).as_deref(), Some(last));
        assert!(host.exists(&format!("area-rows-{last}-copy-said")));
        assert!(!host.exists(&format!("area-rows-{first}-copy-said")));
    }
    // The one that does not count draws nothing either.
    host.advance(Duration::from_secs(3));
    let before = draws(&host);
    let area = host.read(|host, _| host.surface.area.clone());
    host.cx().update(|_, cx| {
        area.update(cx, |area, cx| {
            for own in ["a", "b"] {
                let same = Arc::new((Kind::CopyButton, in_row(own, "copy")));
                area.copies(&same, own.into(), cx);
            }
        });
    });
    host.cx().run_until_parked();
    assert!(host.exists("area-rows-b-copy-said"));
    assert_eq!(draws(&host) - before, 1);
}

/// It says that it copied for two seconds after the last press, or until it goes, and then asks for
/// nothing.
#[gpui::test]
fn it_says_that_it_copied(cx: &mut TestAppContext) {
    let (said, view) = ("area-copy-said", answer("", 0));
    let (mut host, ..) = with(cx, &view, &[("a", "x")]);
    let after = |host: &mut ViewTest<Host>, millis: u64| {
        host.advance(Duration::from_millis(millis));
        host.exists(said)
    };
    assert!(!host.exists(said));
    host.click("area-copy-whole-1");
    let own = shown(&mut host, said);
    assert_eq!(own.role, Some(Role::Status));
    assert_eq!(own.name.as_deref(), Some("Copied"));
    assert!(after(&mut host, 1_500));
    host.click("area-copy-whole-1");
    assert!(after(&mut host, 1_500), "it began again");
    assert!(!after(&mut host, 600));
    host.click("area-copy-whole-1");
    show(&mut host, &rich("t", "x", ""));
    show(&mut host, &view);
    assert!(host.exists("area-copy-whole-1") && !host.exists(said));
    host.advance(Duration::from_secs(3));
    host.assert_quiet();
}

/// Tab stops at it while it is on, and Enter copies. When it goes off under the focus the area has that, so
/// that no key goes nowhere.
#[gpui::test]
fn the_keyboard_comes_to_it_while_it_is_on(cx: &mut TestAppContext) {
    let growing = format!(r#""growing":{WHEN}"#);
    let own = [
        button("go", ""),
        of_field("richText", "t", "a", &growing),
        copy_button("copy", "t"),
        button("next", ""),
    ];
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    for (after, said) in [(0, "small"), (100, "long")] {
        let (mut host, mut sets, tree) = with(cx, &before_lines(&own, after), &[("a", said)]);
        let tab = |host: &mut ViewTest<Host>| {
            host.click("area-go");
            host.press("tab");
            fill(host);
            focused(host).map(|(own, _)| own)
        };
        assert_eq!(tab(&mut host), Some(node("copy")), "{after}");
        host.press("enter");
        assert_eq!(copied(&mut host).as_deref(), Some(said));
        let grows = sets.set(&tree, &[("on", a_flag(true))]);
        give(&mut host, &grows);
        fill(&mut host);
        assert!(on_surface(&mut host), "{after}");
        assert_eq!(tab(&mut host), Some(node("next")), "{after}");
    }
    // So it is where neither of the two is in view and was ever built.
    let between = lines(100);
    let mut far = vec![own[0]];
    far.extend(between.iter().map(String::as_str));
    far.extend(&own[1..]);
    for (grows, comes_to) in [(false, "copy"), (true, "next")] {
        let (mut host, mut sets, tree) = with(cx, &column("", &far), &[("a", "x")]);
        let values = sets.set(&tree, &[("on", a_flag(grows))]);
        give(&mut host, &values);
        fill(&mut host);
        host.click("area-go");
        assert!(!host.exists("area-copy-whole-1") && !host.exists("area-next"));
        host.press("tab");
        fill(&mut host);
        let own = focused(&mut host).map(|(own, _)| own);
        assert_eq!(own, Some(node(comes_to)));
    }
}

/// A plugin that asks for the focus of the button gets it for the area. The next Enter of a person who
/// was writing would put its text on their clipboard.
#[gpui::test]
fn a_plugin_puts_no_keyboard_on_it(cx: &mut TestAppContext) {
    let (said, copy) = (rich("t", "x", ""), copy_button("copy", "t"));
    let inside: &[&str] = &[&said, &copy];
    for (view, target) in [
        (before_lines(inside, 0), node("copy")),
        (before_lines(inside, 100), node("copy")),
        (list("rows", &[("r", "", inside)], ""), in_row("r", "copy")),
    ] {
        let mut host = open(cx, &view);
        fill(&mut host);
        host.press("shift");
        focus_on(&mut host, Some(target));
        fill(&mut host);
        assert!(on_surface(&mut host), "{view:.90}");
        host.press("enter");
        assert_eq!(copied(&mut host), None);
    }
}

/// A locked area copies nothing.
#[gpui::test]
fn a_locked_area_copies_nothing(cx: &mut TestAppContext) {
    let (mut host, ..) = with(cx, &answer("", 0), &[("a", "x")]);
    host.update(|host, _, cx| {
        host.lock = Lock::Locked;
        cx.notify();
    });
    host.click("area-copy-whole-1");
    assert_eq!(copied(&mut host), None);
}
