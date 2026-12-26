//! What one plugin can cost another: a value counts what it weighs in the instance that is given
//! it and not its text, the input of a call for as long as its handler may keep it, and the last
//! places of a provider go to callers with few calls.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::limits::{BLOCK_WEIGHT, PART_WEIGHT, VALUE_WEIGHT};
use geppio_plugin_api::protocol::{Event, ReplyError, ToGuest, ToHost};
use geppio_plugin_api::{Budget, EndpointKind};
use serde_json::json;

use super::caps::{caller, get, sized};
use super::lab::{at, keep};
use super::*;
use crate::broker::{
    CALLER_BYTES, FEW_CALLS, ITEM_BYTES, KEPT_CALLS, PROVIDER_BYTES, PROVIDER_CALLS,
};
use crate::time::MINUTE;

const BUSY: Result<Json, ReplyError> = Err(ReplyError::Unavailable);
const FULL: Result<Json, ReplyError> = Err(ReplyError::BudgetExceeded(Budget::PendingCalls));
const TOO_LARGE: Result<Json, ReplyError> = Err(ReplyError::BudgetExceeded(Budget::MessageSize));

/// What an eighth of a caller's share at one provider weighs.
const PART: usize = CALLER_BYTES / 8;

/// A value that weighs `weight`, nearly all of it lists: its text is a small part of that.
fn heavy(weight: usize) -> Value {
    let lists = weight / ("[],".len() + PART_WEIGHT + BLOCK_WEIGHT) - 2;
    let with = |fill: usize| {
        let mut items = vec![json!([]); lists];
        items.push(json!("x".repeat(fill)));
        Value::Array(items)
    };
    let fill = weight - json(with(0)).weight();
    let value = with(fill);
    let made = json(value.clone());
    assert_eq!(made.weight(), weight);
    assert!(made.encoded_len() < weight / 20);
    value
}

/// `guest` calls the store with `input`; what it is answered at once, `None` when the call was
/// accepted.
fn ask(
    guest: &mut Guest,
    broker: &mut Broker<MemoryDisk>,
    input: Value,
) -> Option<Result<Json, ReplyError>> {
    let id = guest.request(broker, get(input));
    match guest.frames(broker).as_slice() {
        [] => None,
        [ToGuest::Reply { id: got, outcome }] if *got == id => Some(outcome.clone()),
        other => panic!("not one reply to {id:?}: {other:?}"),
    }
}

/// The calls the store takes now.
fn taken(store: &Guest, broker: &mut Broker<MemoryDisk>) -> Vec<CallId> {
    let frames = store.frames(broker).into_iter();
    let calls = frames.filter_map(|frame| match frame {
        ToGuest::Call(call) => Some(call.id),
        _ => None,
    });
    calls.collect()
}

/// The payloads that wait for the reader, each by what it weighs, and how many it lost.
fn told(reader: &Guest, broker: &mut Broker<MemoryDisk>) -> (Vec<usize>, u64) {
    let mut lost = 0;
    let events = reader.frames(broker).into_iter().map(|frame| match frame {
        ToGuest::Event(Event::Endpoint {
            payload, dropped, ..
        }) => {
            lost += dropped;
            payload.weight()
        }
        other => panic!("not an event: {other:?}"),
    });
    (events.collect(), lost)
}

#[test]
fn a_message_counts_what_it_weighs_and_not_its_text() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut store = Guest::start(&mut w.broker, w.store);
    let reader = Guest::start(&mut w.broker, w.reader);
    let mut first = caller(&mut w, "acme.first", 10);
    // Two of half a caller's share, and the third is past it.
    for _ in 0..2 {
        let asked = ask(&mut first, &mut w.broker, heavy(CALLER_BYTES / 2));
        assert_eq!(asked, None);
    }
    let waits = w.broker.queued_bytes(w.store);
    assert_eq!(waits, CALLER_BYTES + 2 * ITEM_BYTES);
    assert_eq!(ask(&mut first, &mut w.broker, json!(0)), Some(FULL));

    // So for events: the third takes the place of the first.
    for _ in 0..3 {
        let half = heavy(PROVIDER_BYTES / 2);
        store.request(&mut w.broker, emit("store.changed", half));
    }
    w.broker.tick(now());
    assert_eq!(w.broker.queued_bytes(w.reader), PROVIDER_BYTES);
    let told = told(&reader, &mut w.broker);
    assert_eq!(told, (vec![PROVIDER_BYTES / 2; 2], 1));
    assert_eq!(w.broker.queued_bytes(w.reader), 0);
}

