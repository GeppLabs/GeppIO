//! Where a plugin asks the focus to go: it goes as the answer to the last thing that the person did,
//! from one area of the plugin to another, and never takes them from anything else.

use geppio_plugin_api::limits::UI_ACT_MS;
use gpui::KeyBinding;

use super::*;

/// The plugin of `one` and `two` draws what a person acts on in the first and a field, `there`, in
/// the second. Its answer to whatever they do in the first is that they write there.
fn moves(event: &UiEvent, guest: &mut Guest<'_>) {
    let first = event.surface == surface("one");
    if event.what == (UiHappened::Visible { shown: true }) {
        let view = if first {
            let own = [
                control("button", "go"),
                check(),
                control("textField", "here"),
            ];
            column(&own)
        } else {
            control("textField", "there")
        };
        guest.request(render(event.surface.as_str(), &view));
    } else if first && event.what.by_person() {
        guest.request(focus("two", "there"));
    }
}

/// A checkbox, which keeps the press on its box for itself.
fn check() -> Value {
    let mut check = control("checkbox", "check");
    check["value"] = false.into();
    check
}

fn focus(widget: &str, key: &str) -> MethodCall {
    MethodCall::UiFocus {
        surface: surface(widget),
        target: node(key),
    }
}

/// The two areas of that plugin in view, and one of another.
fn answered(cx: &mut TestAppContext) -> Held {
    let mut held = Held::with(cx, |runtime| runtime.script(FIRST, answering(moves)));
    held.shows(&["one", "two", "three"]);
    held.app.update(|shell, _, cx| {
        shell.size = (300.0, 130.0);
        cx.notify();
    });
    held
}

/// The plugin's answer to what the person did, which asks for the focus, as it came to the window
/// without being followed.
fn told_a_focus(held: &mut Held) -> Report {
    held.host.settle();
    let report = held.plugins.take();
    let asks = |change: &InterfaceChange| matches!(change, InterfaceChange::Focus { .. });
    assert!(report.interface.iter().any(asks), "{report:?}");
    report
}

/// The same, for a press on the button.
fn pressed_and_told(held: &mut Held) -> Report {
    held.click("one", "go");
    assert_eq!(held.focused(), Some(at("one")));
    told_a_focus(held)
}

/// A press with the mouse on a plugin's control, and its answer has the person write in a field of
/// another area of the same plugin: what they type next is there. A press leaves the focus in the
/// area that it is in, whatever it is on.
#[gpui::test]
fn an_answer_to_a_press_moves_the_focus_to_another_area(cx: &mut TestAppContext) {
    let mut held = answered(cx);
    for key in ["go", "check", "check-label"] {
        held.click("one", key);
        assert_eq!(held.focused(), Some(at("one")), "{key}");
        held.follow();
        assert_eq!(held.focused(), Some(at("two")), "{key}");
        held.heard();
    }
    held.app.type_text("a");
    assert_eq!(held.heard(), [event("two", typed("there", "a"))]);
    // And with the keyboard, from a field.
    held.click("one", "here");
    held.app.press("b");
    held.follow();
    held.app.press("c");
    let heard = [
        event("one", typed("here", "b")),
        event("two", typed("there", "ac")),
    ];
    assert_eq!(held.heard(), heard);
}

/// The person went on since: a key, also one that is bound to a command and comes to no element, or
/// that an element keeps, or a press on anything. The answer comes too late for what they do now.
#[gpui::test]
fn an_answer_moves_no_focus_after_another_key(cx: &mut TestAppContext) {
    let mut held = answered(cx);
    held.app.update(|_, _, cx| {
        cx.bind_keys([KeyBinding::new("f8", Bound, None)]);
    });
    for key in ["f8", TAKEN, "f9"] {
        let report = pressed_and_told(&mut held);
        held.app.press(key);
        held.follows(report);
        assert_eq!(held.focused(), Some(at("one")), "{key}");
    }
    let report = pressed_and_told(&mut held);
    held.click("three", "file");
    held.follows(report);
    assert_eq!(held.focused(), Some(at("three")));
    let report = pressed_and_told(&mut held);
    held.app.click("own");
    held.follows(report);
    assert_eq!(held.focused(), None);
    let report = pressed_and_told(&mut held);
    held.app.click("keeps");
    held.follows(report);
    assert_eq!(held.focused(), Some(at("one")), "a press that was kept");
    // Nothing of it waits for a better moment.
    held.click("one", "go");
    held.follow();
    assert_eq!(held.focused(), Some(at("two")));
}

