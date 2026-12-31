//! What waits for a plugin of its surfaces: the order it leaves in, its bounds, what is dropped
//! and what never is, and the acts that are about nothing any more.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{Event, ReplyError, SourceValue, UiEvent, UiHappened};
use geppio_plugin_api::view::{Content, NodeKey, Target};
use geppio_plugin_api::{Capability, limits};

use super::caps::sized;
use super::desk::*;
use super::*;
use crate::broker::acts::Happened;
use crate::broker::waiting::Outbox;
use crate::broker::{ACTS_BYTES, ITEM_BYTES, PROVIDER_BYTES, Placement, QUEUED_BYTES};
use crate::grant::Subject;

const SHOWN: Placement = Placement::Shown;
const HIDDEN: Placement = Placement::Hidden;
const CLOSED: Placement = Placement::Closed;

/// What an act counts beside its names and its text.
const ACT_BYTES: usize = ITEM_BYTES + size_of::<Happened>();

/// A text of `bytes`, in as few units as they allow: three bytes each.
fn long(bytes: usize) -> String {
    "\u{20ac}".repeat(bytes / 3) + &"x".repeat(bytes % 3)
}

/// The most bytes a text has.
const LONGEST: usize = 3 * limits::TEXT_DATA_UNITS;

// ---- How many wait, and which leave -------------------------------------------------------

#[test]
fn a_full_surface_drops_its_oldest_act_and_counts() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    desk.place("conversation", SHOWN, now());
    for n in 0..limits::UI_ACTS + 4 {
        desk.does("agents", submitted(&n.to_string()), now());
    }
    desk.does("conversation", click("send"), now());
    // Another surface's acts and its count are its own.
    let mut expected = vec![told("conversation", visible(true), 0)];
    for n in 4..limits::UI_ACTS + 4 {
        let dropped = if n == 4 { 4 } else { 0 };
        expected.push(told("agents", submitted(&n.to_string()), dropped));
    }
    expected.push(told("conversation", click("send"), 0));
    assert_eq!(desk.takes(&guest, now()), expected);
}

/// The person did `what` in the panel, on its view file, and the interface lost `dropped` before.
fn lost(desk: &mut Desk, what: UiHappened, dropped: u64) {
    let act = desk.file().act(&what, 1, 0);
    let event = UiEvent {
        surface: surface("agents"),
        what,
        dropped,
    };
    desk.broker.happened(desk.agents, event, act, now());
}

/// What the interface lost on the way adds to what is lost here, whichever event it came with.
#[test]
fn what_the_interface_lost_is_counted_too() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    lost(&mut desk, click("send"), 3);
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", click("send"), 3)]
    );
    // A text that takes another's place leaves nothing uncounted, and adds nothing of its own.
    lost(&mut desk, typed("a"), 1);
    lost(&mut desk, typed("ab"), 2);
    assert_eq!(desk.takes(&guest, now()), [told("agents", typed("ab"), 3)]);
    // One the plugin never hears of still says what was lost before it.
    lost(&mut desk, click("no"), 4);
    lost(&mut desk, click("send"), 0);
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", click("send"), 4)]
    );
    lost(&mut desk, click("send"), u64::MAX);
    lost(&mut desk, click("send"), u64::MAX);
    let events = desk.takes(&guest, now());
    let most = told("agents", click("send"), limits::DROPPED_MAX);
    assert_eq!(events, [most, told("agents", click("send"), 0)]);
}

/// With what the plugin drew goes the count of what was lost there: the next run is new to all of
/// it, and misses nothing.
#[test]
fn a_clearing_takes_the_count_of_what_was_lost() {
    let mut desk = Desk::new();
    desk.in_view();
    lost(&mut desk, click("no"), 4);
    desk.broker.stop(desk.agents, now()).unwrap();
    lost(&mut desk, click("send"), 0);
    let guest = Guest::start(&mut desk.broker, desk.agents);
    let expected = [
        told("agents", visible(true), 0),
        told("agents", click("send"), 0),
    ];
    assert_eq!(desk.takes(&guest, now()), expected);
    // So does a policy that refuses surfaces.
    lost(&mut desk, click("no"), 4);
    let refusing = Policy::open().denying(Capability::Surface);
    desk.broker.set_policy(refusing, now());
    let left = [told("agents", visible(false), 0)];
    assert_eq!(desk.takes(&guest, now()), left);
}

