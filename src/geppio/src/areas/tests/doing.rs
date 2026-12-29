//! What the person does in an area, and what it costs: the plugin hears of it as it was, and no
//! frame, nor any step of the wheel, says anything to its thread.

use geppio_app_core::plugins::SendProblem;
use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_ui::{Happened, Seen};
use gpui::{ScrollDelta, ScrollEvent, point};

use super::*;

/// Fifty keys are one delivery to the plugin, of the whole text. The interface says each at once,
/// waits for nothing, and is not woken to hear that they were read.
#[gpui::test]
fn typing_in_a_text_field_delivers_coalesced_changes(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.drawn("one", &control("textField", "note"));
    held.click("one", "note");
    held.follow();
    let (ran, said) = (held.ran.runs(), held.said());
    let written = "abcdefghijklmnopqrstuvwxy".repeat(2);
    held.app.type_text(&written);
    assert_eq!(held.said() - said, 50);
    held.host.settle();
    assert_eq!(held.ran.runs() - ran, 1);
    assert!(!held.woken());
    assert_eq!(held.heard(), [event("one", typed("note", &written))]);
}

/// A step of the wheel over the middle of `id`.
fn wheel(held: &mut Held, id: &str, dy: f32) {
    let position = held.app.bounds(id).center();
    held.app.cx().simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
        ..Default::default()
    });
    held.app.settle();
}

/// Rows are drawn by the interface out of what it has: a list goes by and the area changes its size,
/// one draw of the area for each step of either, without the plugin and with nothing prepared.
#[gpui::test]
fn scrolling_a_plugin_list_makes_no_delivery_in_any_frame(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.drawn("one", &rows(200));
    let work = |held: &mut Held| {
        held.host.settle();
        assert!(!held.woken());
        let prepared = held.areas(|areas| areas.prepared.len());
        (held.said(), held.ran.runs(), prepared)
    };
    let draws = |held: &Held| {
        let area = held.areas(|areas| areas.area(&at("one")));
        let area = area.expect("it is open");
        held.app.read(|_, cx| area.drawn(cx).0)
    };
    let first = held.node("one", "rows-row-1");
    assert!(held.app.exists(&first));
    let before = work(&mut held);
    let id = held.area("one", |area| area.id.to_string());
    for step in 0..40 {
        let from = draws(&held);
        wheel(&mut held, &id, -30.0);
        assert_eq!(draws(&held) - from, 1, "{step}");
    }
    assert!(!held.app.exists(&first), "it went by");
    assert_eq!(work(&mut held), before);
    for width in [200.0, 250.0, 300.0] {
        let from = draws(&held);
        held.app.update(|shell, _, cx| {
            shell.size = (width, 150.0);
            cx.notify();
        });
        assert_eq!(held.app.bounds(&id).size.width, px(width));
        assert_eq!(draws(&held) - from, 1, "{width}");
        assert_eq!(work(&mut held), before);
    }
}

/// What typing in the area `one` and scrolling its rows took: how often it was drawn and how many
/// rows were built for each key with a step of the wheel, and what its plugin heard; while the
/// plugin of `three` draws without end, or not.
fn typing_beside(cx: &mut TestAppContext, spins: bool) -> (Vec<(usize, usize)>, Vec<UiEvent>) {
    let begin = Rc::new(Cell::new(false));
    let spinning = {
        let begin = Rc::clone(&begin);
        move || {
            let (begin, mut drawn) = (Rc::clone(&begin), 0);
            let mut script = looking(&Asks::default())();
            let spinning: testing::Script = Box::new(move |frame, guest| {
                script(frame, guest);
                let began = matches!(frame, ToGuest::Event(Event::Timer { .. }));
                if begin.get() && (began || matches!(frame, ToGuest::Reply { .. })) {
                    drawn += 1;
                    guest.compute(4);
                    guest.request(render("three", &text("n", &drawn.to_string())));
                }
            });
            spinning
        }
    };
    let mut held = Held::with(cx, |runtime| runtime.script(SECOND, spinning));
    held.shows(&["one", "three"]);
    held.drawn("one", &column(&[control("textField", "note"), rows(50)]));
    held.click("one", "note");
    held.follow();
    held.heard();
    begin.set(spins);
    held.clock.pass(LOOK_MS, 0);
    let (one, three) = held.areas(|areas| (areas.area(&at("one")), areas.area(&at("three"))));
    let (one, three) = (one.expect("it is open"), three.expect("it is open"));
    let drawn = |held: &Held, own: &Surface| held.app.read(|_, cx| own.drawn(cx));
    let (before, mut work) = (drawn(&held, &three).0, Vec::new());
    let (id, first) = (held.node("one", "rows"), held.node("one", "rows-row-1"));
    assert!(held.app.exists(&first));
    for _ in 0..20 {
        let from = drawn(&held, &one);
        held.app.type_text("a");
        wheel(&mut held, &id, -30.0);
        held.step();
        let to = drawn(&held, &one);
        work.push((to.0 - from.0, to.1 - from.1));
    }
    assert!(!held.app.exists(&first), "it went by");
    let beside = drawn(&held, &three).0 - before;
    assert_eq!(
        beside > 10,
        spins,
        "the other area was drawn {beside} times"
    );
    begin.set(false);
    held.follow();
    (work, held.heard())
}

