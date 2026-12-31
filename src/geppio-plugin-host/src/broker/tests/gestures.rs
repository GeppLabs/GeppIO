//! What an act of the person lets the plugin do about their attention: move the focus and bring a
//! surface into view, within two seconds of the act, once for a surface; and that nothing else
//! lets it.

use geppio_plugin_api::Pointer;
use geppio_plugin_api::limits::UI_ACT_MS;
use geppio_plugin_api::protocol::{
    DenyReason, Event, InvalidReason, ReplyError, SourceValue, UiEvent, UiHappened,
};
use geppio_plugin_api::view::{NodeKey, Target};

use super::desk::*;
use super::*;
use crate::broker::{InterfaceChange, Placement};

const SHOWN: Placement = Placement::Shown;
const HIDDEN: Placement = Placement::Hidden;

type Answer = Result<Value, ReplyError>;

fn done() -> Answer {
    Ok(json!(null))
}

fn unavailable() -> Answer {
    Err(ReplyError::Unavailable)
}

/// The panel drawn, and the plugin handling a click there of now.
fn clicked(desk: &mut Desk) -> Guest {
    let guest = desk.drawn();
    clicks(desk, &guest, "send");
    guest
}

/// The person clicks `key` in the panel, and the plugin takes that.
fn clicks(desk: &mut Desk, guest: &Guest, key: &str) {
    desk.does("agents", click(key), now());
    let event = desk.takes_one(guest, now());
    assert_eq!(event, Some(told("agents", click(key), 0)));
}

/// What the plugin asks `calls`, each answered `answer`.
fn asks<const N: usize>(
    desk: &mut Desk,
    guest: &mut Guest,
    calls: [MethodCall; N],
    answer: &Answer,
) {
    for call in calls {
        assert_eq!(desk.ask(guest, call.clone(), now()), *answer, "{call:?}");
    }
}

// ---- What opens a gesture -----------------------------------------------------------------

#[test]
fn focus_outside_a_gesture_is_ignored() {
    let mut desk = Desk::new();
    // It handles that its surface came into view.
    let mut guest = desk.drawn();
    // Nor is it told that there is no such node: it asked too late, or for no act.
    let takes = || {
        [
            focus("agents", "send"),
            focus("agents", "none"),
            show("conversation"),
        ]
    };
    asks(&mut desk, &mut guest, takes(), &unavailable());
    // A timer's event, though the act handled before it still counts, and the person acts again
    // meanwhile.
    let timer = MethodCall::TimerSet {
        name: Name::parse("look").unwrap(),
        after_ms: 1_000,
        every_ms: None,
    };
    assert_eq!(desk.ask(&mut guest, timer, now()), done());
    clicks(&mut desk, &guest, "send");
    let later = at(1_000);
    desk.broker.tick(later);
    let event = guest.next(&mut desk.broker, later);
    assert!(matches!(event, Some(ToGuest::Event(Event::Timer { .. }))));
    desk.does("agents", click("send"), later);
    let ids = takes().map(|call| guest.request_at(&mut desk.broker, call, later));
    let event = desk.takes_one(&guest, later);
    assert_eq!(event, Some(told("agents", click("send"), 0)));
    for id in ids {
        let outcome = Err(ReplyError::Unavailable);
        let answer = guest.next(&mut desk.broker, later);
        assert_eq!(answer, Some(ToGuest::Reply { id, outcome }));
    }
    assert_eq!(desk.changes(later), []);
    assert_eq!(desk.broker.instance_of(desk.agents), Some(guest.id));
    assert_eq!(desk.broker.ends(desk.agents).count(), 0, "no failure");
}

/// An answer to what the plugin drew on its own carries nothing of what the person did since.
#[test]
fn a_tree_opens_no_gesture() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let id = guest.request(&mut desk.broker, draw("agents", "one"));
    desk.does("agents", click("send"), now());
    let answer = guest.next(&mut desk.broker, now());
    assert!(matches!(answer, Some(ToGuest::Reply { id: got, .. }) if got == id));
    // Asked as the answer comes, and answered after the click.
    let focuses = focus("agents", "send");
    let (events, answer) = desk.ask_past(&mut guest, focuses, now());
    assert_eq!(events, [told("agents", click("send"), 0)]);
    assert_eq!(answer, unavailable());
    assert_eq!(names(&desk.changes(now())), ["tree agents"]);
}