/// Whether its caller still waits or gave it up, a call that a handler works on holds its input.
#[test]
fn an_input_counts_until_its_call_is_answered() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    let asked = [(); 8].map(|()| first.request(&mut w.broker, get(sized(PART))));
    let handled = taken(&store, &mut w.broker);
    assert_eq!(handled.len(), 8);
    assert_eq!(w.broker.queued_bytes(w.store), 0, "nothing waits");
    assert_eq!(ask(&mut first, &mut w.broker, json!(0)), Some(FULL));
    // Given up, it is worked on all the same.
    first.send(&mut w.broker, &ToHost::Cancel(asked[0]));
    assert_eq!(ask(&mut first, &mut w.broker, json!(0)), Some(FULL));
    store.answer(&mut w.broker, handled[0], json!(0));
    assert_eq!(ask(&mut first, &mut w.broker, sized(PART)), None);
    store.answer(&mut w.broker, handled[1], json!(0));
    assert_eq!(first.frames(&mut w.broker).len(), 1);
    assert_eq!(ask(&mut first, &mut w.broker, sized(PART)), None);
    assert_eq!(ask(&mut first, &mut w.broker, json!(0)), Some(FULL));
}

/// Its deadline ends a call for its caller, not for the handler that works on it.
#[test]
fn an_input_counts_past_the_deadline_of_its_call() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    let from = installation("acme.first", 10).id();
    let id = first.request(&mut w.broker, get(sized(PART)));
    let handled = taken(&store, &mut w.broker);
    w.broker.tick(at(DEFAULTS.call_timeout_ms()));
    assert_eq!(first.reply(&mut w.broker, id), Err(ReplyError::Timeout));
    let held = |w: &World<MemoryDisk>| w.broker.instances[&store.id].load_of(from);
    assert_eq!(held(&w), (1, PART));
    store.answer(&mut w.broker, handled[0], json!(0));
    assert_eq!(held(&w), (0, 0));
}

/// What an instance held goes with it: the next one begins with all its room.
#[test]
fn inputs_that_are_held_go_with_their_instance() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    let mut fill = |w: &mut World<MemoryDisk>| {
        for _ in 0..8 {
            assert_eq!(ask(&mut first, &mut w.broker, sized(PART)), None);
        }
        assert_eq!(ask(&mut first, &mut w.broker, json!(0)), Some(FULL));
    };
    fill(&mut w);
    assert_eq!(taken(&store, &mut w.broker).len(), 8);
    w.broker.stop(w.store, now()).unwrap();
    let caller = w.broker.instance_of(installation("acme.first", 10).id());
    let mut told = 0;
    while let Some(frame) = w.broker.next_frame(caller.unwrap(), now()) {
        let ToGuest::Reply { outcome, .. } = ToGuest::decode(&frame).unwrap() else {
            panic!("not a reply");
        };
        assert_eq!(outcome, BUSY);
        told += 1;
    }
    assert_eq!(told, 8);
    fill(&mut w);
}

