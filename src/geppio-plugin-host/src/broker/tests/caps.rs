//! What may wait for one installation: its share, `QUEUED_BYTES`, of which one caller has at most
//! `CALLER_BYTES` and one provider's events `PROVIDER_BYTES`, a quarter each, so no other plugin
//! fills it alone; and an instance with more than its share waiting asks nothing more until it
//! took some. What it is owed for having asked all the same is in `owed.rs`.

use geppio_plugin_api::protocol::{Event, ReplyError, StartReason, ToGuest};
use geppio_plugin_api::{Budget, EndpointKind, limits};
use serde_json::json;

use super::*;
use crate::broker::{CALLER_BYTES, ITEM_BYTES, PROVIDER_BYTES, QUEUED_BYTES};

/// What the shortest string weighs, its quotes among it.
const LEAST: usize = 2 + limits::PART_WEIGHT + limits::BLOCK_WEIGHT;

/// A string that weighs `weight`, in an instance that is given it.
pub(super) fn sized(weight: usize) -> serde_json::Value {
    json!("x".repeat(weight - LEAST))
}

/// Installs a plugin `id` (installation byte `n`) that consumes `store.get`, granted.
pub(super) fn may_call<D: Disk>(w: &mut World<D>, id: &str, n: u8) -> InstallationId {
    let made = manifest(
        id,
        json!([]),
        json!([]),
        json!([consumption(
            STORE,
            "service",
            "store.get",
            1,
            "Reads notes."
        )]),
    );
    let installed = installation(id, n);
    w.broker
        .install(installed.clone(), made, Vec::new(), now())
        .unwrap();
    w.grant(installed.id(), w.store, EndpointKind::Service, "store.get");
    installed.id()
}

/// The same plugin, started.
pub(super) fn caller<D: Disk>(w: &mut World<D>, id: &str, n: u8) -> Guest {
    let installed = may_call(w, id, n);
    Guest::start(&mut w.broker, installed)
}

/// A world whose store's instance exists and has not started: calls wait for it.
fn waiting_store() -> World<MemoryDisk> {
    let mut w = world(false);
    w.broker
        .activate(w.store, StartReason::Demand, now())
        .unwrap();
    w
}

pub(super) fn get(input: serde_json::Value) -> geppio_plugin_api::protocol::MethodCall {
    call(STORE, CallKind::Service, "store.get", input)
}

#[test]
fn one_caller_cannot_make_a_provider_unavailable_to_another() {
    let mut w = waiting_store();
    let mut first = caller(&mut w, "acme.first", 10);
    let mut second = caller(&mut w, "acme.second", 11);
    // A value is at most 253,952 bytes: four of 250,000 and the rest make its share exactly.
    for _ in 0..4 {
        first.request(&mut w.broker, get(sized(250_000)));
    }
    first.request(&mut w.broker, get(sized(CALLER_BYTES - 1_000_000)));
    assert!(first.frames(&mut w.broker).is_empty(), "its share, exactly");
    let id = first.request(&mut w.broker, get(json!(0)));
    assert_eq!(
        first.reply(&mut w.broker, id),
        Err(ReplyError::BudgetExceeded(Budget::PendingCalls)),
        "one byte past its share toward this provider"
    );
    second.request(&mut w.broker, get(sized(250_000)));
    assert!(
        second.frames(&mut w.broker).is_empty(),
        "another caller still has room"
    );
}

