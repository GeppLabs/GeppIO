//! Whether an event still has use when its plugin takes it, over every kind of node that gives
//! one and every way the tree can change meanwhile.

use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

use serde_json::{Value, json};

use super::super::tests::{TREE, data, happened, key, targets};
use super::*;
use crate::error::Pointer;
use crate::level::ApiLevel;
use crate::protocol::{UI_EVENTS, UiEventKind};
use crate::view::Target;

/// The tree of the tests, changed by `edit`.
fn tree(edit: impl FnOnce(&mut Value)) -> Tree {
    let mut view = serde_json::from_str(TREE).unwrap();
    edit(&mut view);
    Tree::read(&view, ApiLevel::CURRENT, &Pointer::root()).unwrap()
}

/// The tree as the person saw it.
fn drawn() -> Tree {
    tree(|_| {})
}

/// The node of `view` with the key `name`, wherever it is.
fn at<'a>(view: &'a mut Value, name: &str) -> &'a mut Value {
    fn find(node: &Value, name: &str) -> Option<String> {
        if node["key"] == name {
            return Some(String::new());
        }
        let children = node["children"].as_array()?.iter().enumerate();
        let mut below = children.filter_map(|(i, child)| Some((i, find(child, name)?)));
        below.next().map(|(i, rest)| format!("/children/{i}{rest}"))
    }
    let place = find(view, name).unwrap_or_else(|| panic!("no node {name}"));
    view.pointer_mut(&place).unwrap()
}

/// The tree with `value` as the member `name` of the node `node`.
fn with(node: &str, name: &str, value: Value) -> Tree {
    tree(|view| at(view, node)[name] = value)
}

/// The tree without `gone` in the array `name` of the node `node`.
fn without(node: &str, name: &str, gone: &str) -> Tree {
    tree(|view| {
        let items = at(view, node)[name].as_array_mut().unwrap();
        items.retain(|item| item["key"] != gone);
    })
}

fn node(name: &str) -> Target {
    Target::node(key(name))
}

fn activate(target: Target) -> UiHappened {
    UiHappened::Activate {
        target: Some(target),
    }
}

fn select(target: Target, value: &str) -> UiHappened {
    UiHappened::Select {
        target,
        value: key(value),
    }
}

fn text(target: Target) -> UiHappened {
    UiHappened::Change {
        target,
        value: UiValue::Text(data("x")),
    }
}

fn flag(target: Target) -> UiHappened {
    UiHappened::Change {
        target,
        value: UiValue::Flag(true),
    }
}

fn submit(target: Target) -> UiHappened {
    UiHappened::Submit {
        target,
        value: data("x"),
    }
}

/// Every event a node of the tree gives.
fn given() -> Vec<UiHappened> {
    let [send, row, pin] = targets();
    vec![
        activate(send),
        activate(row),
        activate(pin),
        select(node("model"), "small"),
        select(node("mode"), "fast"),
        select(node("chats"), "c42"),
        select(node("pages"), "first"),
        text(node("draft")),
        flag(node("wrap")),
        flag(node("all")),
        submit(node("draft")),
    ]
}

/// Whether `what`, done in the tree of the tests, still fits `latest`, no value being set.
fn fits(what: &UiHappened, latest: &Tree) -> bool {
    let seen = what.seen_in(&drawn());
    assert!(seen.is_some(), "{what:?}");
    what.fits(seen, latest, |_| false)
}