/// The longest texts of one full surface wait, all of them, and some more in another. One that finds
/// no room among them is lost, as one past the number is, and the plugin is told.
#[test]
fn an_act_past_the_share_of_the_acts_is_lost_and_counted() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    desk.place("conversation", SHOWN, now());
    desk.takes(&guest, now());
    let sends = |desk: &mut Desk, name: &str, times: usize| {
        for _ in 0..times {
            desk.does(name, submitted(&long(LONGEST)), now());
        }
    };
    sends(&mut desk, "agents", limits::UI_ACTS);
    let size = |name: &str| name.len() + "draft".len() + LONGEST + ACT_BYTES;
    let held = limits::UI_ACTS * size("agents");
    assert_eq!(desk.broker.acts_bytes(desk.agents), held);
    let more = (ACTS_BYTES - held) / size("conversation");
    assert!((1..limits::UI_ACTS).contains(&more), "{more}");
    sends(&mut desk, "conversation", more + 1);
    desk.does("conversation", click("send"), now());
    let events = desk.takes(&guest, now());
    let lost = |name: &str| -> Vec<u64> {
        let own = events.iter().filter(|event| event.0 == name);
        own.map(|event| event.2).collect()
    };
    assert_eq!(lost("agents"), [0; limits::UI_ACTS]);
    // The one lost is said by the next event of its surface.
    let mut expected = vec![1];
    expected.resize(more + 1, 0);
    assert_eq!(lost("conversation"), expected);
    let last = events.last().map(|event| &event.1);
    assert_eq!(last, Some(&click("send")), "a short one found its room");
}

/// However little room is left, the text that waits last is the one the person wrote last: it takes
/// the place of the one before it, and nothing is lost.
#[test]
fn the_last_text_typed_arrives_however_little_room_is_left() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    desk.place("conversation", SHOWN, now());
    desk.takes(&guest, now());
    let longest = long(LONGEST);
    let size = "conversation".len() + "draft".len() + LONGEST + ACT_BYTES;
    let room = |desk: &Desk| ACTS_BYTES - desk.broker.acts_bytes(desk.agents);
    for _ in 0..limits::UI_ACTS {
        desk.does("agents", submitted(&longest), now());
    }
    while room(&desk) >= size {
        desk.does("conversation", submitted(&longest), now());
    }
    let left = room(&desk);
    let mut text = String::new();
    while text.chars().count() < limits::TEXT_DATA_UNITS {
        text.push_str(&"\u{20ac}".repeat(512));
        desk.does("conversation", typed(&text), now());
    }
    let waits = desk.broker.acts_bytes(desk.agents);
    assert_eq!(waits, ACTS_BYTES - left + size);
    assert!((ACTS_BYTES + 1..=ACTS_BYTES + LONGEST).contains(&waits));
    // One that has no other's place finds none: it is lost, and the next event there says so, though
    // that one happened before it.
    desk.does("conversation", click("send"), now());
    let events = desk.takes(&guest, now());
    let last = told("conversation", typed(&longest), 0);
    assert_eq!(events.last(), Some(&last));
    let mut there = events.iter().filter(|event| event.0 == "conversation");
    assert_eq!(
        there.next(),
        Some(&told("conversation", submitted(&longest), 1))
    );
}

/// What others send it fills the whole share of what waits for a plugin, as it may while the plugin
/// used up its time: what the person does meanwhile waits all the same, and arrives.
#[test]
fn what_other_plugins_send_never_takes_the_room_of_an_act() {
    let others = [("acme.one", 2), ("acme.two", 3)];
    let lists = exposure("service", "agents.list", 1, false, "Lists them.");
    let changed = |(of, _)| consumption(of, "event", "notes.changed", 1, "Follows it.");
    let follows = others.map(changed);
    let mut desk = Desk::with(json!([lists]), json!(follows));
    let guest = desk.in_view();
    let agents = desk.agents;
    let senders = others.map(|(name, n)| {
        let of = installation(name, n);
        let tells = exposure("event", "notes.changed", 1, false, "Tells of news.");
        let asks = consumption(AGENTS, "service", "agents.list", 1, "Shows them.");
        let made = manifest(name, json!([]), json!([tells]), json!([asks]));
        desk.broker
            .install(of.clone(), made, Vec::new(), now())
            .unwrap();
        for (holder, provider, kind, name) in [
            (agents, of.id(), EndpointKind::Event, "notes.changed"),
            (of.id(), agents, EndpointKind::Service, "agents.list"),
        ] {
            let give = Give::Edge {
                provider,
                key: key(kind, name, 1),
                lifetime: Lifetime::UntilRevoked,
            };
            desk.broker.give(holder, give, now()).unwrap();
        }
        of.id()
    });
    let share = DEFAULTS.share_ms() * 1_000;
    desk.broker.charge_installation(agents, share, now());
    let mut senders = senders.map(|of| Guest::start(&mut desk.broker, of));
    // Each as much as it may: a quarter of the share in events, a quarter in calls.
    let whole = [
        250_000,
        250_000,
        250_000,
        250_000,
        PROVIDER_BYTES - 1_000_000,
    ];
    for sender in &mut senders {
        for bytes in whole {
            sender.request(&mut desk.broker, emit("notes.changed", sized(bytes)));
        }
    }
    desk.broker.tick(now());
    for sender in &mut senders {
        for bytes in whole {
            let room = QUEUED_BYTES - desk.broker.queued_bytes(agents) - ITEM_BYTES;
            let input = sized(bytes.min(room));
            let asks = call(AGENTS, CallKind::Service, "agents.list", input);
            sender.request(&mut desk.broker, asks);
        }
    }
    assert_eq!(desk.broker.queued_bytes(agents), QUEUED_BYTES);
    desk.does("agents", click("send"), now());
    assert_eq!(desk.broker.queued_bytes(agents), QUEUED_BYTES);
    assert_eq!(guest.next(&mut desk.broker, now()), None, "throttled");
    let later = at(60_000);
    let frames = std::iter::from_fn(|| guest.next(&mut desk.broker, later));
    let events = frames.filter_map(|frame| match frame {
        ToGuest::Event(Event::Ui(event)) => Some((event.what, event.dropped)),
        _ => None,
    });
    assert_eq!(events.collect::<Vec<_>>(), [(click("send"), 0)]);
}

