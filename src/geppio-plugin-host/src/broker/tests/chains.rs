//! Call chains: a protected endpoint reached through an intermediary, the residual of a
//! plugin that answers first and calls later, cycles, depth, and an event's chain.

use geppio_plugin_api::protocol::{DenyReason, Event, MethodCall, ReplyError, ToGuest};
use geppio_plugin_api::{CallKind, EndpointKind};
use serde_json::json;

use super::*;
use crate::broker::MAX_CHAIN;

/// The other plugin calls the reader's `reader.list`; the reader, while serving it, calls the
/// store's protected `store.put`.
fn forwarded(put_granted: bool) -> (World<MemoryDisk>, Guest, Guest, Guest) {
    let mut w = world(true);
    w.grant(w.reader, w.store, EndpointKind::Command, "store.put");
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.grant(w.other, w.reader, EndpointKind::Service, "reader.list");
    if put_granted {
        w.grant(w.other, w.store, EndpointKind::Command, "store.put");
    }
    let reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let other = Guest::start(&mut w.broker, w.other);
    (w, reader, store, other)
}

#[test]
fn a_chained_call_to_a_protected_endpoint_needs_every_plugins_own_grant() {
    let (mut w, mut reader, store, mut other) = forwarded(false);
    let asked = other.request(
        &mut w.broker,
        call(READER, CallKind::Service, "reader.list", json!({})),
    );
    let (served, _) = reader.call(&mut w.broker);
    let put = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(1)),
    );
    assert_eq!(
        reader.reply(&mut w.broker, put),
        Err(ReplyError::Denied(DenyReason::Chain)),
        "the other plugin holds no grant of its own for store.put"
    );
    assert!(store.frames(&mut w.broker).is_empty());
    // An unprotected endpoint is reached through the same chain.
    let get = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    let (call_id, _) = store.call(&mut w.broker);
    store.answer(&mut w.broker, call_id, json!("note"));
    assert!(reader.reply(&mut w.broker, get).is_ok());
    reader.answer(&mut w.broker, served, json!(["note"]));
    assert!(other.reply(&mut w.broker, asked).is_ok());

    let (mut w, mut reader, store, mut other) = forwarded(true);
    other.request(
        &mut w.broker,
        call(READER, CallKind::Service, "reader.list", json!({})),
    );
    reader.call(&mut w.broker);
    reader.request(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(1)),
    );
    let (_, delivered) = store.call(&mut w.broker);
    assert_eq!(
        delivered.caller,
        plugin(READER),
        "the provider sees only its immediate caller"
    );
}

/// Answering the call first does not take its caller out of what the deputy does in that
/// turn: a call's slice holds until the next delivery. What is not caught, as stated, is a plugin
/// that acts later, on an unrelated delivery (here its own timer).
#[test]
fn answering_first_is_caught_in_the_same_turn_and_a_later_unrelated_delivery_is_the_residual() {
    let (mut w, mut reader, store, mut other) = forwarded(false);
    let timer = geppio_plugin_api::protocol::MethodCall::TimerSet {
        name: geppio_plugin_api::Name::parse("tick.later").unwrap(),
        after_ms: 1_000,
        every_ms: None,
    };
    let set = reader.request(&mut w.broker, timer);
    assert!(reader.reply(&mut w.broker, set).is_ok());
    let asked = other.request(
        &mut w.broker,
        call(READER, CallKind::Service, "reader.list", json!({})),
    );
    let (served, _) = reader.call(&mut w.broker);
    // In the call's turn: the answer, then the protected call with the caller's input.
    reader.answer(&mut w.broker, served, json!([]));
    let put = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(1)),
    );
    assert!(other.reply(&mut w.broker, asked).is_ok());
    assert_eq!(
        reader.reply(&mut w.broker, put),
        Err(ReplyError::Denied(DenyReason::Chain)),
        "the call it answered is still what it handles"
    );
    assert!(store.frames(&mut w.broker).is_empty());
    // Later, on its own timer: the residual, as documented.
    w.broker.tick(now().after(1_000));
    let frames = reader.frames(&mut w.broker);
    assert!(matches!(
        frames.as_slice(),
        [ToGuest::Event(Event::Timer { .. })]
    ));
    reader.request(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(1)),
    );
    assert_eq!(
        store.frames(&mut w.broker).len(),
        1,
        "delivered: the residual"
    );
}