/// The agents, and a second plugin, the notes, which calls their service `agents.open` and whose
/// event `notes.picked` they follow and whose service `notes.read` they call, each granted.
fn neighbours() -> (Desk, InstallationId) {
    let opens = exposure("service", "agents.open", 1, false, "Opens a conversation.");
    let picked = exposure("event", "notes.picked", 1, false, "Tells what was picked.");
    let gives = exposure("service", "notes.read", 1, false, "Gives a note.");
    let follows = consumption("acme.notes", "event", "notes.picked", 1, "Follows it.");
    let reads = consumption("acme.notes", "service", "notes.read", 1, "Shows a note.");
    let asks = consumption(AGENTS, "service", "agents.open", 1, "Opens its notes.");
    let mut desk = Desk::with(json!([opens]), json!([follows, reads]));
    let surfaces: (&[&str], &[&str]) = (&["conversation"], &["notes"]);
    let manifest = drawing(
        "acme.notes",
        surfaces,
        json!([picked, gives]),
        json!([asks]),
    );
    let notes = desk.install(installation("acme.notes", 8), manifest);
    let agents = desk.agents;
    for (holder, provider, kind, name) in [
        (notes, agents, EndpointKind::Service, "agents.open"),
        (agents, notes, EndpointKind::Event, "notes.picked"),
        (agents, notes, EndpointKind::Service, "notes.read"),
    ] {
        let give = Give::Edge {
            provider,
            key: key(kind, name, 1),
            lifetime: Lifetime::UntilRevoked,
        };
        desk.broker.give(holder, give, now()).unwrap();
    }
    (desk, notes)
}

/// Nor does an event of one.
#[test]
fn a_call_from_another_plugin_carries_no_gesture() {
    let (mut desk, notes) = neighbours();
    // The agents handled a click of their own just before, and do nothing about it.
    let mut agents = clicked(&mut desk);
    let place = |desk: &mut Desk, placement: Placement| {
        let panel = surface("notes");
        desk.broker.place(notes, &panel, placement, now()).unwrap();
    };
    place(&mut desk, SHOWN);
    let mut guest = Guest::start(&mut desk.broker, notes);
    guest.frames(&mut desk.broker);
    // The person clicks in the notes, which tell it and ask the agents to open one.
    let event = UiEvent {
        surface: surface("notes"),
        what: click("send"),
        dropped: 0,
    };
    let act = desk.file_of(notes).act(&event.what, 20, 0);
    desk.broker.happened(notes, event, act, now());
    assert!(guest.next(&mut desk.broker, now()).is_some());
    let asked = call(AGENTS, CallKind::Service, "agents.open", json!({}));
    let request = guest.request(&mut desk.broker, asked);
    let told = desk.ask(&mut guest, emit("notes.picked", json!(1)), now());
    assert_eq!(told, done());
    let takes = || [focus("agents", "send"), show("conversation")];
    let (id, _) = agents.call(&mut desk.broker);
    asks(&mut desk, &mut agents, takes(), &unavailable());
    // The last thing they handle before the event is an act again.
    clicks(&mut desk, &agents, "send");
    desk.broker.tick(now());
    let event = agents.next(&mut desk.broker, now());
    let picked = matches!(event, Some(ToGuest::Event(Event::Endpoint { .. })));
    assert!(picked, "{event:?}");
    asks(&mut desk, &mut agents, takes(), &unavailable());
    // The notes take something else meanwhile, which is no act of the person.
    place(&mut desk, HIDDEN);
    assert!(guest.next(&mut desk.broker, now()).is_some());
    asks(
        &mut desk,
        &mut guest,
        [show("conversation")],
        &unavailable(),
    );
    // The answer is to what they asked while handling the click.
    agents.answer(&mut desk.broker, id, json!(1));
    let answer = guest.next(&mut desk.broker, now());
    assert!(matches!(answer, Some(ToGuest::Reply { id, .. }) if id == request));
    asks(&mut desk, &mut guest, [show("conversation")], &done());
    let shown = InterfaceChange::Show {
        installation: notes,
        surface: surface("conversation"),
        act: 20,
        left_ms: UI_ACT_MS,
    };
    assert_eq!(desk.changes(now()), [shown]);
}

