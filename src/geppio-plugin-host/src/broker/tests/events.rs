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
    w.broker
        .install(third.clone(), made, Vec::new(), now())
        .unwrap();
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
    w.broker.tick(now());
    assert_eq!(
        events(reader.frames(&mut w.broker)),
        vec![(json!({"n": 1}), 0)]
    );
    assert!(third.frames(&mut w.broker).is_empty(), "no grant, no event");
    // An event the store does not expose: notDeclared, delivered to nobody.
    let id = store.request(&mut w.broker, emit("store.moved", json!(2)));
    assert!(store.reply(&mut w.broker, id).is_err());
    w.broker.tick(now());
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
    w.broker.tick(now());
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
    w.broker.tick(now());
    // The tick started the reader for them; they waited until it started.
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
    w.broker.tick(now());
    let subject = w.broker.grants().grants().next().unwrap().subject().clone();
    w.broker.revoke(w.reader, &subject, now()).unwrap();
    let reader = Guest::start(&mut w.broker, w.reader);
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "queued events are discarded"
    );
    store.request(&mut w.broker, emit("store.changed", json!(9)));
    w.broker.tick(now());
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
    w.broker.tick(now());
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
        .activate(
            w.reader,
            geppio_plugin_api::protocol::StartReason::Demand,
            now(),
        )
        .unwrap();
    store.request(&mut w.broker, emit("store.changed", json!(1)));
    w.broker.tick(now());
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

/// A plugin `id` (installation byte `n`) that consumes `store.changed`, granted.
fn granted_listener<D: Disk>(w: &mut World<D>, id: &str, n: u8) -> InstallationId {
    let made = manifest(
        id,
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
    let listener = installation(id, n);
    w.broker
        .install(listener.clone(), made, Vec::new(), now())
        .unwrap();
    w.grant(listener.id(), w.store, EndpointKind::Event, "store.changed");
    listener.id()
}

#[test]
fn an_emit_costs_its_emitter_the_same_for_no_consumer_and_for_many() {
    let mut work = Vec::new();
    for consumers in [0u8, 8] {
        let mut w = world(false);
        w.broker
            .uninstall(w.reader, DataChoice::Remove, now())
            .unwrap();
        for n in 0..consumers {
            granted_listener(&mut w, &format!("acme.listener{n}"), 10 + n);
        }
        let mut store = Guest::start(&mut w.broker, w.store);
        // The emitter's whole dispatch, its answer included: every decision, every plugin
        // examined, every queue and every start the broker does is counted.
        let before = w.broker.work.get();
        let id = store.request(&mut w.broker, emit("store.changed", json!(1)));
        assert_eq!(
            store.reply(&mut w.broker, id).unwrap().value(),
            &json!(null)
        );
        let during = w.broker.work.get() - before;
        let before = w.broker.work.get();
        w.broker.tick(now());
        work.push((during, w.broker.work.get() - before));
    }
    assert_eq!(work[0].0, work[1].0, "the emitter's dispatch: {work:?}");
    assert_eq!(work[0].1, 0, "no consumer, no work at the tick");
    assert!(work[1].1 >= 8, "each consumer at the tick: {work:?}");
}

#[test]
fn an_emit_is_encoded_once_and_shared_by_its_consumers() {
    let mut w = world(false);
    w.broker
        .uninstall(w.reader, DataChoice::Remove, now())
        .unwrap();
    let a = granted_listener(&mut w, "acme.listener0", 10);
    let b = granted_listener(&mut w, "acme.listener1", 11);
    let mut store = Guest::start(&mut w.broker, w.store);
    store.request(&mut w.broker, emit("store.changed", json!({"n": 1})));
    w.broker.tick(now());
    let payloads: Vec<_> = [a, b]
        .iter()
        .map(|consumer| {
            let route = w.broker.events.routes(*consumer).pop().unwrap();
            w.broker.events.take(&route).unwrap().0.payload
        })
        .collect();
    assert!(std::sync::Arc::ptr_eq(&payloads[0], &payloads[1]));
    assert_eq!(&*payloads[0], r#"{"n":1}"#);
}

#[test]
fn the_events_of_several_providers_reach_a_consumer_in_turn() {
    let mut w = world(false);
    let feed = installation("acme.feed", 5);
    let feeds = manifest(
        "acme.feed",
        json!([]),
        json!([exposure(
            "event",
            "feed.changed",
            1,
            false,
            "Tells of news."
        )]),
        json!([]),
    );
    w.broker
        .install(feed.clone(), feeds, Vec::new(), now())
        .unwrap();
    let both = installation("acme.both", 6);
    let follows = manifest(
        "acme.both",
        json!([]),
        json!([]),
        json!([
            consumption(STORE, "event", "store.changed", 1, "Follows notes."),
            consumption("acme.feed", "event", "feed.changed", 1, "Follows news."),
        ]),
    );
    w.broker
        .install(both.clone(), follows, Vec::new(), now())
        .unwrap();
    w.grant(both.id(), w.store, EndpointKind::Event, "store.changed");
    w.grant(both.id(), feed.id(), EndpointKind::Event, "feed.changed");
    let mut store = Guest::start(&mut w.broker, w.store);
    let mut feeder = Guest::start(&mut w.broker, feed.id());
    // The store's events first, all of them, then the feed's: the consumer still alternates.
    for n in 0..3 {
        store.request(&mut w.broker, emit("store.changed", json!(n)));
    }
    for n in 0..3 {
        feeder.request(&mut w.broker, emit("feed.changed", json!(n)));
    }
    w.broker.tick(now());
    let consumer = Guest::start(&mut w.broker, both.id());
    let providers: Vec<String> = consumer
        .frames(&mut w.broker)
        .into_iter()
        .map(|frame| match frame {
            ToGuest::Event(Event::Endpoint { provider, .. }) => provider.id.as_str().to_owned(),
            other => panic!("not an event: {other:?}"),
        })
        .collect();
    assert_eq!(providers.len(), 6);
    assert!(
        providers.windows(2).all(|pair| pair[0] != pair[1]),
        "in turn: {providers:?}"
    );
}