#[test]
fn what_a_deputy_does_once_a_request_made_while_serving_is_answered_carries_the_caller() {
    let (mut w, mut reader, store, mut other) = forwarded(false);
    let asked = other.request(
        &mut w.broker,
        call(READER, CallKind::Service, "reader.list", json!({})),
    );
    let (served, _) = reader.call(&mut w.broker);
    let read = geppio_plugin_api::protocol::MethodCall::StorageGet { key: skey("k") };
    let read = reader.request(&mut w.broker, read);
    reader.answer(&mut w.broker, served, json!([]));
    assert!(other.reply(&mut w.broker, asked).is_ok());
    // The reply to `read` carries the chain it was made under: the other plugin's.
    let next = w.broker.next_frame(reader.id, now()).unwrap();
    assert!(matches!(ToGuest::decode(&next).unwrap(), ToGuest::Reply { id, .. } if id == read));
    let put = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(1)),
    );
    assert_eq!(
        reader.reply(&mut w.broker, put),
        Err(ReplyError::Denied(DenyReason::Chain))
    );
    assert!(store.frames(&mut w.broker).is_empty());
}

/// `store.put`, which each plugin of a chain needs its own grant for.
fn put() -> MethodCall {
    call(STORE, CallKind::Command, "store.put", json!(1))
}

/// What the deputy asks for a caller may wait in it for the pace, and come after the answer to that
/// caller, here in the delivery of the deputy's own timer. It names the delivery of the call, so it
/// still carries the caller; what the timer asks beside it carries nobody.
#[test]
fn a_request_that_waited_carries_the_caller_it_was_made_for() {
    let (mut w, mut reader, store, mut other) = forwarded(false);
    let timer = super::lab::timer("tick.later", 1_000, None);
    let set = reader.request(&mut w.broker, timer);
    assert!(reader.reply(&mut w.broker, set).is_ok());
    let asked = other.request(
        &mut w.broker,
        call(READER, CallKind::Service, "reader.list", json!({})),
    );
    let (served, _) = reader.call(&mut w.broker);
    reader.holds(&mut w.broker, 1);
    reader.answer(&mut w.broker, served, json!([]));
    let answered = other.reply(&mut w.broker, asked);
    assert!(answered.is_ok(), "what waits is nothing to its caller");

    w.broker.tick(now().after(1_000));
    let event = reader.next(&mut w.broker, now());
    assert!(matches!(event, Some(ToGuest::Event(Event::Timer { .. }))));
    let waited = reader.request_held(&mut w.broker, 1, put());
    assert!(store.frames(&mut w.broker).is_empty());
    reader.request(&mut w.broker, put());
    assert_eq!(store.frames(&mut w.broker).len(), 1, "the timer's own");
    assert_eq!(
        reader.reply(&mut w.broker, waited),
        Err(ReplyError::Denied(DenyReason::Chain))
    );
}

/// The other way round: what a plugin asked by itself goes out in the delivery of the store's
/// event, and the store is not in its chain for that. Without the number it would call the store
/// back.
#[test]
fn a_request_that_waited_carries_nobody_for_the_delivery_that_lets_it_go() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let mut store = Guest::start(&mut w.broker, w.store);
    reader.holds(&mut w.broker, 1);
    let told = store.request(&mut w.broker, emit("store.changed", json!(1)));
    assert!(store.reply(&mut w.broker, told).is_ok());
    w.broker.tick(now());
    let event = reader.next(&mut w.broker, now());
    assert!(matches!(
        event,
        Some(ToGuest::Event(Event::Endpoint { .. }))
    ));

    let get = || call(STORE, CallKind::Service, "store.get", json!(1));
    let of_the_event = reader.request(&mut w.broker, get());
    assert!(store.frames(&mut w.broker).is_empty());
    reader.request_held(&mut w.broker, 1, get());
    assert_eq!(store.frames(&mut w.broker).len(), 1, "its own");
    assert_eq!(
        reader.reply(&mut w.broker, of_the_event),
        Err(ReplyError::Denied(DenyReason::Chain))
    );
}