/// The person acts, not another plugin: what the plugin asks for then it asks in its own name,
/// though it last handled an event of the one it asks.
#[test]
fn an_act_carries_no_chain() {
    let (mut desk, notes) = neighbours();
    let mut agents = desk.in_view();
    let mut guest = Guest::start(&mut desk.broker, notes);
    let told = desk.ask(&mut guest, emit("notes.picked", json!(1)), now());
    assert_eq!(told, done());
    desk.broker.tick(now());
    let event = agents.next(&mut desk.broker, now());
    let picked = matches!(event, Some(ToGuest::Event(Event::Endpoint { .. })));
    assert!(picked, "{event:?}");
    let reads = || call("acme.notes", CallKind::Service, "notes.read", json!({}));
    let chain = Err(ReplyError::Denied(DenyReason::Chain));
    assert_eq!(desk.ask(&mut agents, reads(), now()), chain);
    clicks(&mut desk, &agents, "send");
    agents.request(&mut desk.broker, reads());
    assert_eq!(
        agents.frames(&mut desk.broker),
        [],
        "it waits for its answer"
    );
    guest.call(&mut desk.broker);
}

/// That the surface it asked for is in view is no act of the person: one of theirs brings one
/// surface, and the focus into it only when the plugin asked for both at once.
#[test]
fn showing_a_surface_is_not_a_gesture() {
    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    asks(&mut desk, &mut guest, [show("conversation")], &done());
    assert_eq!(names(&desk.changes(now())), ["show conversation"]);
    desk.place("conversation", SHOWN, now());
    let events = desk.takes(&guest, now());
    assert_eq!(events, [told("conversation", visible(true), 0)]);
    let drawn = [draw("conversation", "")];
    asks(&mut desk, &mut guest, drawn, &done());
    let takes = [focus("conversation", "draft"), show("agents")];
    asks(&mut desk, &mut guest, takes, &unavailable());
    assert_eq!(names(&desk.changes(now())), ["tree conversation"]);
}

// ---- How long it counts -------------------------------------------------------------------

#[test]
fn a_gesture_lasts_through_its_answers_and_expires() {
    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    let keys = desk.ask(&mut guest, MethodCall::StorageKeys, at(1_000));
    assert_eq!(keys, Ok(json!([])));
    let last = at(UI_ACT_MS - 1);
    assert_eq!(desk.ask(&mut guest, focus("agents", "draft"), last), done());
    let focused = InterfaceChange::Focus {
        installation: desk.agents,
        surface: surface("agents"),
        target: node("draft"),
        act: 1,
        left_ms: 1,
    };
    assert_eq!(desk.changes(last), [focused]);
    let late = at(UI_ACT_MS);
    for call in [focus("agents", "draft"), show("conversation")] {
        assert_eq!(desk.ask(&mut guest, call, late), unavailable());
    }
    assert_eq!(desk.changes(late), []);
}

/// It counts from the act: while the plugin was busy the person went on elsewhere.
#[test]
fn a_late_delivery_carries_no_gesture() {
    // How long the act waited on its way here, then for the plugin; and whether it still counts.
    let cases = [
        (0, UI_ACT_MS - 1, true),
        (0, UI_ACT_MS, false),
        (UI_ACT_MS - 1, 0, true),
        (UI_ACT_MS, 0, false),
        (UI_ACT_MS / 2, UI_ACT_MS / 2, false),
        (u64::MAX, 0, false),
    ];
    for (ago, waited, counts) in cases {
        let mut desk = Desk::new();
        let mut guest = desk.drawn();
        desk.did("agents", click("send"), ago, now());
        let taken = at(waited);
        let event = desk.takes_one(&guest, taken);
        assert_eq!(event, Some(told("agents", click("send"), 0)), "it is told");
        let answer = desk.ask(&mut guest, focus("agents", "send"), taken);
        let expected = if counts { done() } else { unavailable() };
        assert_eq!(answer, expected, "{ago} ms, then {waited} ms");
    }
}

