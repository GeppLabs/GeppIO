//! A call its caller gave up (it cancelled it, left it to its deadline or ended) keeps its place at
//! its provider until the provider answers it or ends: among the 32 one plugin may have there,
//! whichever of its instances called, and among the 64 the provider has in all. So a caller that
//! gives up and calls again uses up its own places, never another's.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{ReplyError, ToGuest, ToHost};
use geppio_plugin_api::{Budget, Capability, EndpointKind};
use serde_json::json;

use super::caps::{caller, get};
use super::lab::{at, reply_to};
use super::*;
use crate::broker::{FEW_CALLS, IDLE_MS, PROVIDER_CALLS};

/// The places one plugin has at one provider.
const EACH: usize = PROVIDER_CALLS / 2;

/// What a plugin with all its places taken is answered.
const FULL: Result<Json, ReplyError> = Err(ReplyError::BudgetExceeded(Budget::PendingCalls));

/// `guest` calls the store `n` times.
fn calls(guest: &mut Guest, broker: &mut Broker<MemoryDisk>, n: usize) -> Vec<RequestId> {
    let ids = (0..n).map(|n| guest.request(broker, get(json!(n))));
    ids.collect()
}

/// `guest` calls the store once more; what it is answered at once, `None` when the call was
/// accepted.
fn once_more(
    guest: &mut Guest,
    broker: &mut Broker<MemoryDisk>,
) -> Option<Result<Json, ReplyError>> {
    let id = guest.request(broker, get(json!("more")));
    match guest.frames(broker).as_slice() {
        [] => None,
        [ToGuest::Reply { id: got, outcome }] if *got == id => Some(outcome.clone()),
        other => panic!("not one reply to {id:?}: {other:?}"),
    }
}

/// `guest` stops waiting for `requests`.
fn give_up(guest: &Guest, broker: &mut Broker<MemoryDisk>, requests: &[RequestId]) {
    for id in requests {
        guest.send(broker, &ToHost::Cancel(*id));
    }
}

/// The calls the store takes now, its `cancel`s aside.
fn taken(store: &Guest, broker: &mut Broker<MemoryDisk>) -> Vec<CallId> {
    let frames = store.frames(broker).into_iter();
    frames
        .filter_map(|frame| match frame {
            ToGuest::Call(call) => Some(call.id),
            ToGuest::Cancel(_) => None,
            other => panic!("neither a call nor a cancel: {other:?}"),
        })
        .collect()
}

#[test]
fn a_call_that_was_given_up_keeps_its_place_until_it_is_answered() {
    assert_eq!(u64::try_from(EACH), Ok(DEFAULTS.pending_calls()));
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    let mut second = caller(&mut w, "acme.second", 11);
    let asked = calls(&mut first, &mut w.broker, EACH);
    let handled = taken(&store, &mut w.broker);
    assert_eq!(handled.len(), EACH);
    give_up(&first, &mut w.broker, &asked);
    assert_eq!(once_more(&mut first, &mut w.broker), Some(FULL));
    assert_eq!(taken(&store, &mut w.broker), [], "it was not accepted");

    // Another caller has its own places, and is served.
    let id = second.request(&mut w.broker, get(json!(1)));
    let [call] = taken(&store, &mut w.broker)[..] else {
        panic!("not one call");
    };
    store.answer(&mut w.broker, call, json!(1));
    assert_eq!(second.reply(&mut w.broker, id), Ok(json(json!(1))));

    // An answer that comes late frees one place, and nobody gets it.
    store.answer(&mut w.broker, handled[7], json!(0));
    assert_eq!(first.frames(&mut w.broker), []);
    assert_eq!(once_more(&mut first, &mut w.broker), None);
    assert_eq!(once_more(&mut first, &mut w.broker), Some(FULL));
}

#[test]
fn a_call_left_to_its_deadline_keeps_its_place_too() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    calls(&mut first, &mut w.broker, EACH);
    let handled = taken(&store, &mut w.broker);
    w.broker.tick(at(DEFAULTS.call_timeout_ms()));
    let frames = first.frames(&mut w.broker);
    let late = Err(ReplyError::Timeout);
    let timed_out =
        |frame: &ToGuest| matches!(frame, ToGuest::Reply { outcome, .. } if *outcome == late);
    assert!(
        frames.len() == EACH && frames.iter().all(timed_out),
        "{frames:?}"
    );
    assert_eq!(once_more(&mut first, &mut w.broker), Some(FULL));
    store.answer(&mut w.broker, handled[0], json!(0));
    assert_eq!(once_more(&mut first, &mut w.broker), None);
}