#[test]
fn a_change_takes_the_place_of_the_last_one() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    for text in ["a", "ab", "abc"] {
        desk.does("agents", typed(text), now());
    }
    assert_eq!(desk.takes(&guest, now()), [told("agents", typed("abc"), 0)]);
    // Taken, it is no longer there to take the place of.
    desk.does("agents", typed("abcd"), now());
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", typed("abcd"), 0)]
    );
}

/// It waits where that one did: what came after it does not go before it.
#[test]
fn a_change_waits_in_the_place_of_the_one_it_replaces() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    desk.does("agents", typed("a"), now());
    let id = guest.request(&mut desk.broker, MethodCall::StorageKeys);
    desk.does("agents", typed("ab"), now());
    let event = desk.takes_one(&guest, now());
    assert_eq!(event, Some(told("agents", typed("ab"), 0)));
    let answer = guest.next(&mut desk.broker, now());
    assert!(matches!(answer, Some(ToGuest::Reply { id: got, .. }) if got == id));
}

/// Nor does the oldest act of a full surface leave for one that takes another's place.
#[test]
fn a_change_in_a_full_surface_loses_nothing() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    let numbers = || (1..limits::UI_ACTS).map(|n| submitted(&n.to_string()));
    for what in numbers() {
        desk.does("agents", what, now());
    }
    desk.does("agents", typed("a"), now());
    desk.does("agents", typed("ab"), now());
    let whole = numbers().chain([typed("ab")]);
    let expected: Vec<Told> = whole.map(|what| told("agents", what, 0)).collect();
    assert_eq!(desk.takes(&guest, now()), expected);
}

/// Or a click would find the text typed after it.
#[test]
fn nothing_is_replaced_across_another_event() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    for what in [typed("a"), click("send"), typed("ab")] {
        desk.does("agents", what, now());
    }
    desk.place("agents", HIDDEN, now());
    desk.place("agents", SHOWN, now());
    desk.does("agents", typed("abc"), now());
    assert_eq!(
        desk.takes(&guest, now()),
        [
            told("agents", typed("a"), 0),
            told("agents", click("send"), 0),
            told("agents", typed("ab"), 0),
            told("agents", visible(true), 0),
            told("agents", typed("abc"), 0),
        ]
    );
}

/// Nor across one in another surface, whose nodes may have the same names.
#[test]
fn an_event_of_another_surface_is_never_replaced() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    desk.place("conversation", SHOWN, now());
    desk.takes(&guest, now());
    for (name, text) in [
        ("agents", "a"),
        ("conversation", "b"),
        ("agents", "ac"),
        ("agents", "acd"),
    ] {
        desk.does(name, typed(text), now());
    }
    assert_eq!(
        desk.takes(&guest, now()),
        [
            told("agents", typed("a"), 0),
            told("conversation", typed("b"), 0),
            told("agents", typed("acd"), 0),
        ]
    );
}

#[test]
fn a_click_is_never_replaced() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    let acts = [click("send"), click("send"), submitted("a"), submitted("a")];
    for what in acts.clone() {
        desk.does("agents", what, now());
    }
    let events = desk.takes(&guest, now());
    assert_eq!(events, acts.map(|what| told("agents", what, 0)));
}