/// The person went on elsewhere since: the plugin is told nothing of that, and the interface
/// passes over a request whose act is not the last.
#[test]
fn the_answer_to_a_focus_does_not_depend_on_acts_elsewhere() {
    let (mut desk, notes) = neighbours();
    let mut guest = clicked(&mut desk);
    let panel = surface("notes");
    desk.broker.place(notes, &panel, SHOWN, now()).unwrap();
    let event = UiEvent {
        surface: panel,
        what: click("send"),
        dropped: 0,
    };
    let act = desk.file_of(notes).act(&event.what, 2, 0);
    desk.broker.happened(notes, event, act, now());
    asks(&mut desk, &mut guest, [focus("agents", "send")], &done());
    let focused = InterfaceChange::Focus {
        installation: desk.agents,
        surface: surface("agents"),
        target: node("send"),
        act: 1,
        left_ms: UI_ACT_MS,
    };
    assert_eq!(desk.changes(now()), [focused]);
}

// ---- What it brings -----------------------------------------------------------------------

/// The way of a click on the status item of a plugin that sleeps, whose panel is not open: it
/// starts, asks for the panel, draws it and moves the focus there, all while handling the click.
#[test]
fn a_surface_is_shown_drawn_and_focused_in_one_go() {
    let opened = |desk: &mut Desk| {
        desk.does("status", item(), now());
        let mut guest = Guest::start(&mut desk.broker, desk.agents);
        assert_eq!(desk.takes(&guest, now()), [told("status", item(), 0)]);
        // Not asked for yet.
        asks(desk, &mut guest, [draw("agents", "")], &unavailable());
        let steps = [show("agents"), draw("agents", ""), focus("agents", "draft")];
        asks(desk, &mut guest, steps, &done());
        // Only the one it asked for.
        asks(desk, &mut guest, [draw("conversation", "")], &unavailable());
        // The interface may look several times before the panel is there.
        assert_eq!(names(&desk.changes(now())), ["show agents"]);
        assert_eq!(desk.changes(at(100)), []);
        guest
    };
    let mut desk = Desk::new();
    opened(&mut desk);
    desk.place("agents", SHOWN, at(500));
    let changes = names(&desk.changes(at(500)));
    assert_eq!(changes, ["tree agents", "focus agents draft"]);
    assert_eq!(desk.changes(at(500)), []);

    // One that did not open while the act counted is as if it had not been asked for.
    let mut desk = Desk::new();
    let mut guest = opened(&mut desk);
    let late = at(UI_ACT_MS);
    let refused = desk.ask(&mut guest, draw("agents", ""), late);
    assert_eq!(refused, unavailable());
    desk.place("agents", SHOWN, late);
    assert_eq!(desk.changes(late), []);
    assert_eq!(desk.takes(&guest, late), [told("agents", visible(true), 0)]);
}

/// A panel that is open behind another comes the same way: the move of the focus into it waits until
/// it is in view.
#[test]
fn the_focus_waits_for_an_open_surface_to_come_into_view() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    desk.place("agents", HIDDEN, now());
    desk.takes(&guest, now());
    desk.does("status", item(), now());
    assert_eq!(desk.takes(&guest, now()), [told("status", item(), 0)]);
    let steps = [show("agents"), focus("agents", "send")];
    asks(&mut desk, &mut guest, steps, &done());
    assert_eq!(names(&desk.changes(now())), ["show agents"]);
    assert_eq!(desk.changes(now()), [], "it is not there yet");
    desk.place("agents", SHOWN, now());
    assert_eq!(names(&desk.changes(now())), ["focus agents send"]);
}

/// What it asked for goes at the next tick, without anyone looking; and drawing there counts as
/// drawing anywhere.
#[test]
fn a_surface_nobody_opened_in_time_is_dropped() {
    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    let steps = [
        show("conversation"),
        draw("conversation", ""),
        focus("conversation", "draft"),
    ];
    asks(&mut desk, &mut guest, steps, &done());
    desk.broker.tick(at(UI_ACT_MS - 1));
    assert!(desk.broker.surfaces.asks(desk.agents), "still in time");
    desk.broker.tick(at(UI_ACT_MS));
    assert!(!desk.broker.surfaces.asks(desk.agents), "nothing is kept");

    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    asks(&mut desk, &mut guest, [show("conversation")], &done());
    for _ in 0..120 {
        guest.request(&mut desk.broker, draw("conversation", ""));
    }
    assert!(desk.broker.throttled(guest.id, now()), "they are counted");
}