/// A number takes nobody out of a chain. The caller of a call that is not answered as the request
/// comes is in it, though the delivery it names was the plugin's own.
#[test]
fn a_request_that_waited_carries_the_calls_not_answered_as_it_comes() {
    let (mut w, mut reader, store, mut other) = forwarded(false);
    reader.holds(&mut w.broker, 1);
    other.request(
        &mut w.broker,
        call(READER, CallKind::Service, "reader.list", json!({})),
    );
    reader.call(&mut w.broker);
    let waited = reader.request_held(&mut w.broker, 1, put());
    assert_eq!(
        reader.reply(&mut w.broker, waited),
        Err(ReplyError::Denied(DenyReason::Chain))
    );
    assert!(store.frames(&mut w.broker).is_empty());
}

/// Nor does one that stands for several deliveries: its requests carry whom any of them did.
#[test]
fn a_number_said_in_two_deliveries_carries_the_callers_of_both() {
    let (mut w, mut reader, store, mut other) = forwarded(false);
    reader.holds(&mut w.broker, 1);
    let asked = other.request(
        &mut w.broker,
        call(READER, CallKind::Service, "reader.list", json!({})),
    );
    let (served, _) = reader.call(&mut w.broker);
    reader.holds(&mut w.broker, 1);
    reader.answer(&mut w.broker, served, json!([]));
    assert!(other.reply(&mut w.broker, asked).is_ok());
    let waited = reader.request_held(&mut w.broker, 1, put());
    assert_eq!(
        reader.reply(&mut w.broker, waited),
        Err(ReplyError::Denied(DenyReason::Chain))
    );
    assert!(store.frames(&mut w.broker).is_empty());
}

/// Plugins `acme.p0` … `acme.p<n-1>`, each consuming `link.next` of the next one, every edge
/// granted, all started.
fn line(n: usize, back: bool) -> (Broker<MemoryDisk>, Vec<Guest>) {
    let mut broker: Broker<MemoryDisk> = Broker::new(setup(Policy::open()));
    let name = |i: usize| format!("acme.p{i}");
    for i in 0..n {
        let mut consumes = vec![];
        if i + 1 < n {
            consumes.push(consumption(
                &name(i + 1),
                "service",
                "link.next",
                1,
                "Passes it on.",
            ));
        }
        if back && i == 1 {
            consumes.push(consumption(
                &name(0),
                "service",
                "link.next",
                1,
                "Goes back.",
            ));
        }
        let exposes = json!([exposure(
            "service",
            "link.next",
            1,
            false,
            "Takes the next step."
        )]);
        let made = manifest(
            &name(i),
            json!([]),
            exposes,
            serde_json::Value::Array(consumes),
        );
        broker
            .install(
                installation(&name(i), 10 + i as u8),
                made,
                Vec::new(),
                now(),
            )
            .unwrap();
    }
    let id = |i: usize| installation(&name(i), 10 + i as u8).id();
    let mut give = |holder: usize, provider: usize| {
        let give = Give::Edge {
            provider: id(provider),
            key: crate::fixtures::key(EndpointKind::Service, "link.next", 1),
            lifetime: Lifetime::UntilRevoked,
        };
        broker.give(id(holder), give, now()).unwrap();
    };
    for i in 0..n.saturating_sub(1) {
        give(i, i + 1);
    }
    if back {
        give(1, 0);
    }
    let guests = (0..n).map(|i| Guest::start(&mut broker, id(i))).collect();
    (broker, guests)
}