/// Without it a plugin would stay blank: it waits once, says how things are now, and no number
/// of acts pushes it out.
#[test]
fn being_shown_is_never_dropped_and_waits_once() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    desk.place("agents", HIDDEN, now());
    desk.place("agents", SHOWN, now());
    for _ in 0..limits::UI_ACTS * 2 {
        desk.does("agents", click("send"), now());
    }
    let events = desk.takes(&guest, now());
    assert_eq!(events.len(), limits::UI_ACTS + 1);
    let lost = u64::try_from(limits::UI_ACTS).unwrap();
    assert_eq!(events.first(), Some(&told("agents", visible(true), lost)));
    // Saying where it is once more tells the plugin nothing.
    desk.place("agents", SHOWN, now());
    assert_eq!(desk.takes(&guest, now()), []);
    for placement in [HIDDEN, SHOWN, HIDDEN] {
        desk.place("agents", placement, now());
    }
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(false), 0)]
    );
}

/// Each surface for itself, though another waits to be told of.
#[test]
fn each_surface_is_told_that_it_came_into_view() {
    let mut desk = Desk::new();
    let guest = Guest::start(&mut desk.broker, desk.agents);
    desk.place("agents", SHOWN, now());
    desk.place("conversation", SHOWN, now());
    assert_eq!(
        desk.takes(&guest, now()),
        [
            told("agents", visible(true), 0),
            told("conversation", visible(true), 0),
        ]
    );
}

#[test]
fn an_act_without_room_is_lost_and_nothing_leaves_for_it() {
    let file = Desk::new().file();
    let act = |name: &str, what: UiHappened| {
        let act = file.act(&what, 1, 0);
        Happened::act(surface(name), what, &act, now().monotonic)
    };
    let mut outbox = Outbox::default();
    // As many as may wait in `one`, the first a short one; then more of the longest in `two`, and
    // a text there that leaves a single byte.
    assert_eq!(outbox.act(act("one", click("send"))), 0);
    for _ in 1..limits::UI_ACTS {
        assert_eq!(outbox.act(act("one", submitted(&long(LONGEST)))), 0);
    }
    let left = |outbox: &Outbox| {
        let taken = outbox.acts_bytes() + "two".len() + "draft".len() + ACT_BYTES;
        ACTS_BYTES - taken
    };
    while left(&outbox) > LONGEST {
        assert_eq!(outbox.act(act("two", submitted(&long(LONGEST)))), 0);
    }
    let most = left(&outbox);
    assert_eq!(outbox.act(act("two", typed(&long(most - 1)))), 0);
    assert_eq!(outbox.acts_bytes(), ACTS_BYTES - 1);
    // A later text needs only what it adds.
    assert_eq!(outbox.act(act("two", typed(&long(most)))), 0);
    assert_eq!(outbox.acts_bytes(), ACTS_BYTES);
    // It has its place also when there is no room for all of it.
    assert_eq!(outbox.act(act("two", typed(&long(most + 1)))), 0);
    assert_eq!(outbox.acts_bytes(), ACTS_BYTES + 1);
    assert_eq!(outbox.act(act("two", typed(&long(most)))), 0);
    assert_eq!(outbox.acts_bytes(), ACTS_BYTES);
    // One that takes no other's place is lost itself.
    assert_eq!(outbox.act(act("two", click("send"))), 1);
    // Nor does the oldest leave for one that would not fit even then.
    assert_eq!(outbox.act(act("one", submitted(&long(LONGEST)))), 1);
    assert_eq!(outbox.acts_bytes(), ACTS_BYTES);
    assert_eq!(outbox.act(act("one", click("gone"))), 1, "in its room");
    assert_eq!(outbox.acts_bytes(), ACTS_BYTES);
    assert_eq!(outbox.bytes(), 0, "in a share of their own");
    let acts: Vec<UiHappened> = outbox
        .into_left()
        .0
        .into_iter()
        .map(|act| act.what)
        .collect();
    assert_eq!(acts.first(), Some(&submitted(&long(LONGEST))));
    let last = [typed(&long(most)), click("gone")];
    assert!(acts.ends_with(&last), "and after the text that stayed");
}