/// What the handlers of an instance hold takes the room of what other plugins send it, and never of
/// what the handlers ask for themselves, or they would not come to an end.
#[test]
fn inputs_that_are_held_leave_no_room_for_others_and_hinder_no_handler() {
    let mut w = world(false);
    let mut store = Guest::start(&mut w.broker, w.store);
    for n in 0..4 {
        let mut one = caller(&mut w, &format!("acme.caller{n}"), 10 + n);
        for call in 0..8 {
            // While it waits, the last counts its place too.
            let last = (n, call) == (3, 7);
            let input = sized(if last { PART - ITEM_BYTES } else { PART });
            assert_eq!(ask(&mut one, &mut w.broker, input), None);
            assert_eq!(taken(&store, &mut w.broker).len(), 1);
        }
    }
    assert_eq!(w.broker.room(w.store), ITEM_BYTES);
    let mut last = caller(&mut w, "acme.last", 20);
    assert_eq!(ask(&mut last, &mut w.broker, json!(0)), Some(BUSY));
    let id = store.request(&mut w.broker, keep("note", json!("kept")));
    assert!(store.reply(&mut w.broker, id).is_ok());
    // An answer gives its room back, to whoever comes.
    let one = CallId::new(1).unwrap();
    store.answer(&mut w.broker, one, json!(0));
    assert_eq!(w.broker.room(w.store), PART + ITEM_BYTES);
    assert_eq!(ask(&mut last, &mut w.broker, json!(0)), None);
}

/// Two callers that take all they may leave room for as many others as have few calls.
#[test]
fn two_callers_leave_places_for_others() {
    // The numbers `docs/architecture/plugins.md` gives.
    assert_eq!((PROVIDER_CALLS, KEPT_CALLS, FEW_CALLS), (64, 16, 4));
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut both = [10, 11].map(|n| caller(&mut w, &format!("acme.caller{n}"), n));
    // One alone has all that one may; the other what is left but the last places.
    let most = usize::try_from(DEFAULTS.pending_calls()).unwrap();
    for (guest, places) in both
        .iter_mut()
        .zip([most, PROVIDER_CALLS - KEPT_CALLS - most])
    {
        for n in 0..places {
            assert_eq!(ask(guest, &mut w.broker, json!(n)), None);
        }
    }
    let [one, other] = &mut both;
    assert_eq!(ask(one, &mut w.broker, json!(0)), Some(FULL));
    assert_eq!(ask(other, &mut w.broker, json!(0)), Some(BUSY));
    let handled = taken(&store, &mut w.broker);
    for n in 0..4 {
        let mut few = caller(&mut w, &format!("acme.few{n}"), 20 + n);
        for _ in 0..FEW_CALLS {
            assert_eq!(ask(&mut few, &mut w.broker, json!(0)), None);
        }
        assert_eq!(ask(&mut few, &mut w.broker, json!(0)), Some(BUSY));
    }
    // Every place is taken, until one comes back: it is not for those with many.
    let mut late = caller(&mut w, "acme.late", 30);
    assert_eq!(ask(&mut late, &mut w.broker, json!(0)), Some(BUSY));
    store.answer(&mut w.broker, handled[most], json!(0));
    assert_eq!(other.frames(&mut w.broker).len(), 1);
    assert_eq!(ask(other, &mut w.broker, json!(0)), Some(BUSY));
    assert_eq!(ask(&mut late, &mut w.broker, json!(0)), None);
}

/// As one too long is: the caller is told, and for its provider the call is answered.
#[test]
fn an_answer_too_heavy_is_a_refusal_to_its_caller() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    for (past, outcome) in [(0, Ok(json(heavy(VALUE_WEIGHT)))), (1, TOO_LARGE)] {
        let id = first.request(&mut w.broker, get(json!(0)));
        let (call, _) = store.call(&mut w.broker);
        let answer = store.answer(&mut w.broker, call, heavy(VALUE_WEIGHT + past));
        assert_eq!(answer, Dispatched::Read, "the provider goes on");
        assert_eq!(first.reply(&mut w.broker, id), outcome);
        assert_eq!(w.broker.instances[&store.id].load(), 0);
    }
    // The prelude says it of one it did not write to its end.
    let id = first.request(&mut w.broker, get(json!(0)));
    let (call, _) = store.call(&mut w.broker);
    assert_eq!(too_large(&store, &mut w.broker, call), Dispatched::Read);
    assert_eq!(first.reply(&mut w.broker, id), TOO_LARGE);
    assert_eq!(w.broker.instances[&store.id].load(), 0);
    assert_eq!(logged(&w).len(), 1);
}

