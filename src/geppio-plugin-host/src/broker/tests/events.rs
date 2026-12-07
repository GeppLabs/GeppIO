//! Own events and their consumers: delivered only to consumers that may receive them, nothing
//! told to the provider, bounded queues, an emit under a policy without edges, revocation and
//! a grant for once.

use geppio_plugin_api::EndpointKind;
use geppio_plugin_api::protocol::{Event, ToGuest};
use serde_json::json;

use super::*;
use crate::broker::QUEUE;

fn events(frames: Vec<ToGuest>) -> Vec<(serde_json::Value, u64)> {
    frames
        .into_iter()
        .map(|frame| match frame {
            ToGuest::Event(Event::Endpoint {
                payload,
                dropped,
                provider,
                ..
            }) => {
                assert_eq!(provider, plugin(STORE));
                (payload.value().clone(), dropped)
            }
            other => panic!("not an endpoint event: {other:?}"),
        })
        .collect()
}

/// A third plugin that consumes `store.changed` and holds no grant for it.
fn listener<D: Disk>(w: &mut World<D>) -> Guest {
    let third = installation("acme.third", 4);
    let made = manifest(
        "acme.third",
        json!([]),
        json!([]),
        json!([consumption(
            STORE,
            "event",
            "store.changed",
            1,
            "Follows notes."
        )]),
    );
    w.broker.install(third.clone(), made, now()).unwrap();
    Guest::start(&mut w.broker, third.id())
}

#[test]
fn an_event_reaches_only_the_consumers_that_may_receive_it() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let reader = Guest::start(&mut w.broker, w.reader);
    let third = listener(&mut w);
    let mut store = Guest::start(&mut w.broker, w.store);
    let id = store.request(&mut w.broker, emit("store.changed", json!({"n": 1})));
    assert_eq!(
        store.reply(&mut w.broker, id).unwrap().value(),
        &json!(null),
        "whoever receives it"
    );
    assert_eq!(
        events(reader.frames(&mut w.broker)),
        vec![(json!({"n": 1}), 0)]
    );
    assert!(third.frames(&mut w.broker).is_empty(), "no grant, no event");
    // An event the store does not expose: notDeclared, delivered to nobody.
    let id = store.request(&mut w.broker, emit("store.moved", json!(2)));
    assert!(store.reply(&mut w.broker, id).is_err());
    assert!(reader.frames(&mut w.broker).is_empty());
}

#[test]
fn an_emit_under_a_policy_without_edges_succeeds_and_reaches_nobody() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let reader = Guest::start(&mut w.broker, w.reader);
    let mut store = Guest::start(&mut w.broker, w.store);
    w.broker.set_policy(Policy::open().without_edges(), now());
    let id = store.request(&mut w.broker, emit("store.changed", json!(1)));
    assert_eq!(
        store.reply(&mut w.broker, id).unwrap().value(),
        &json!(null)
    );
    assert!(reader.frames(&mut w.broker).is_empty());
}

#[test]
fn a_queue_keeps_the_newest_events_and_counts_the_dropped() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut store = Guest::start(&mut w.broker, w.store);
    for n in 0..QUEUE + 4 {
        store.request(&mut w.broker, emit("store.changed", json!(n)));
    }
    let _ = store.frames(&mut w.broker);
    // The reader starts after the events: they waited for it.
    let reader = Guest::start(&mut w.broker, w.reader);
    let got = events(reader.frames(&mut w.broker));
    assert_eq!(got.len(), QUEUE);
    assert_eq!(got[0], (json!(4), 4), "four dropped before the first kept");
    assert!(got[1..].iter().all(|(_, dropped)| *dropped == 0));
}

#[test]
fn revocation_ends_a_subscription_and_a_grant_for_once_lets_one_event_through() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut store = Guest::start(&mut w.broker, w.store);
    for n in 0..3 {
        store.request(&mut w.broker, emit("store.changed", json!(n)));
    }
    let subject = w.broker.grants().grants().next().unwrap().subject().clone();
    w.broker.revoke(w.reader, &subject, now()).unwrap();
    let reader = Guest::start(&mut w.broker, w.reader);
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "queued events are discarded"
    );
    store.request(&mut w.broker, emit("store.changed", json!(9)));
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "and no more are queued"
    );

    let give = Give::Edge {
        provider: w.store,
        key: crate::fixtures::key(EndpointKind::Event, "store.changed", 1),
        lifetime: Lifetime::Once,
    };
    w.broker.give(w.reader, give, now()).unwrap();
    store.request(&mut w.broker, emit("store.changed", json!("a")));
    store.request(&mut w.broker, emit("store.changed", json!("b")));
    assert_eq!(
        events(reader.frames(&mut w.broker)),
        vec![(json!("a"), 0)],
        "once"
    );
}

#[test]
fn nothing_but_init_and_replies_reaches_an_instance_before_it_started() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut store = Guest::start(&mut w.broker, w.store);
    let reader = w
        .broker
        .start(
            w.reader,
            geppio_plugin_api::protocol::StartReason::Demand,
            now(),
        )
        .unwrap();
    store.request(&mut w.broker, emit("store.changed", json!(1)));
    let first = w.broker.next_frame(reader, now()).unwrap();
    assert!(matches!(ToGuest::decode(&first).unwrap(), ToGuest::Init(_)));
    assert!(
        w.broker.next_frame(reader, now()).is_none(),
        "the event waits for started"
    );
    w.broker
        .dispatch(reader, br#"{"type":"started"}"#, now())
        .unwrap();
    let next = w.broker.next_frame(reader, now()).unwrap();
    assert!(matches!(ToGuest::decode(&next).unwrap(), ToGuest::Event(_)));
}