#[test]
fn a_cycle_is_refused() {
    let (mut broker, mut guests) = line(2, true);
    guests[0].request(
        &mut broker,
        call("acme.p1", CallKind::Service, "link.next", json!(0)),
    );
    guests[1].call(&mut broker);
    let back = guests[1].request(
        &mut broker,
        call("acme.p0", CallKind::Service, "link.next", json!(1)),
    );
    assert_eq!(
        guests[1].reply(&mut broker, back),
        Err(ReplyError::Denied(DenyReason::Chain))
    );
}

#[test]
fn a_chain_of_eight_plugins_goes_no_further() {
    let (mut broker, mut guests) = line(MAX_CHAIN + 2, false);
    for i in 0..MAX_CHAIN {
        let next = format!("acme.p{}", i + 1);
        let id = guests[i].request(
            &mut broker,
            call(&next, CallKind::Service, "link.next", json!(i)),
        );
        assert!(
            guests[i].frames(&mut broker).is_empty(),
            "step {i} with a chain of {i}: {id:?} went out"
        );
        guests[i + 1].call(&mut broker);
    }
    let last = format!("acme.p{}", MAX_CHAIN + 1);
    let id = guests[MAX_CHAIN].request(
        &mut broker,
        call(&last, CallKind::Service, "link.next", json!(0)),
    );
    assert_eq!(
        guests[MAX_CHAIN].reply(&mut broker, id),
        Err(ReplyError::Denied(DenyReason::Chain)),
        "a chain of eight plugins"
    );
}

#[test]
fn an_event_being_handled_is_part_of_the_chain_until_the_next_delivery_and_its_replies_carry_it() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let mut store = Guest::start(&mut w.broker, w.store);
    let timer = geppio_plugin_api::protocol::MethodCall::TimerSet {
        name: geppio_plugin_api::Name::parse("tick.later").unwrap(),
        after_ms: 1_000,
        every_ms: None,
    };
    let set = reader.request(&mut w.broker, timer);
    assert!(reader.reply(&mut w.broker, set).is_ok());
    let emitted = store.request(&mut w.broker, emit("store.changed", json!({"n": 1})));
    assert!(store.reply(&mut w.broker, emitted).is_ok());
    w.broker.tick(now());
    let bytes = w.broker.next_frame(reader.id, now()).unwrap();
    assert!(matches!(
        ToGuest::decode(&bytes).unwrap(),
        ToGuest::Event(_)
    ));
    // While handling the store's event, calling the store again is a cycle, until the next
    // frame is taken for the reader: nothing else closes it.
    let first = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    let second = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(2)),
    );
    let chain = Err(ReplyError::Denied(DenyReason::Chain));
    let next = w.broker.next_frame(reader.id, now()).unwrap();
    assert_eq!(
        ToGuest::decode(&next).unwrap(),
        ToGuest::Reply {
            id: first,
            outcome: chain.clone()
        }
    );
    // The reply to a request made while handling the event carries the event's chain: what
    // the reader does once it awaited it is still part of the event.
    let third = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(3)),
    );
    assert_eq!(
        reader.frames(&mut w.broker),
        vec![
            ToGuest::Reply {
                id: second,
                outcome: chain.clone()
            },
            ToGuest::Reply {
                id: third,
                outcome: chain
            },
        ]
    );
    // A delivery that carries no chain closes it: the timer set before the event.
    w.broker.tick(now().after(1_000));
    let bytes = w.broker.next_frame(reader.id, now()).unwrap();
    assert!(matches!(
        ToGuest::decode(&bytes).unwrap(),
        ToGuest::Event(Event::Timer { .. })
    ));
    let fourth = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(4)),
    );
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "{fourth:?} went out"
    );
    assert_eq!(store.frames(&mut w.broker).len(), 1);
}

/// How the other plugin stops waiting for the reader's call.
#[derive(Clone, Copy, Debug)]
enum Gone {
    Cancelled,
    TimedOut,
    Ended,
    Revoked,
}