/// A plugin that draws without end costs the person who writes and scrolls in another area nothing:
/// neither a draw of it, nor a row, nor a word on its way to its plugin.
#[gpui::test]
fn a_spinning_plugin_does_not_change_typing_or_scrolling_work(cx: &mut TestAppContext) {
    let alone = typing_beside(cx, false);
    assert_eq!(alone.1.len(), 20);
    assert_eq!(typing_beside(cx, true), alone);
}

/// What one frame says each frame would say, for as long as something moves: a test build stops at
/// the first message.
#[gpui::test]
#[should_panic(expected = "while a frame is drawn")]
fn nothing_is_said_while_a_frame_is_drawn(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.app.update(|shell, window, cx| {
        let _first = frame(&shell.drawing, window, cx);
        let places = BTreeMap::from([(at("one"), Placement::Shown)]);
        shell.areas.update(cx, |areas, cx| areas.want(&places, cx));
    });
}

/// Has the plugins' thread full of messages that wait to be read.
fn fills(held: &Held) {
    let message = || Message::Locale(Locale::En);
    let full = (0..10_000).find_map(|_| held.plugins.send(message()).err());
    assert_eq!(full, Some(SendProblem::Full));
}

/// What finds no room is lost and counted, and the plugin hears how much of it with what comes next
/// from that area: it never takes what it hears for all there was.
#[gpui::test]
fn what_was_not_sent_is_counted_in_the_next_event(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "two"]);
    fills(&held);
    held.click("one", "send");
    held.click("one", "send");
    held.follow();
    assert_eq!(held.heard(), []);
    held.click("two", "send");
    held.click("one", "send");
    let late = UiEvent {
        dropped: 2,
        ..event("one", pressed("send"))
    };
    assert_eq!(held.heard(), [event("two", pressed("send")), late]);
    held.click("one", "send");
    assert_eq!(held.heard(), [event("one", pressed("send"))]);
}

/// The button of the view file, pressed as the person saw it when `run` drew it.
fn press(run: u64) -> Happened {
    let seen = Seen {
        kind: Kind::Button,
        revision: None,
        run,
    };
    Happened {
        act: 1_000,
        what: pressed("send"),
        seen,
    }
}

/// Another version of the plugin comes while its view file is on screen. What the person does there
/// before the window heard of it was meant for the old one, whose names may mean something else to
/// the new one, and reaches neither; nor does it when it was under way as the window heard.
#[gpui::test]
fn an_act_on_the_view_file_of_the_last_version_reaches_no_other(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    let edition = |held: &Held| held.areas(|areas| areas.owners[&at("one").0].edition);
    let old = edition(&held).expect("it is there");
    held.updates("one", "2.0.0");
    held.click("one", "send");
    assert_eq!(held.heard(), []);
    held.follow();
    let new = edition(&held).expect("it is there");
    assert_ne!(old, new);
    let says = |held: &mut Held, edition, what: &Happened| {
        held.app.update(|shell, _, cx| {
            shell.areas.update(cx, |areas, cx| {
                areas.happened(&at("one"), edition, what, cx);
            });
        });
        held.heard()
    };
    assert_eq!(says(&mut held, old, &press(Run::FILE.number)), []);
    let heard = says(&mut held, new, &press(Run::FILE.number));
    assert_eq!(heard, [event("one", pressed("send"))]);
    // A tree that no run here drew lately: it says nothing of what the plugin has now.
    let said = held.said();
    assert_eq!(says(&mut held, new, &press(u64::MAX)), []);
    assert_eq!(held.said(), said);
    held.click("one", "send");
    let late = UiEvent {
        dropped: 1,
        ..event("one", pressed("send"))
    };
    assert_eq!(held.heard(), [late]);
}

/// What a control without a text to see is called is in the person's language.
#[gpui::test]
fn a_control_that_says_nothing_is_called_by_its_kind(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    let silent = |kind: &str, key: &str| json!({"kind": kind, "key": key, "label": {"data": " "}});
    let view = column(&[silent("button", "button"), silent("textField", "field")]);
    held.drawn("one", &view);
    assert_eq!(held.says("one", "button").as_deref(), Some("Button"));
    assert_eq!(held.says("one", "field").as_deref(), Some("Text field"));
    held.app.update(|_, _, cx| speaks(Preference::PtBr, cx));
    held.follow();
    let button = held.says("one", "button");
    assert_eq!(button.as_deref(), Some("Bot\u{e3}o"));
    let field = held.says("one", "field");
    assert_eq!(field.as_deref(), Some("Campo de texto"));
}