/// Its provider never saw it, so nothing works for it.
#[test]
fn a_call_that_was_never_taken_leaves_with_its_place() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    for _ in 0..3 {
        let asked = calls(&mut first, &mut w.broker, EACH);
        assert_eq!(first.frames(&mut w.broker), [], "every call is accepted");
        assert_eq!(once_more(&mut first, &mut w.broker), Some(FULL));
        give_up(&first, &mut w.broker, &asked);
    }
    assert_eq!(store.frames(&mut w.broker), []);
}

/// The places are its plugin's: an instance that ended leaves the calls it had to the next one.
#[test]
fn the_next_instance_of_a_caller_has_the_places_the_last_one_left() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    calls(&mut first, &mut w.broker, EACH - 1);
    let handled = taken(&store, &mut w.broker);
    let plugin = installation("acme.first", 10).id();
    w.broker.stop(plugin, now()).unwrap();
    let mut again = Guest::start(&mut w.broker, plugin);
    assert_eq!(once_more(&mut again, &mut w.broker), None);
    assert_eq!(once_more(&mut again, &mut w.broker), Some(FULL));
    store.answer(&mut w.broker, handled[0], json!(0));
    assert_eq!(once_more(&mut again, &mut w.broker), None);
}

#[test]
fn the_places_of_a_provider_hold_the_calls_that_were_given_up() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut handled = Vec::new();
    // Only callers with few calls take the last places.
    for n in 0..PROVIDER_CALLS / FEW_CALLS {
        let n = 10 + u8::try_from(n).unwrap();
        let mut caller = caller(&mut w, &format!("acme.caller{n}"), n);
        let asked = calls(&mut caller, &mut w.broker, FEW_CALLS);
        handled.extend(taken(&store, &mut w.broker));
        give_up(&caller, &mut w.broker, &asked);
    }
    assert_eq!(handled.len(), PROVIDER_CALLS);
    let mut last = caller(&mut w, "acme.last", 9);
    let busy = Some(Err(ReplyError::Unavailable));
    assert_eq!(once_more(&mut last, &mut w.broker), busy);
    store.answer(&mut w.broker, handled[0], json!(0));
    assert_eq!(once_more(&mut last, &mut w.broker), None);
    assert_eq!(once_more(&mut last, &mut w.broker), busy);
}

/// Handlers that never answer keep their places for as long as the instance runs: one with nothing
/// else to do is suspended and its next one has all its places; one that may stay alive keeps them
/// until it is started again.
#[test]
fn places_that_never_come_back_go_with_the_instance() {
    let list = || call(READER, CallKind::Service, "reader.list", json!(0));
    for persistent in [false, true] {
        let mut w = world(false);
        if persistent {
            w.broker.set_advanced(w.reader, true, now()).unwrap();
            let give = Give::Capability {
                capability: Capability::BackgroundPersistent,
                scope: None,
                lifetime: Lifetime::UntilRevoked,
            };
            w.broker.give(w.reader, give, now()).unwrap();
        }
        w.grant(w.other, w.reader, EndpointKind::Service, "reader.list");
        let mut other = Guest::start(&mut w.broker, w.other);
        let reader = Guest::start(&mut w.broker, w.reader);
        for _ in 0..EACH {
            other.request(&mut w.broker, list());
        }
        assert_eq!(reader.frames(&mut w.broker).len(), EACH);
        let late = DEFAULTS.call_timeout_ms();
        w.broker.tick(at(late));
        while w.broker.next_frame(reader.id, at(late)).is_some() {}
        w.broker.tick(at(late + IDLE_MS));
        assert_eq!(w.broker.is_live(reader.id), persistent);

        let id = other.request_at(&mut w.broker, list(), at(late + IDLE_MS));
        let frames = other.frames(&mut w.broker);
        let refused = persistent.then_some(Err(ReplyError::BudgetExceeded(Budget::PendingCalls)));
        assert_eq!(reply_to(&frames, id.get()), refused);
        if persistent {
            w.broker.stop(w.reader, at(late + IDLE_MS)).unwrap();
            other.request_at(&mut w.broker, list(), at(late + IDLE_MS));
            assert_eq!(other.frames(&mut w.broker), [], "it is started again");
        }
    }
}