/// What waits of it counts until it is taken, whichever instance runs, among the acts and not among
/// what others send.
#[test]
fn a_waiting_text_counts_among_the_acts_of_the_plugin() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    assert_eq!(desk.broker.acts_bytes(desk.agents), 0);
    desk.does("agents", submitted(&"x".repeat(4_000)), now());
    let size = "agents".len() + "draft".len() + 4_000 + ACT_BYTES;
    assert_eq!(desk.broker.acts_bytes(desk.agents), size);
    assert_eq!(desk.broker.queued_bytes(desk.agents), 0);
    // Its instance ends: it still waits, and still counts, until another took it.
    guest.raw(&mut desk.broker, "{}");
    assert_eq!(desk.broker.instance_of(desk.agents), None);
    assert_eq!(desk.broker.acts_bytes(desk.agents), size);
    let again = Guest::start(&mut desk.broker, desk.agents);
    let events = [
        told("agents", visible(true), 0),
        told("agents", submitted(&"x".repeat(4_000)), 0),
    ];
    assert_eq!(desk.takes(&again, now()), events);
    assert_eq!(desk.broker.acts_bytes(desk.agents), 0);
}

// ---- The order ----------------------------------------------------------------------------

/// What the person did waits in the order of everything else: the answers before and after it, and
/// then what other plugins tell.
#[test]
fn what_the_person_did_leaves_in_the_order_it_came() {
    let follows = consumption(STORE, "event", "store.changed", 1, "Follows notes.");
    let mut desk = Desk::with(json!([]), json!([follows]));
    let store = installation(STORE, 2);
    desk.broker
        .install(store.clone(), store_manifest(), Vec::new(), now())
        .unwrap();
    let give = Give::Edge {
        provider: store.id(),
        key: key(EndpointKind::Event, "store.changed", 1),
        lifetime: Lifetime::UntilRevoked,
    };
    desk.broker.give(desk.agents, give, now()).unwrap();
    let mut guest = desk.in_view();
    let mut store = Guest::start(&mut desk.broker, store.id());
    store.request(&mut desk.broker, emit("store.changed", json!(1)));
    desk.broker.tick(now());
    guest.request(&mut desk.broker, MethodCall::StorageKeys);
    desk.does("agents", click("send"), now());
    guest.request(&mut desk.broker, MethodCall::StorageKeys);
    let frames = guest.frames(&mut desk.broker);
    let name = |frame: &ToGuest| match frame {
        ToGuest::Reply { .. } => "answer",
        ToGuest::Event(Event::Ui(_)) => "act",
        ToGuest::Event(_) => "event",
        _ => "other",
    };
    let order: Vec<&str> = frames.iter().map(name).collect();
    assert_eq!(order, ["answer", "act", "answer", "event"]);
}

// ---- What an act is about -----------------------------------------------------------------

#[test]
fn an_event_for_a_closed_surface_is_ignored() {
    let mut desk = Desk::new();
    desk.does("agents", click("send"), now());
    assert_eq!(desk.broker.instance_of(desk.agents), None, "not open");
    let guest = desk.in_view();
    desk.place("conversation", SHOWN, now());
    desk.takes(&guest, now());
    desk.does("agents", click("send"), now());
    desk.does("conversation", click("send"), now());
    desk.place("agents", CLOSED, now());
    desk.does("agents", click("send"), now());
    // What waited goes with the surface: only that it left is told.
    assert_eq!(
        desk.takes(&guest, now()),
        [
            told("conversation", click("send"), 0),
            told("agents", visible(false), 0),
        ]
    );
    desk.place("agents", SHOWN, now());
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(true), 0)]
    );
}

/// It opens again before its plugin looked, or before another instance started: what the person
/// did before it closed is over all the same, whoever closed it.
#[test]
fn what_was_done_before_it_closed_is_not_told_once_it_opens_again() {
    let kind = Capability::Panel;
    let by_the_host = |desk: &mut Desk| {
        let panel = Subject::Capability(kind);
        desk.broker.revoke(desk.agents, &panel, now()).unwrap();
        desk.allow(desk.agents, kind, Lifetime::UntilRevoked, now());
        assert_eq!(names(&desk.changes(now())), ["closed agents"]);
    };
    for (host, ends) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut desk = Desk::new();
        let mut guest = desk.in_view();
        desk.does("agents", click("send"), now());
        if ends {
            guest.raw(&mut desk.broker, "{}");
        }
        if host {
            by_the_host(&mut desk);
        } else {
            desk.place("agents", CLOSED, now());
        }
        desk.place("agents", SHOWN, now());
        if ends {
            guest = Guest::start(&mut desk.broker, desk.agents);
        }
        let events = desk.takes(&guest, now());
        let shown = [told("agents", visible(true), 0)];
        assert_eq!(events, shown, "by the host: {host}; it ended: {ends}");
    }
}

/// While the person keeps a plugin from running, what they do there is nothing to it: later it is
/// told neither of that nor that something was lost.
#[test]
fn what_happens_while_a_plugin_may_not_run_is_not_told() {
    let mut desk = Desk::new();
    desk.in_view();
    desk.broker.pause(desk.agents, now()).unwrap();
    lost(&mut desk, click("send"), 3);
    desk.broker.resume(desk.agents).unwrap();
    let guest = Guest::start(&mut desk.broker, desk.agents);
    let events = desk.takes(&guest, now());
    assert_eq!(events, [told("agents", visible(true), 0)]);
}