#[test]
fn an_event_is_given_by_what_the_person_saw() {
    let drawn = drawn();
    let mut from = vec![];
    for what in given() {
        let seen = what.seen_in(&drawn).unwrap_or_else(|| panic!("{what:?}"));
        assert!(what.fits(Some(seen), &drawn, |_| false), "{what:?}");
        from.push((what.kind(), seen.kind));
    }
    // Every kind of node gives what its row of the table says.
    for spec in UI_EVENTS {
        for kind in spec.from {
            assert!(
                from.contains(&(spec.kind, *kind)),
                "{}: {kind:?}",
                spec.name
            );
        }
    }
    let [send, row, _] = targets();
    let row_named = |text: &str| Target::row_of(key("chats"), key(text));
    for wrong in [
        activate(node("other")),
        activate(row_named("c43")),
        // The button of a row, named as if it were outside it.
        activate(node("pin")),
        // There, of a kind that gives another event.
        activate(node("draft")),
        submit(send.clone()),
        text(send.clone()),
        flag(send),
        select(row, "pin"),
        // The control is there, and the option, the row or the tab is not.
        select(node("model"), "large"),
        select(node("mode"), "slow"),
        select(node("chats"), "c43"),
        select(node("pages"), "second"),
        // What the control does not hold.
        flag(node("draft")),
        text(node("wrap")),
        text(node("all")),
    ] {
        assert_eq!(wrong.seen_in(&drawn), None, "{wrong:?}");
        // One that no node gave fits nothing.
        assert!(!wrong.fits(None, &drawn, |_| true), "{wrong:?}");
    }
}

#[test]
fn an_event_about_no_node_fits_every_tree() {
    let other = tree(|view| *view = json!({ "kind": "divider" }));
    let visible = happened(UiEventKind::Visible);
    for what in [UiHappened::Activate { target: None }]
        .iter()
        .chain(&visible)
    {
        assert_eq!(what.seen_in(&drawn()), None);
        assert!(what.fits(None, &other, |_| false), "{what:?}");
    }
}

#[test]
fn an_event_of_a_node_that_is_gone_does_not_fit() {
    let empty = tree(|view| view["children"] = json!([]));
    for what in given() {
        assert!(!fits(&what, &empty), "{what:?}");
    }
    // The option, the row or the tab that was chosen, and what was in the row.
    let [_, row, pin] = targets();
    let other = json!({ "key": "x", "label": { "text": "x" } });
    let options = |name: &str| with(name, "options", json!([other]));
    assert!(!fits(&select(node("model"), "small"), &options("model")));
    assert!(!fits(&select(node("mode"), "fast"), &options("mode")));
    let no_row = without("chats", "children", "c42");
    for what in [select(node("chats"), "c42"), activate(row), activate(pin)] {
        assert!(!fits(&what, &no_row), "{what:?}");
    }
    let tabs = tree(|view| {
        let pages = at(view, "pages");
        pages["value"] = json!("second");
        pages["children"][0]["key"] = json!("second");
    });
    assert!(!fits(&select(node("pages"), "first"), &tabs));
}

#[test]
fn an_event_of_a_node_now_of_another_kind_does_not_fit() {
    for (name, kind, what) in [
        ("wrap", "checkbox", flag(node("wrap"))),
        ("all", "toggle", flag(node("all"))),
        ("model", "segmented", select(node("model"), "small")),
        ("mode", "select", select(node("mode"), "fast")),
    ] {
        assert!(!fits(&what, &with(name, "kind", json!(kind))), "{what:?}");
    }
    // A field that has the key of the button that was pressed.
    let pressed = activate(node("send"));
    let field = json!({ "kind": "textField", "key": "send", "label": { "text": "send" } });
    assert!(!fits(&pressed, &tree(|view| *at(view, "send") = field)));
}

#[test]
fn what_a_control_held_before_the_plugin_set_it_does_not_fit() {
    for what in given() {
        let Some(target) = what.target().filter(|target| target.list().is_none()) else {
            continue;
        };
        let name = target.key().as_str();
        if matches!(what, UiHappened::Activate { .. }) {
            continue;
        }
        let set = with(name, "revision", json!(1));
        // What was submitted is not what the field holds: it is what the person sent.
        let sent = matches!(what, UiHappened::Submit { .. });
        assert_eq!(fits(&what, &set), sent, "{what:?}");
        // With the revision it had, another value changes nothing on screen.
        let same = with(name, "revision", json!(0));
        assert!(fits(&what, &same), "{what:?}");
        // Another revision is another one, a lower one too.
        let seen = what.seen_in(&with(name, "revision", json!(2)));
        assert_eq!(what.fits(seen, &set, |_| false), sent, "{what:?}");
    }
    let other = with("draft", "value", json!("other"));
    assert!(fits(&text(node("draft")), &other));
}