#[test]
fn the_bytes_waiting_for_one_installation_are_capped() {
    let mut w = waiting_store();
    for n in 0..4u8 {
        let mut c = caller(&mut w, &format!("acme.caller{n}"), 20 + n);
        for _ in 0..4 {
            c.request(&mut w.broker, get(sized(250_000)));
        }
        assert!(c.frames(&mut w.broker).is_empty());
    }
    let mut last = caller(&mut w, "acme.last", 30);
    let room = QUEUED_BYTES - ITEM_BYTES - w.broker.queued_bytes(w.store);
    assert!(room < CALLER_BYTES);
    let id = last.request(&mut w.broker, get(sized(room + 1)));
    assert_eq!(
        last.reply(&mut w.broker, id),
        Err(ReplyError::Unavailable),
        "one past"
    );
    last.request(&mut w.broker, get(sized(room)));
    assert!(last.frames(&mut w.broker).is_empty(), "at the limit");
    assert_eq!(w.broker.queued_bytes(w.store), QUEUED_BYTES);
    let id = last.request(&mut w.broker, get(json!(0)));
    assert_eq!(
        last.reply(&mut w.broker, id),
        Err(ReplyError::Unavailable),
        "nothing more"
    );
}

#[test]
fn an_instance_with_more_than_its_share_waiting_asks_nothing_more_until_it_took_some() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let big = 60_000;
    let set = geppio_plugin_api::protocol::MethodCall::StorageSet {
        key: skey("big"),
        value: json(sized(big)),
    };
    let id = reader.request(&mut w.broker, set);
    assert!(reader.reply(&mut w.broker, id).is_ok());
    let read = || geppio_plugin_api::protocol::MethodCall::StorageGet { key: skey("big") };
    // Its answers pile up, untaken, past its share.
    let mut asked = 0;
    while w.broker.queued_bytes(w.reader) <= QUEUED_BYTES {
        reader.request(&mut w.broker, read());
        asked += 1;
    }
    let id = reader.request(&mut w.broker, read());
    let frames = reader.frames(&mut w.broker);
    assert_eq!(frames.len(), asked + 1);
    assert_eq!(
        frames.last(),
        Some(&ToGuest::Reply {
            id,
            outcome: Err(ReplyError::BudgetExceeded(Budget::MessageSize))
        })
    );
    assert!(
        frames[..asked]
            .iter()
            .all(|f| matches!(f, ToGuest::Reply { outcome: Ok(_), .. }))
    );
    // Drained, it asks again; nothing ended.
    let id = reader.request(&mut w.broker, read());
    assert!(reader.reply(&mut w.broker, id).is_ok());
    assert!(w.broker.ends(w.reader).next().is_none());
}

#[test]
fn one_route_cannot_make_another_route_drop() {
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
    // The store floods its route with sixteen events of 200,000 bytes: five fit its share.
    for _ in 0..16 {
        store.request(&mut w.broker, emit("store.changed", sized(200_000)));
    }
    const { assert!(5 * 200_000 <= PROVIDER_BYTES && 6 * 200_000 > PROVIDER_BYTES) };
    feeder.request(&mut w.broker, emit("feed.changed", json!("news")));
    let _ = (store.frames(&mut w.broker), feeder.frames(&mut w.broker));
    w.broker.tick(now());
    let consumer = Guest::start(&mut w.broker, both.id());
    let got: Vec<(String, u64)> = consumer
        .frames(&mut w.broker)
        .into_iter()
        .map(|frame| match frame {
            ToGuest::Event(Event::Endpoint {
                provider, dropped, ..
            }) => (provider.id.as_str().to_owned(), dropped),
            other => panic!("not an event: {other:?}"),
        })
        .collect();
    let stores: Vec<u64> = got
        .iter()
        .filter(|(p, _)| p == STORE)
        .map(|(_, d)| *d)
        .collect();
    assert_eq!(
        stores,
        vec![11, 0, 0, 0, 0],
        "the route keeps its share, the oldest dropped"
    );
    assert_eq!(
        got.iter()
            .filter(|(p, _)| p == "acme.feed")
            .collect::<Vec<_>>(),
        vec![&("acme.feed".to_owned(), 0)],
        "the other route lost nothing"
    );
}