/// What the plugin asks for an act may wait in it: it counts for that act, in whatever delivery it
/// comes, and the delivery it comes in gains nothing by it. A number that stands for the deliveries
/// of two acts counts for none.
#[test]
fn a_request_that_waited_is_for_the_act_it_was_made_for() {
    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    guest.holds(&mut desk.broker, 1);
    desk.place("agents", HIDDEN, now());
    assert_eq!(desk.takes(&guest, now()).len(), 1);
    let waited = guest.request_held(&mut desk.broker, 1, show("conversation"));
    let own = guest.request(&mut desk.broker, focus("agents", "send"));
    let answers = guest.frames(&mut desk.broker);
    let expected = [
        (waited, Ok(json(json!(null)))),
        (own, Err(ReplyError::Unavailable)),
    ];
    let expected = expected.map(|(id, outcome)| ToGuest::Reply { id, outcome });
    assert_eq!(answers, expected);
    assert_eq!(names(&desk.changes(now())), ["show conversation"]);

    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    guest.holds(&mut desk.broker, 1);
    clicks(&mut desk, &guest, "send");
    guest.holds(&mut desk.broker, 1);
    let waited = guest.request_held(&mut desk.broker, 1, show("conversation"));
    let answer = guest.reply(&mut desk.broker, waited);
    assert_eq!(answer, Err(ReplyError::Unavailable));
}

/// Once it opened it is as any other: out of view again it takes no focus, though the act it was
/// asked for still counts.
#[test]
fn a_surface_that_opened_is_not_awaited_any_more() {
    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    let steps = [show("conversation"), draw("conversation", "")];
    asks(&mut desk, &mut guest, steps, &done());
    assert_eq!(names(&desk.changes(now())), ["show conversation"]);
    desk.place("conversation", SHOWN, now());
    desk.place("conversation", HIDDEN, now());
    let focuses = focus("conversation", "draft");
    let (events, answer) = desk.ask_past(&mut guest, focuses, now());
    assert_eq!(events, [told("conversation", visible(false), 0)]);
    assert_eq!(answer, unavailable());
}

/// A later act asks for a surface that did not open yet: it opens with what was drawn there. One
/// asked for too late has nothing any more, and none has what was drawn in another.
#[test]
fn a_surface_asked_for_twice_keeps_its_tree() {
    let kept: &[&str] = &["show conversation", "tree conversation"];
    let cases: [(&str, u64, &[&str]); 3] = [
        ("conversation", 0, kept),
        ("conversation", UI_ACT_MS, &["show conversation"]),
        ("agents", 0, &["show agents"]),
    ];
    for (next, ms, expected) in cases {
        let mut desk = Desk::new();
        desk.does("status", item(), now());
        let mut guest = Guest::start(&mut desk.broker, desk.agents);
        desk.takes(&guest, now());
        let steps = [show("conversation"), draw("conversation", "")];
        asks(&mut desk, &mut guest, steps, &done());
        let later = at(ms);
        desk.does("status", item(), later);
        desk.takes(&guest, later);
        assert_eq!(desk.ask(&mut guest, show(next), later), done());
        for name in ["conversation", "agents"] {
            desk.place(name, SHOWN, later);
        }
        let changes = names(&desk.changes(later));
        assert_eq!(changes, expected, "{next}, {ms} ms later");
    }
}

#[test]
fn one_act_brings_one_surface_into_view() {
    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    asks(&mut desk, &mut guest, [show("conversation")], &done());
    let more = [show("conversation"), show("agents")];
    asks(&mut desk, &mut guest, more, &unavailable());
    // A later act brings another.
    clicks(&mut desk, &guest, "send");
    asks(&mut desk, &mut guest, [show("agents")], &done());
    let last = InterfaceChange::Show {
        installation: desk.agents,
        surface: surface("agents"),
        act: 2,
        left_ms: UI_ACT_MS,
    };
    assert_eq!(desk.changes(now()), [last], "only the last one asked for");
    // One that the interface did not take in time is over.
    clicks(&mut desk, &guest, "send");
    asks(&mut desk, &mut guest, [show("conversation")], &done());
    assert_eq!(desk.changes(at(UI_ACT_MS)), []);
}