#[test]
fn closing_a_shown_surface_says_so_once() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    desk.place("agents", CLOSED, now());
    desk.place("agents", CLOSED, now());
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(false), 0)]
    );
    // One that was out of view closes without a word: the plugin knows it is not seen.
    desk.place("agents", HIDDEN, now());
    desk.place("agents", CLOSED, now());
    assert_eq!(desk.takes(&guest, now()), []);
}

/// It closed with acts waiting, and more were lost before: that is still told, with the next
/// event of the surface.
#[test]
fn closing_keeps_the_count_of_what_was_lost() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    for _ in 0..limits::UI_ACTS + 2 {
        desk.does("agents", click("send"), now());
    }
    desk.place("agents", CLOSED, now());
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", visible(false), 2)]
    );
}

#[test]
fn an_event_for_a_node_that_is_gone_is_ignored() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    for what in [click("no"), click("draft"), click("chats")] {
        desk.does("agents", what.clone(), now());
        assert_eq!(desk.takes(&guest, now()), [], "{what:?}");
    }
    desk.does("agents", click("send"), now());
    desk.does("agents", typed("a"), now());
    // The tree the person acted on is replaced before the plugin takes the click.
    let view = json!({"kind": "textField", "key": "draft", "label": {"text": "agents.send"}});
    let draws = render("agents", view);
    let (events, answer) = desk.ask_past(&mut guest, draws, now());
    assert_eq!(events, [told("agents", typed("a"), 0)], "and not counted");
    assert_eq!(answer, Ok(json!(null)));
}

/// A button that is off, or that went off meanwhile, gives nothing: what the person asked for
/// twice is not done twice.
#[test]
fn an_act_on_a_button_that_went_off_is_ignored() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    let busy = |on: bool| values_of(vec![("busy", Some(SourceValue::Flag(on)))]);
    desk.does("agents", click("send"), now());
    desk.does("agents", click("send"), now());
    let first = desk.takes_one(&guest, now());
    assert_eq!(first, Some(told("agents", click("send"), 0)));
    assert_eq!(
        desk.ask_past(&mut guest, busy(true), now()),
        (vec![], Ok(json!(null)))
    );
    // Off, nor does one more reach it; what a control holds does, and the next once it is on.
    desk.does("agents", click("send"), now());
    desk.does("agents", typed("a"), now());
    assert_eq!(desk.takes(&guest, now()), [told("agents", typed("a"), 0)]);
    assert_eq!(desk.ask(&mut guest, busy(false), now()), Ok(json!(null)));
    desk.does("agents", click("send"), now());
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", click("send"), 0)]
    );
}

/// An act names a node of a surface, or the status item and no node; and that a surface came
/// into view is the broker's to say, from where the interface placed it.
#[test]
fn only_the_status_item_is_activated_without_a_node() {
    let mut desk = Desk::new();
    desk.does("status", click("send"), now());
    desk.does("status", visible(true), now());
    desk.does("none", item(), now());
    assert_eq!(desk.broker.instance_of(desk.agents), None);
    desk.does("status", item(), now());
    let guest = Guest::start(&mut desk.broker, desk.agents);
    assert_eq!(desk.takes(&guest, now()), [told("status", item(), 0)]);
    desk.place("agents", SHOWN, now());
    desk.takes(&guest, now());
    desk.does("agents", item(), now());
    desk.does("agents", visible(false), now());
    desk.does("status", visible(true), now());
    assert_eq!(desk.takes(&guest, now()), []);
}

/// A row's node is named by its list and its row too.
#[test]
fn an_act_in_a_row_finds_its_node() {
    let mut desk = Desk::new();
    let guest = desk.drawn();
    let name = |text: &str| NodeKey::parse(text).unwrap();
    let pin = |row: &str| UiHappened::Activate {
        target: Some(Target::in_row(name("chats"), name(row), name("pin"))),
    };
    desk.does("agents", pin("c2"), now());
    desk.does("agents", pin("c1"), now());
    desk.does("agents", click("pin"), now());
    assert_eq!(desk.takes(&guest, now()), [told("agents", pin("c1"), 0)]);
}

// ---- What another run drew ----------------------------------------------------------------