/// A caller that stops waiting does not leave the chain of the plugin still working for it:
/// until the reader answers the call itself, its calls to the protected endpoint carry the
/// other plugin, which holds no grant for it.
#[test]
fn a_caller_that_stops_waiting_stays_in_the_deputys_chain_until_the_deputy_answers() {
    for gone in [Gone::Cancelled, Gone::TimedOut, Gone::Ended, Gone::Revoked] {
        let (mut w, mut reader, store, mut other) = forwarded(false);
        let timer = geppio_plugin_api::protocol::MethodCall::TimerSet {
            name: geppio_plugin_api::Name::parse("tick.later").unwrap(),
            after_ms: 1_000,
            every_ms: None,
        };
        let set = reader.request(&mut w.broker, timer);
        assert!(reader.reply(&mut w.broker, set).is_ok());
        let mut asked = call(READER, CallKind::Service, "reader.list", json!({}));
        if let geppio_plugin_api::protocol::MethodCall::EndpointsCall { timeout_ms, .. } =
            &mut asked
        {
            *timeout_ms = Some(1);
        }
        let id = other.request(&mut w.broker, asked);
        let (served, _) = reader.call(&mut w.broker);
        match gone {
            Gone::Cancelled => {
                other.send(
                    &mut w.broker,
                    &geppio_plugin_api::protocol::ToHost::Cancel(id),
                );
            }
            Gone::TimedOut => {
                w.broker.tick(now().after(1));
            }
            Gone::Ended => {
                assert_eq!(
                    other.raw(&mut w.broker, r#"{"type":"bogus"}"#),
                    Dispatched::Ended
                );
            }
            Gone::Revoked => {
                let subject = w
                    .broker
                    .grants()
                    .grants_of(&installation(OTHER, 3))
                    .next()
                    .unwrap()
                    .subject()
                    .clone();
                w.broker.revoke(w.other, &subject, now()).unwrap();
            }
        }
        assert_eq!(
            reader.frames(&mut w.broker),
            vec![ToGuest::Cancel(served)],
            "{gone:?}"
        );
        let put = reader.request(
            &mut w.broker,
            call(STORE, CallKind::Command, "store.put", json!(1)),
        );
        assert_eq!(
            reader.reply(&mut w.broker, put),
            Err(ReplyError::Denied(DenyReason::Chain)),
            "{gone:?}: still in the chain"
        );
        assert!(store.frames(&mut w.broker).is_empty());
        // The reader answers the call itself: it leaves the chain at its next, unrelated
        // delivery (the refusal it just took still carries the call).
        reader.answer(&mut w.broker, served, json!([]));
        w.broker.tick(now().after(1_000));
        let frames = reader.frames(&mut w.broker);
        assert!(
            matches!(frames.as_slice(), [ToGuest::Event(Event::Timer { .. })]),
            "{gone:?}"
        );
        reader.request(
            &mut w.broker,
            call(STORE, CallKind::Command, "store.put", json!(2)),
        );
        assert!(reader.frames(&mut w.broker).is_empty(), "{gone:?}");
        assert_eq!(store.frames(&mut w.broker).len(), 1, "{gone:?}");
    }
}

#[test]
fn a_middle_plugin_without_its_own_grant_stops_a_longer_chain() {
    let mut broker: Broker<MemoryDisk> = Broker::new(setup(Policy::open()));
    broker
        .install(installation(STORE, 2), store_manifest(), Vec::new(), now())
        .unwrap();
    let name = |i: usize| format!("acme.p{i}");
    for i in 0..3 {
        let mut consumes = vec![consumption(
            STORE,
            "command",
            "store.put",
            1,
            "Saves its notes.",
        )];
        if i < 2 {
            consumes.push(consumption(
                &name(i + 1),
                "service",
                "link.next",
                1,
                "Passes it on.",
            ));
        }
        let exposes = json!([exposure(
            "service",
            "link.next",
            1,
            false,
            "Takes the next step."
        )]);
        let made = manifest(
            &name(i),
            json!([]),
            exposes,
            serde_json::Value::Array(consumes),
        );
        broker
            .install(
                installation(&name(i), 10 + i as u8),
                made,
                Vec::new(),
                now(),
            )
            .unwrap();
    }
    let id = |i: usize| installation(&name(i), 10 + i as u8).id();
    let edge = |kind, name: &str| crate::fixtures::key(kind, name, 1);
    for i in 0..2 {
        let give = Give::Edge {
            provider: id(i + 1),
            key: edge(EndpointKind::Service, "link.next"),
            lifetime: Lifetime::UntilRevoked,
        };
        broker.give(id(i), give, now()).unwrap();
    }
    for i in [0, 2] {
        let give = Give::Edge {
            provider: installation(STORE, 2).id(),
            key: edge(EndpointKind::Command, "store.put"),
            lifetime: Lifetime::UntilRevoked,
        };
        broker.give(id(i), give, now()).unwrap();
    }
    let mut guests: Vec<Guest> = (0..3).map(|i| Guest::start(&mut broker, id(i))).collect();
    let store = Guest::start(&mut broker, installation(STORE, 2).id());
    guests[0].request(
        &mut broker,
        call("acme.p1", CallKind::Service, "link.next", json!(0)),
    );
    guests[1].call(&mut broker);
    guests[1].request(
        &mut broker,
        call("acme.p2", CallKind::Service, "link.next", json!(1)),
    );
    guests[2].call(&mut broker);
    let put = guests[2].request(
        &mut broker,
        call(STORE, CallKind::Command, "store.put", json!(2)),
    );
    assert_eq!(
        guests[2].reply(&mut broker, put),
        Err(ReplyError::Denied(DenyReason::Chain)),
        "p1 holds no grant"
    );
    assert!(store.frames(&mut broker).is_empty());
    let give = Give::Edge {
        provider: installation(STORE, 2).id(),
        key: edge(EndpointKind::Command, "store.put"),
        lifetime: Lifetime::UntilRevoked,
    };
    broker.give(id(1), give, now()).unwrap();
    guests[2].request(
        &mut broker,
        call(STORE, CallKind::Command, "store.put", json!(3)),
    );
    assert_eq!(
        store.frames(&mut broker).len(),
        1,
        "every plugin of the chain holds its own"
    );
}

#[test]
fn a_chain_members_grant_for_once_does_not_count_and_a_lasting_one_is_used() {
    let mut w = world(true);
    w.grant(w.reader, w.store, EndpointKind::Command, "store.put");
    w.grant(w.other, w.reader, EndpointKind::Service, "reader.list");
    let once = Give::Edge {
        provider: w.store,
        key: crate::fixtures::key(EndpointKind::Command, "store.put", 1),
        lifetime: Lifetime::Once,
    };
    w.broker.give(w.other, once, now()).unwrap();
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let mut other = Guest::start(&mut w.broker, w.other);
    other.request(
        &mut w.broker,
        call(READER, CallKind::Service, "reader.list", json!({})),
    );
    let (served, _) = reader.call(&mut w.broker);
    let put = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(1)),
    );
    assert_eq!(
        reader.reply(&mut w.broker, put),
        Err(ReplyError::Denied(DenyReason::Chain))
    );
    assert!(store.frames(&mut w.broker).is_empty());
    let put_key = crate::fixtures::key(EndpointKind::Command, "store.put", 1);
    let (other_installation, store_installation) = (installation(OTHER, 3), installation(STORE, 2));
    assert!(
        w.broker
            .grants()
            .find_edge(&other_installation, &store_installation, &put_key)
            .is_some(),
        "not spent"
    );
    // The same chain with a grant until revoked: allowed, and that grant counts as used.
    w.grant(w.other, w.store, EndpointKind::Command, "store.put");
    let later = now().after(crate::time::DAY);
    reader.request_at(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(2)),
        later,
    );
    assert_eq!(store.frames(&mut w.broker).len(), 1);
    let grant = w
        .broker
        .grants()
        .find_edge(&other_installation, &store_installation, &put_key)
        .unwrap();
    assert_eq!(
        grant.used(),
        later.wall,
        "a use of the chain member's grant"
    );
    reader.answer(&mut w.broker, served, json!([]));
}