/// An answer that comes late carries the act it was asked in, which a later one overtook: with that
/// one the plugin brought a surface into view already, and an earlier act brings none after it.
#[test]
fn an_earlier_act_shows_nothing_after_a_later_one() {
    let (mut desk, notes) = neighbours();
    let mut agents = clicked(&mut desk);
    let guest = Guest::start(&mut desk.broker, notes);
    let reads = call("acme.notes", CallKind::Service, "notes.read", json!({}));
    let request = agents.request(&mut desk.broker, reads);
    let (id, _) = guest.call(&mut desk.broker);
    clicks(&mut desk, &agents, "send");
    asks(&mut desk, &mut agents, [show("conversation")], &done());
    guest.answer(&mut desk.broker, id, json!(1));
    let answer = agents.next(&mut desk.broker, now());
    assert!(matches!(answer, Some(ToGuest::Reply { id, .. }) if id == request));
    asks(&mut desk, &mut agents, [show("agents")], &unavailable());
    // It still counts for the focus, and says which act it was.
    asks(&mut desk, &mut agents, [focus("agents", "send")], &done());
    let changes = desk.changes(now());
    assert_eq!(names(&changes), ["show conversation", "focus agents send"]);
    let acts = changes.iter().map(|change| match change {
        InterfaceChange::Show { act, .. } | InterfaceChange::Focus { act, .. } => *act,
        other => panic!("{other:?}"),
    });
    assert_eq!(acts.collect::<Vec<_>>(), [2, 1]);
}

/// There is one focus: of two moves in two surfaces the last counts, whichever surface comes first.
#[test]
fn of_two_moves_of_the_focus_in_two_surfaces_the_last_counts() {
    for (first, last) in [("agents", "conversation"), ("conversation", "agents")] {
        let mut desk = Desk::new();
        let mut guest = desk.drawn();
        desk.place("conversation", SHOWN, now());
        desk.takes(&guest, now());
        let drawn = [draw("conversation", "")];
        asks(&mut desk, &mut guest, drawn, &done());
        desk.changes(now());
        clicks(&mut desk, &guest, "send");
        let steps = [focus(first, "send"), focus(last, "draft")];
        asks(&mut desk, &mut guest, steps, &done());
        let moved = names(&desk.changes(now()));
        assert_eq!(moved, [format!("focus {last} draft")]);
    }
}

#[test]
fn focus_comes_after_its_tree() {
    let one = |key: &str| {
        let button = json!({"kind": "button", "key": key, "label": {"text": "agents.send"}});
        render("agents", button)
    };
    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    // Of two, the last.
    let steps = [focus("agents", "send"), focus("agents", "draft")];
    asks(&mut desk, &mut guest, steps, &done());
    assert_eq!(names(&desk.changes(now())), ["focus agents draft"]);
    let steps = [one("new"), focus("agents", "new")];
    asks(&mut desk, &mut guest, steps, &done());
    let changes = names(&desk.changes(now()));
    assert_eq!(changes, ["tree agents", "focus agents new"]);
    // A tree rendered after the focus and before the interface looked has no such node.
    let steps = [focus("agents", "new"), one("newer")];
    asks(&mut desk, &mut guest, steps, &done());
    assert_eq!(names(&desk.changes(now())), ["tree agents"]);
    // None of a surface that left the view, nor when it is back.
    asks(&mut desk, &mut guest, [focus("agents", "newer")], &done());
    desk.place("agents", HIDDEN, now());
    assert_eq!(desk.changes(now()), []);
    desk.place("agents", SHOWN, now());
    assert_eq!(desk.changes(now()), []);
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(true), 0)]
    );
    // Nor one that nobody took in time.
    clicks(&mut desk, &guest, "newer");
    asks(&mut desk, &mut guest, [focus("agents", "newer")], &done());
    assert_eq!(desk.changes(at(UI_ACT_MS)), []);
}