/// Something of GeppIO's took the focus by itself since, or another plugin's area has it: no plugin
/// takes it from there.
#[gpui::test]
fn an_answer_takes_no_focus_from_outside_the_plugin(cx: &mut TestAppContext) {
    let mut held = answered(cx);
    let report = pressed_and_told(&mut held);
    held.app
        .update(|shell, window, cx| window.focus(&shell.own, cx));
    held.follows(report);
    let own = |held: &mut Held| {
        let app = &mut held.app;
        app.update(|shell, window, _| shell.own.is_focused(window))
    };
    assert!(own(&mut held));
    let report = pressed_and_told(&mut held);
    held.app.update(|_, window, cx| window.blur(cx));
    held.follows(report);
    assert_eq!(held.focused(), None);
    let report = pressed_and_told(&mut held);
    let three = held.areas(|areas| areas.area(&at("three")));
    let three = three.expect("it is open");
    held.app.update(|_, window, cx| {
        let area = three.focus_handle(cx);
        window.focus(&area, cx);
    });
    held.follows(report);
    assert_eq!(held.focused(), Some(at("three")));
}

/// An input method takes keys that nobody counts, so the answer to the letter before finds the act
/// that it answers still the last. The word would be cut where the focus left it.
#[gpui::test]
fn an_answer_moves_no_focus_while_a_word_is_composed(cx: &mut TestAppContext) {
    let mut held = answered(cx);
    held.click("one", "here");
    held.app.press("b");
    let one = held.areas(|areas| areas.area(&at("one")));
    let one = one.expect("it is open");
    held.app
        .update(|_, window, cx| one.compose("k", window, cx));
    assert_eq!(held.heard(), [event("one", typed("here", "b"))]);
    held.follow();
    assert_eq!(held.focused(), Some(at("one")));
    // The word is written, and the answer to it moves the focus as any other.
    held.app.press("c");
    held.follow();
    assert_eq!(held.focused(), Some(at("two")));
}

/// The person went elsewhere while a word was being composed: the field tells the word once they are
/// there, as the last thing they did. The answer to it takes them neither from GeppIO nor from
/// another plugin.
#[gpui::test]
fn the_answer_to_a_word_that_is_told_late_takes_nobody_back(cx: &mut TestAppContext) {
    let mut held = answered(cx);
    let one = held.areas(|areas| areas.area(&at("one")));
    let one = one.expect("it is open");
    for (went_to, word) in [(None, "k"), (Some("three"), "kk")] {
        held.click("one", "here");
        held.app
            .update(|_, window, cx| one.compose("k", window, cx));
        match went_to {
            None => held.app.click("own"),
            Some(widget) => held.click(widget, "file"),
        };
        let report = told_a_focus(&mut held);
        assert_eq!(held.heard(), [event("one", typed("here", word))]);
        held.follows(report);
        assert_eq!(held.focused(), went_to.map(at), "{went_to:?}");
    }
}

/// The answer draws what the focus is to go to and asks for it in one go: it goes there once that
/// tree shows, and not any more when that is too late.
#[gpui::test]
fn the_focus_waits_for_the_tree_that_it_is_about_and_no_longer(cx: &mut TestAppContext) {
    let new = |event: &UiEvent, guest: &mut Guest<'_>| {
        if event.what == pressed("send") {
            guest.request(render("two", &control("textField", "new")));
            guest.request(focus("two", "new"));
        }
    };
    for late in [false, true] {
        let mut held = Held::with(cx, |runtime| runtime.script(FIRST, answering(new)));
        held.shows(&["one", "two"]);
        held.click("one", "send");
        held.host.settle();
        let report = held.plugins.take();
        held.app.update(|shell, window, cx| {
            shell.areas.update(cx, |areas, cx| {
                areas.follow(report, window, cx);
                let asked = areas.focus.as_mut().expect("the tree is being prepared");
                let now = cx.background_executor().now();
                assert!(asked.until <= now + Duration::from_millis(UI_ACT_MS));
                if late {
                    asked.until = now;
                }
            });
        });
        let goes_to = if late { "one" } else { "two" };
        assert_eq!(held.focused(), Some(at(goes_to)));
        assert!(held.areas(|areas| areas.focus.is_none()));
        held.heard();
        held.app.type_text("a");
        let heard = (!late).then(|| event("two", typed("new", "a")));
        assert_eq!(held.heard(), Vec::from_iter(heard));
    }
}

/// What was asked before the plugin was stopped, or its area closed, is over with it.
#[gpui::test]
fn a_focus_that_was_asked_before_a_stop_goes_nowhere(cx: &mut TestAppContext) {
    for stopped in [true, false] {
        let mut held = answered(cx);
        let report = pressed_and_told(&mut held);
        if stopped {
            let sent = held.plugins.send(Message::Stop(at("one").0));
            assert!(sent.is_ok());
            held.host.settle();
        } else {
            held.revokes("one");
        }
        let over = held.plugins.take();
        held.app.update(|shell, window, cx| {
            shell.areas.update(cx, |areas, cx| {
                // The tree that it is to come after is still being prepared.
                let (of, surface) = at("two");
                let owner = areas.owners.get_mut(&of).expect("it is there");
                owner.areas.get_mut(&surface).expect("it is open").came += 1;
                areas.follow(report, window, cx);
                assert!(areas.focus.is_some());
                areas.follow(over, window, cx);
                assert!(areas.focus.is_none());
            });
        });
        assert_eq!(held.focused(), Some(at("one")), "stopped: {stopped}");
    }
}