/// What the store's log holds.
fn logged(w: &World<MemoryDisk>) -> Vec<String> {
    let lines = w.broker.log(w.store).map(|line| line.raw().to_owned());
    lines.collect()
}

/// Nothing else tells the provider's author; but who asks for such an answer again and again does
/// not fill the log with that line, in which the plugin's own would be lost.
#[test]
fn a_providers_log_says_once_a_minute_how_many_answers_were_too_large() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    let mut ask = |w: &mut World<MemoryDisk>, times: usize, at: Now| {
        for _ in 0..times {
            first.request_at(&mut w.broker, get(json!(0)), at);
            let frames = store.frames_at(&mut w.broker, at);
            let [ToGuest::Call(call)] = frames.as_slice() else {
                panic!("not one call: {frames:?}");
            };
            let frame = says_too_large(call.id);
            let read = w.broker.dispatch(store.id, frame.as_bytes(), at).unwrap();
            assert_eq!(read, Dispatched::Read);
            // The caller hears of each.
            assert_eq!(first.frames_at(&mut w.broker, at).len(), 1);
        }
    };
    ask(&mut w, 3, now());
    store.raw(
        &mut w.broker,
        r#"{"type":"log","level":"info","message":"its own"}"#,
    );
    ask(&mut w, 2, now().after(MINUTE - 1));
    ask(&mut w, 2, now().after(MINUTE));
    let lines = logged(&w);
    let [first, own, second] = lines.as_slice() else {
        panic!("{lines:?}");
    };
    let what = "endpoints.handle: an answer too large or too heavy";
    assert!(first.starts_with(what) && first.ends_with(": 1"), "{first}");
    assert_eq!(own, "its own");
    assert!(
        second.starts_with(what) && second.ends_with(": 5"),
        "{second}"
    );
}

/// The frame by which a prelude says that its answer to `call` was too large.
fn says_too_large(call: CallId) -> String {
    let id = call.get();
    format!(r#"{{"type":"reply","id":{id},"error":{{"code":"tooLarge"}}}}"#)
}

/// The prelude of `guest` says it.
fn too_large(guest: &Guest, broker: &mut Broker<MemoryDisk>, call: CallId) -> Dispatched {
    guest.raw(broker, &says_too_large(call))
}

/// It answers its call as any other answer does, and only once.
#[test]
fn an_answer_too_large_ends_its_call_and_no_other() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    let mut first = caller(&mut w, "acme.first", 10);
    let from = installation("acme.first", 10).id();
    let [given_up, waited] = [(); 2].map(|()| first.request(&mut w.broker, get(sized(PART))));
    let handled = taken(&store, &mut w.broker);
    // Its caller gave it up: nobody is told, and its place and its weight come back.
    first.send(&mut w.broker, &ToHost::Cancel(given_up));
    let said = too_large(&store, &mut w.broker, handled[0]);
    assert_eq!(said, Dispatched::Read);
    let held = w.broker.instances[&store.id].load_of(from);
    assert_eq!(held, (1, PART));
    // Answered already: it changes nothing.
    let again = too_large(&store, &mut w.broker, handled[0]);
    assert_eq!(again, Dispatched::Read);
    assert_eq!(first.frames(&mut w.broker), []);
    store.answer(&mut w.broker, handled[1], json!(1));
    let late = too_large(&store, &mut w.broker, handled[1]);
    assert_eq!(late, Dispatched::Read);
    assert_eq!(first.reply(&mut w.broker, waited), Ok(json(json!(1))));
    // A call it was never given.
    let never = CallId::new(9).unwrap();
    let said = too_large(&store, &mut w.broker, never);
    assert_eq!(said, Dispatched::Ended);
}