#[test]
fn focus_needs_a_node_of_a_surface_in_view() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    clicks(&mut desk, &guest, "send");
    // It drew nothing yet: the view file is no tree of its own.
    asks(
        &mut desk,
        &mut guest,
        [focus("agents", "send")],
        &unavailable(),
    );
    asks(&mut desk, &mut guest, [draw("agents", "")], &done());
    let absent = |member: &str| {
        Err(ReplyError::Invalid {
            reason: InvalidReason::Params,
            field: Some(Pointer::root().key(member)),
        })
    };
    // A row's node needs its row.
    let nodes = [focus("agents", "none"), focus("agents", "pin")];
    asks(&mut desk, &mut guest, nodes, &absent("key"));
    let name = |text: &str| NodeKey::parse(text).unwrap();
    let row = |key: &str| MethodCall::UiFocus {
        surface: surface("agents"),
        target: Target::row_of(name("chats"), name(key)),
    };
    asks(&mut desk, &mut guest, [row("c2")], &absent("row"));
    asks(&mut desk, &mut guest, [row("c1")], &done());
    // Whether the node is off is for the interface to look at, as it moves the focus.
    let off = values_of(vec![("busy", Some(SourceValue::Flag(true)))]);
    let steps = [off, focus("agents", "send")];
    asks(&mut desk, &mut guest, steps, &done());
    let closed = [focus("conversation", "send")];
    asks(&mut desk, &mut guest, closed, &unavailable());
    desk.place("agents", HIDDEN, now());
    let out_of_view = desk.ask_past(&mut guest, focus("agents", "send"), now());
    let left = told("agents", visible(false), 0);
    assert_eq!(out_of_view, (vec![left], unavailable()));
}

/// What an earlier run drew is no tree of this one, which may know nothing of its nodes.
#[test]
fn focus_needs_a_tree_of_this_run() {
    let mut desk = Desk::new();
    let ended = desk.drawn();
    ended.raw(&mut desk.broker, "{}");
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    desk.takes(&guest, now());
    clicks(&mut desk, &guest, "send");
    let focuses = || [focus("agents", "send")];
    asks(&mut desk, &mut guest, focuses(), &unavailable());
    asks(&mut desk, &mut guest, [draw("agents", "")], &done());
    asks(&mut desk, &mut guest, focuses(), &done());
}

/// What a plugin asked for is over with the person's Stop, however soon.
#[test]
fn a_stopped_plugin_takes_no_attention() {
    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    let steps = [focus("agents", "send"), show("conversation")];
    asks(&mut desk, &mut guest, steps, &done());
    desk.broker.stop(desk.agents, now()).unwrap();
    assert_eq!(names(&desk.changes(now())), ["cleared"]);
    desk.place("conversation", SHOWN, now());
    assert_eq!(desk.changes(now()), []);
    // Though it drew nothing: what it asked for goes, and what waits for it.
    let mut desk = Desk::new();
    desk.does("status", item(), now());
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    desk.takes(&guest, now());
    asks(&mut desk, &mut guest, [show("agents")], &done());
    desk.broker.stop(desk.agents, now()).unwrap();
    assert_eq!(names(&desk.changes(now())), ["cleared"]);
    let mut desk = Desk::new();
    desk.in_view();
    desk.does("agents", click("send"), now());
    desk.broker.stop(desk.agents, now()).unwrap();
    assert_eq!(desk.broker.acts_bytes(desk.agents), 0);
}

/// The act that a request answers, however late the plugin came to it: a later act is another.
#[test]
fn what_it_asks_says_which_act_it_answers() {
    let mut desk = Desk::new();
    let mut guest = clicked(&mut desk);
    // The plugin still handles the first when the second comes.
    desk.does("agents", click("send"), now());
    let (events, answer) = desk.ask_past(&mut guest, focus("agents", "send"), now());
    let second: UiHappened = click("send");
    assert_eq!((events, answer), (vec![told("agents", second, 0)], done()));
    let acts = |changes: &[InterfaceChange]| match changes {
        [InterfaceChange::Focus { act, .. }] => *act,
        other => panic!("not one move of the focus: {other:?}"),
    };
    assert_eq!(acts(&desk.changes(now())), 1);
}