/// A provider with four events has no more room at a consumer than one with a single event: with
/// its share taken, another provider's event still comes and a call to the consumer is accepted.
#[test]
fn one_provider_has_one_share_for_all_its_events() {
    const FEEDS: [&str; 4] = ["feed.first", "feed.second", "feed.third", "feed.fourth"];
    let mut w = world(false);
    let feed = installation("acme.feed", 5);
    let tells = FEEDS.map(|name| exposure("event", name, 1, false, "Tells of news."));
    let feeds = manifest("acme.feed", json!([]), json!(tells), json!([]));
    let both = installation("acme.both", 6);
    let mut follows = vec![consumption(
        STORE,
        "event",
        "store.changed",
        1,
        "Follows notes.",
    )];
    follows.extend(FEEDS.map(|name| consumption("acme.feed", "event", name, 1, "Follows news.")));
    let lists = exposure("service", "both.list", 1, false, "Lists what came.");
    let follower = manifest("acme.both", json!([]), json!([lists]), json!(follows));
    let asks = installation("acme.asks", 7);
    let list = consumption("acme.both", "service", "both.list", 1, "Shows what came.");
    let asking = manifest("acme.asks", json!([]), json!([]), json!([list]));
    for (who, made) in [(&feed, feeds), (&both, follower), (&asks, asking)] {
        let installed = w.broker.install(who.clone(), made, Vec::new(), now());
        installed.unwrap();
    }
    w.grant(both.id(), w.store, EndpointKind::Event, "store.changed");
    for name in FEEDS {
        w.grant(both.id(), feed.id(), EndpointKind::Event, name);
    }
    w.grant(asks.id(), both.id(), EndpointKind::Service, "both.list");
    let mut store = Guest::start(&mut w.broker, w.store);
    let mut feeder = Guest::start(&mut w.broker, feed.id());
    let mut caller = Guest::start(&mut w.broker, asks.id());
    let consumer = Guest::start(&mut w.broker, both.id());

    // One endpoint takes most of the share; of the others only what fits the rest of it stays.
    let rest = PROVIDER_BYTES - 4 * 250_000;
    let [first, second, third, fourth] = FEEDS;
    for (name, bytes) in [
        (first, 250_000),
        (first, 250_000),
        (first, 250_000),
        (first, 250_000),
        (second, rest + 1),
        (second, rest),
        (third, LEAST),
        (fourth, LEAST),
    ] {
        feeder.request(&mut w.broker, emit(name, sized(bytes)));
    }
    w.broker.tick(now());
    assert_eq!(w.broker.queued_bytes(both.id()), PROVIDER_BYTES);
    store.request(&mut w.broker, emit("store.changed", sized(250_000)));
    w.broker.tick(now());
    let lists = call("acme.both", CallKind::Service, "both.list", sized(250_000));
    caller.request(&mut w.broker, lists);
    assert!(caller.frames(&mut w.broker).is_empty(), "it is accepted");

    // The endpoint and the count of each event taken; the one call aside.
    let events = |broker: &mut Broker<MemoryDisk>| -> Vec<(String, u64)> {
        let frames = consumer.frames(broker).into_iter();
        let mut events: Vec<(String, u64)> = frames
            .filter_map(|frame| match frame {
                ToGuest::Event(Event::Endpoint { name, dropped, .. }) => {
                    Some((name.as_str().to_owned(), dropped))
                }
                ToGuest::Call(_) => None,
                other => panic!("neither an event nor a call: {other:?}"),
            })
            .collect();
        events.sort();
        events
    };
    let of = |name: &str, dropped: u64| (name.to_owned(), dropped);
    let mut came = vec![of(first, 0); 4];
    came.extend([of(second, 1), of("store.changed", 0)]);
    assert_eq!(events(&mut w.broker), came);
    // With room again, the endpoints that had none say what they lost.
    for name in [third, fourth] {
        feeder.request(&mut w.broker, emit(name, sized(LEAST)));
    }
    w.broker.tick(now());
    assert_eq!(events(&mut w.broker), [of(fourth, 1), of(third, 1)]);
}