#[test]
fn what_can_no_longer_be_asked_for_does_not_fit() {
    let [send, row, pin] = targets();
    let send = activate(send);
    for name in ["visible", "disabled"] {
        let off = json!(name == "disabled");
        for (what, node) in [
            (&send, "send"),
            (&activate(pin.clone()), "pin"),
            (&submit(node("draft")), "draft"),
        ] {
            assert!(!fits(what, &with(node, name, off.clone())), "{what:?}");
        }
    }
    // Hidden with the row, the list or the column it is in.
    for what in [activate(row), activate(pin)] {
        for name in ["c42", "chats"] {
            let hidden = with(name, "visible", json!(false));
            assert!(!fits(&what, &hidden), "{what:?} {name}");
        }
    }
    let hidden = tree(|view| view["visible"] = json!(false));
    assert!(!fits(&send, &hidden));
    // By a value the plugin set, which the button follows without another tree.
    let seen = send.seen_in(&drawn());
    for (name, fits_when_set) in [("disabled", false), ("visible", true)] {
        let bound = with("send", name, json!({ "bind": "agents.on" }));
        for on in [false, true] {
            let set = |bind: &Binding| on && bind.field().as_str() == "on";
            let fits = send.fits(seen, &bound, set);
            assert_eq!(fits, on == fits_when_set, "{name} {on}");
        }
    }
}

#[test]
fn what_a_control_holds_fits_though_it_is_hidden_or_disabled() {
    let hidden = tree(|view| view["visible"] = json!(false));
    let all = given();
    let held = |what: &&UiHappened| what.kind().spec().latest;
    for what in all.iter().filter(held) {
        assert!(fits(what, &hidden), "{what:?}");
    }
    for (name, what) in [
        ("draft", text(node("draft"))),
        ("wrap", flag(node("wrap"))),
        ("model", select(node("model"), "small")),
    ] {
        assert!(
            fits(&what, &with(name, "disabled", json!(true))),
            "{what:?}"
        );
    }
}

#[test]
fn only_a_later_state_of_the_same_thing_replaces() {
    let change = |target: Target, text: &str| UiHappened::Change {
        target,
        value: UiValue::Text(data(text)),
    };
    let draft = || node("draft");
    assert!(change(draft(), "ab").replaces(&change(draft(), "a")));
    assert!(!change(draft(), "ab").replaces(&change(node("title"), "a")));
    // The same key in another row, or in a row of another list, is another control.
    let done = |list: &str, row: &str| Target::in_row(key(list), key(row), key("done"));
    let latest = change(done("chats", "c43"), "ab");
    assert!(latest.replaces(&change(done("chats", "c43"), "a")));
    for other in [
        done("chats", "c42"),
        done("other", "c43"),
        node("done"),
        Target::row_of(key("chats"), key("done")),
    ] {
        assert!(!latest.replaces(&change(other.clone(), "a")), "{other:?}");
    }
    // Of two choices in one control the later one counts, whichever the first was.
    let chosen = select(draft(), "a");
    assert!(select(draft(), "b").replaces(&chosen));
    // Another kind of event about the same node.
    assert!(!change(draft(), "ab").replaces(&chosen));
    let visible = |shown| UiHappened::Visible { shown };
    assert!(visible(false).replaces(&visible(true)));
    assert!(!visible(false).replaces(&change(draft(), "a")));
    // Two clicks are two clicks, and each message sent is one.
    for kind in [UiEventKind::Activate, UiEventKind::Submit] {
        for what in happened(kind) {
            assert!(!what.replaces(&what), "{what:?}");
        }
    }
}