/// A run draws its first trees knowing nothing of what the person did before them: an act that
/// starts a plugin is told whatever these hold, or starting it would lose the act.
#[test]
fn the_act_that_starts_a_plugin_reaches_it_whatever_its_first_tree_holds() {
    let bare = || {
        render(
            "agents",
            json!({"kind": "text", "text": {"data": "Starting"}}),
        )
    };
    // On the view file: the person stopped the plugin, and then clicks.
    let mut desk = Desk::new();
    desk.in_view();
    desk.broker.stop(desk.agents, now()).unwrap();
    desk.does("agents", click("send"), now());
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    let shown = desk.takes_one(&guest, now());
    assert_eq!(shown, Some(told("agents", visible(true), 0)));
    let (events, answer) = desk.ask_past(&mut guest, bare(), now());
    assert_eq!(answer, Ok(json!(null)));
    assert_eq!(events, [told("agents", click("send"), 0)]);

    // On what an earlier run drew, before the new one drew and after it, while the interface
    // still shows the earlier tree.
    let mut desk = Desk::new();
    let ended = desk.drawn();
    let earlier = desk.screens[&surface("agents")].clone();
    ended.raw(&mut desk.broker, "{}");
    desk.did_on(&earlier, "agents", click("send"), 0, now());
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    let shown = desk.takes_one(&guest, now());
    assert_eq!(shown, Some(told("agents", visible(true), 0)));
    let (events, answer) = desk.ask_past(&mut guest, bare(), now());
    assert_eq!(answer, Ok(json!(null)));
    assert_eq!(events, [told("agents", click("send"), 0)]);
    desk.did_on(&earlier, "agents", click("send"), 0, now());
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", click("send"), 0)]
    );
    // Once the interface shows the new run's tree, an act is about that one.
    assert_eq!(names(&desk.changes(now())), ["tree agents"]);
    desk.does("agents", click("send"), now());
    assert_eq!(desk.takes(&guest, now()), []);

    // Nor does a value the new run sets first take the act away, though it turns that button off.
    let mut desk = Desk::new();
    let ended = desk.drawn();
    desk.does("agents", click("send"), now());
    ended.raw(&mut desk.broker, "{}");
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    let shown = desk.takes_one(&guest, now());
    assert_eq!(shown, Some(told("agents", visible(true), 0)));
    let busy = values_of(vec![("busy", Some(SourceValue::Flag(true)))]);
    let (events, answer) = desk.ask_past(&mut guest, busy, now());
    assert_eq!(answer, Ok(json!(null)));
    assert_eq!(events, [told("agents", click("send"), 0)]);
}

/// The interface may still show what the plugin drew before the person stopped it: an act there
/// starts nothing and is told to nobody, before the new run drew and after it.
#[test]
fn an_act_on_a_tree_that_was_cleared_is_told_to_nobody() {
    let mut desk = Desk::new();
    desk.drawn();
    let earlier = desk.screens[&surface("agents")].clone();
    desk.broker.stop(desk.agents, now()).unwrap();
    let acts = |desk: &mut Desk| desk.did_on(&earlier, "agents", click("send"), 0, now());
    acts(&mut desk);
    assert_eq!(desk.broker.instance_of(desk.agents), None);
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    let shown = desk.takes(&guest, now());
    assert_eq!(shown, [told("agents", visible(true), 0)]);
    acts(&mut desk);
    let drawn = desk.ask(&mut guest, draw("agents", ""), now());
    assert_eq!(drawn, Ok(json!(null)));
    acts(&mut desk);
    assert_eq!(desk.takes(&guest, now()), []);
    assert_eq!(names(&desk.changes(now())), ["cleared", "tree agents"]);
    desk.does("agents", click("send"), now());
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", click("send"), 0)]
    );
}

/// Nor what an earlier edition of the plugin showed, whose names mean nothing to this one: a tree
/// it drew, its view file, its status item. What the person does once the interface knows of the
/// new one is told, and nothing was lost.
#[test]
fn an_act_on_what_an_earlier_edition_showed_is_told_to_nobody() {
    let mut desk = Desk::new();
    desk.drawn();
    let earlier = [desk.screens[&surface("agents")].clone(), desk.file()];
    desk.update((&["conversation"], &["agents"]));
    desk.gives_tables();
    let acts = |desk: &mut Desk| {
        for screen in &earlier {
            desk.did_on(screen, "agents", click("send"), 0, now());
            desk.did_on(screen, "status", item(), 0, now());
        }
    };
    acts(&mut desk);
    assert_eq!(desk.broker.instance_of(desk.agents), None);
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    let shown = desk.takes(&guest, now());
    assert_eq!(shown, [told("agents", visible(true), 0)]);
    acts(&mut desk);
    let drawn = desk.ask(&mut guest, draw("agents", ""), now());
    assert_eq!(drawn, Ok(json!(null)));
    acts(&mut desk);
    assert_eq!(desk.takes(&guest, now()), []);
    assert_eq!(names(&desk.changes(now())), ["cleared", "tree agents"]);
    desk.does("agents", click("send"), now());
    desk.does("status", item(), now());
    assert_eq!(
        desk.takes(&guest, now()),
        [told("agents", click("send"), 0), told("status", item(), 0)]
    );
}

// ---- What the person types ----------------------------------------------------------------

/// What the text field `draft` is to hold in the interface, by the contract's rule: the value of a
/// tree is applied when the field appears and when its revision is another one. The control that
/// does so is no code yet: this stands for it, and shows that what the host gives is enough.
#[derive(Default)]
struct Field {
    revision: Option<u64>,
    text: String,
}

impl Field {
    /// The interface takes what the plugins changed, and shows the panel's latest tree.
    fn takes(&mut self, desk: &mut Desk) {
        desk.changes(now());
        let screen = &desk.screens[&surface("agents")];
        let Content::TextField(field) = screen.tree.find(&node("draft")).unwrap().content() else {
            panic!("no text field");
        };
        if self.revision != Some(field.revision) {
            self.revision = Some(field.revision);
            field.value.raw().clone_into(&mut self.text);
        }
    }

    /// The person writes until the field holds `text`.
    fn holds(&mut self, desk: &mut Desk, text: &str) {
        text.clone_into(&mut self.text);
        desk.does("agents", typed(text), now());
    }
}

/// The plugin answers each text with a tree, as one that draws after every event does, and its
/// answer to an older text arrives while the person goes on typing: nothing typed is taken back,
/// and everything typed is told. A field the plugin sets itself, with another revision, holds
/// what the plugin gave, and a text typed before that is told no more.
#[test]
fn an_older_answer_never_takes_back_what_was_typed_since() {
    let draws = |note: &str, value: &str, revision: u64| {
        let mut view = board(note, revision);
        view["children"][1]["value"] = json!(value);
        render("agents", view)
    };
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    let mut field = Field::default();
    field.takes(&mut desk);
    field.holds(&mut desk, "h");
    let event = desk.takes_one(&guest, now());
    assert_eq!(event, Some(told("agents", typed("h"), 0)));
    // The person goes on while the plugin draws what it heard of.
    field.holds(&mut desk, "he");
    field.holds(&mut desk, "hel");
    let (events, answer) = desk.ask_past(&mut guest, draws("heard h", "h", 0), now());
    assert_eq!(answer, Ok(json!(null)));
    field.takes(&mut desk);
    assert_eq!(field.text, "hel", "nothing is taken back");
    assert_eq!(events, [told("agents", typed("hel"), 0)], "nothing is lost");
    // Sent: the plugin empties the field. What was typed before that says nothing any more.
    field.holds(&mut desk, "hello");
    let sent = desk.ask_past(&mut guest, draws("sent", "", 1), now());
    assert_eq!(sent, (vec![], Ok(json!(null))));
    field.takes(&mut desk);
    assert_eq!(field.text, "");
    field.holds(&mut desk, "a");
    assert_eq!(desk.takes(&guest, now()), [told("agents", typed("a"), 0)]);
}

/// Not the neighbour with a surface of the same name, and not a log.
#[test]
fn what_the_person_typed_reaches_its_plugin_alone() {
    let mut desk = Desk::new();
    let manifest = drawing("acme.notes", (&["conversation"], &[]), json!([]), json!([]));
    let notes = desk.install(installation("acme.notes", 8), manifest);
    let name = surface("conversation");
    desk.broker.place(notes, &name, SHOWN, now()).unwrap();
    desk.place("conversation", SHOWN, now());
    let neighbour = Guest::start(&mut desk.broker, notes);
    let guest = Guest::start(&mut desk.broker, desk.agents);
    neighbour.frames(&mut desk.broker);
    guest.frames(&mut desk.broker);
    let secret = "correct horse battery";
    desk.does("conversation", typed(secret), now());
    assert_eq!(neighbour.frames(&mut desk.broker), []);
    let waits = format!("{:?}", desk.broker.instances);
    assert!(!waits.contains(secret), "what waits is not written out");
    assert_eq!(
        desk.takes(&guest, now()),
        [told("conversation", typed(secret), 0)]
    );
    for id in [desk.agents, notes] {
        let mut log = desk.broker.log(id);
        assert!(log.all(|line| !line.raw().contains(secret)));
    }
    let answer: Result<Value, ReplyError> = Ok(json!([]));
    let mut guest = guest;
    let keys = desk.ask(&mut guest, MethodCall::StorageKeys, now());
    assert_eq!(keys, answer, "nor kept for it");
}
