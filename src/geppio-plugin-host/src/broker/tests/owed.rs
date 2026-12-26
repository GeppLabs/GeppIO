//! What an instance is owed: at most `OWED_ANSWERS` answers to its own requests, refusals
//! included. A request that leaves more ends it, a failure. The shipped prelude lets a few dozen be
//! unanswered at a time, whoever calls the plugin (`geppio-plugin-engine`'s tests of the pace), so
//! these tests write the frames of one that goes around it.

use std::collections::VecDeque;

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{DenyReason, InvalidReason, MethodCall, ReplyError};
use geppio_plugin_api::protocol::{ToGuest, ToHost};
use geppio_plugin_api::{Budget, limits};
use serde_json::json;

use super::caps::{caller, get, sized};
use super::lab::{MADE_UP_MS, at, keep, line, on_start, read, reply_to, timer, timer_events};
use super::*;
use crate::broker::acts::Happened;
use crate::broker::waiting::{Waiting, cost};
use crate::broker::{
    ACTS_BYTES, EndCause, FEW_CALLS, ITEM_BYTES, OWED_ANSWERS, PROVIDER_CALLS, QUEUED_BYTES, Run,
};

/// One request in 17 ms is within the pace, 60 a second.
const WITHIN_PACE_MS: u64 = 17;

/// How the instances of `installation` ended.
fn ends(broker: &Broker<MemoryDisk>, installation: InstallationId) -> Vec<EndCause> {
    let ends = broker.ends(installation);
    ends.map(|end| end.cause.clone()).collect()
}

/// `guest` asks `n` times more, taking no answer.
fn ask(guest: &mut Guest, broker: &mut Broker<MemoryDisk>, n: usize) {
    ask_at(guest, broker, n, now());
}

/// The same at `at`.
fn ask_at(guest: &mut Guest, broker: &mut Broker<MemoryDisk>, n: usize, at: Now) {
    for _ in 0..n {
        guest.request_at(broker, MethodCall::StorageKeys, at);
    }
}

/// How many answers wait for `guest`.
fn waiting(guest: &Guest, broker: &Broker<MemoryDisk>) -> usize {
    broker.instances[&guest.id].outbox.answers()
}

/// The requests answered by the frames that wait for `guest`, in order, once it made up for what it
/// asked.
fn answered(guest: &Guest, broker: &mut Broker<MemoryDisk>) -> Vec<RequestId> {
    let frames = guest.frames_at(broker, at(MADE_UP_MS)).into_iter();
    frames
        .map(|frame| match frame {
            ToGuest::Reply { id, .. } => id,
            other => panic!("not an answer: {other:?}"),
        })
        .collect()
}

#[test]
fn an_instance_is_owed_so_many_answers_and_not_one_more() {
    // The numbers `docs/architecture/plugins.md` gives.
    assert_eq!((OWED_ANSWERS, ITEM_BYTES), (1_024, 256));
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    ask(&mut reader, &mut w.broker, OWED_ANSWERS);
    // At the limit it goes on, and catches up.
    assert_eq!(answered(&reader, &mut w.broker).len(), OWED_ANSWERS);
    ask_at(&mut reader, &mut w.broker, OWED_ANSWERS, at(MADE_UP_MS));
    let later = at(2 * MADE_UP_MS);
    for _ in 0..3 {
        assert!(w.broker.next_frame(reader.id, later).is_some());
        ask_at(&mut reader, &mut w.broker, 1, later);
    }
    assert_eq!(ends(&w.broker, w.reader), []);
    ask_at(&mut reader, &mut w.broker, 1, later);
    assert_eq!(ends(&w.broker, w.reader), [EndCause::Owed]);
    assert!(EndCause::Owed.failure());
    assert!(!w.broker.is_live(reader.id));
    assert_eq!(w.broker.queued_bytes(w.reader), 0, "nothing is kept");
}

/// The reader sends the requests `text` writes until as many answers wait as may, the last one a
/// refusal as `kind` says. One more request ends it.
fn is_owed(what: &str, text: impl Fn(u64) -> String, kind: fn(&ReplyError) -> bool) {
    let mut w = world(false);
    let reader = Guest::start(&mut w.broker, w.reader);
    let send = |broker: &mut Broker<MemoryDisk>, n: u64| {
        let read = broker.dispatch(reader.id, text(n).as_bytes(), now());
        read.unwrap()
    };
    let most = u64::try_from(OWED_ANSWERS).unwrap();
    for n in 1..=most {
        assert_eq!(send(&mut w.broker, n), Dispatched::Read, "{what} {n}");
    }
    let last = w.broker.instances[&reader.id].outbox.iter().last();
    let Some(Waiting::Answer { bytes, .. }) = last else {
        panic!("{what}: {last:?}");
    };
    let Ok(ToGuest::Reply {
        outcome: Err(error),
        ..
    }) = ToGuest::decode(bytes)
    else {
        panic!("{what}: not a refusal");
    };
    assert!(kind(&error), "{what}: {error:?}");
    assert_eq!(send(&mut w.broker, most + 1), Dispatched::Ended, "{what}");
    assert_eq!(ends(&w.broker, w.reader), [EndCause::Owed], "{what}");
}

/// A refusal waits as any answer does, whatever it is for.
#[test]
fn a_refusal_of_any_kind_is_owed() {
    let request = |n: u64, call: MethodCall| {
        let id = RequestId::new(n).unwrap();
        ToHost::Request {
            id,
            held: None,
            call,
        }
        .encode()
    };
    is_owed(
        "without a grant",
        |n| request(n, get(json!(0))),
        |error| matches!(error, ReplyError::Denied(DenyReason::NoGrant)),
    );
    is_owed(
        "a method the contract does not have",
        |n| format!(r#"{{"type":"request","id":{n},"method":"storage.nothing","params":{{}}}}"#),
        |error| {
            matches!(
                error,
                ReplyError::Invalid {
                    reason: InvalidReason::Method,
                    ..
                }
            )
        },
    );
    // The first hundred leave more waiting than its share.
    is_owed(
        "with more than its share waiting",
        |n| match n {
            1 => request(n, keep("big", sized(60_000))),
            2..=100 => request(n, read("big")),
            _ => request(n, MethodCall::StorageKeys),
        },
        |error| matches!(error, ReplyError::BudgetExceeded(Budget::MessageSize)),
    );
}

#[test]
fn the_answer_to_a_cancelled_request_is_not_owed() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let cancel = |guest: &Guest, broker: &mut Broker<MemoryDisk>, id: RequestId| {
        assert_eq!(guest.send(broker, &ToHost::Cancel(id)), Dispatched::Read);
    };
    for _ in 0..=OWED_ANSWERS {
        let id = reader.request(&mut w.broker, MethodCall::StorageKeys);
        cancel(&reader, &mut w.broker, id);
    }
    assert_eq!(w.broker.queued_bytes(w.reader), 0, "nothing waits");
    // Of five the third leaves, and the others keep their order.
    let [first, second, third, fourth, fifth] =
        [(); 5].map(|()| reader.request(&mut w.broker, MethodCall::StorageKeys));
    cancel(&reader, &mut w.broker, third);
    // One it took is no longer there to take back.
    let taken = reader.next(&mut w.broker, at(MADE_UP_MS)).unwrap();
    assert!(matches!(taken, ToGuest::Reply { id, .. } if id == first));
    cancel(&reader, &mut w.broker, first);
    assert_eq!(answered(&reader, &mut w.broker), [second, fourth, fifth]);
    assert_eq!(w.broker.queued_bytes(w.reader), 0);
    assert_eq!(ends(&w.broker, w.reader), []);
}

/// What other plugins and the clock bring an instance can leave more answers waiting than may,
/// and does not end it; nor does anything it sends then but a request.
#[test]
fn only_a_request_of_its_own_ends_an_instance_for_what_it_is_owed() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.grant(w.other, w.reader, EndpointKind::Service, "reader.list");
    let store = Guest::start(&mut w.broker, w.store);
    let mut other = Guest::start(&mut w.broker, w.other);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let list = || call(READER, CallKind::Service, "reader.list", json!(0));
    other.request(&mut w.broker, list());
    let (serves, _) = reader.call(&mut w.broker);
    reader.request(&mut w.broker, timer("tick", 1_000, None));
    // Three calls: the store answers one, it withdraws one, and one is left to its deadline.
    let made = [(); 3].map(|()| reader.request(&mut w.broker, get(json!(0))));
    let calls = store.frames(&mut w.broker);
    let Some(ToGuest::Call(first)) = calls.first() else {
        panic!("not a call: {calls:?}");
    };
    ask(&mut reader, &mut w.broker, OWED_ANSWERS - 1);
    assert_eq!(waiting(&reader, &w.broker), OWED_ANSWERS);

    let answer = store.answer(&mut w.broker, first.id, json!(1));
    assert_eq!(answer, Dispatched::Read);
    assert_eq!(waiting(&reader, &w.broker), OWED_ANSWERS + 1);
    let log = reader.send(&mut w.broker, &line("x"));
    let cancel = reader.send(&mut w.broker, &ToHost::Cancel(made[1]));
    let reply = reader.answer(&mut w.broker, serves, json!(1));
    assert_eq!([log, cancel, reply], [Dispatched::Read; 3]);
    other.request(&mut w.broker, list());
    let late = at(DEFAULTS.call_timeout_ms());
    w.broker.tick(late);
    assert_eq!(waiting(&reader, &w.broker), OWED_ANSWERS + 2);
    assert_eq!(ends(&w.broker, w.reader), []);

    reader.request_at(&mut w.broker, MethodCall::StorageKeys, late);
    assert_eq!(ends(&w.broker, w.reader), [EndCause::Owed]);
    assert_eq!(ends(&w.broker, w.store), []);
}

/// It ends alone: who called it is answered, its data and its timers stay, and the next call
/// starts its plugin again (while it is not suspended).
#[test]
fn an_instance_owed_too_much_ends_alone() {
    let mut w = world(false);
    let mut first = caller(&mut w, "acme.first", 10);
    let mut store = Guest::start(&mut w.broker, w.store);
    store.request(&mut w.broker, keep("note", json!("kept")));
    store.request(&mut w.broker, timer("tick", 1_000, None));
    let id = first.request(&mut w.broker, get(json!(0)));
    assert_eq!(store.frames(&mut w.broker).len(), 3);
    ask(&mut store, &mut w.broker, OWED_ANSWERS + 1);
    assert_eq!(ends(&w.broker, w.store), [EndCause::Owed]);
    let answer = first.reply(&mut w.broker, id);
    assert_eq!(answer, Err(ReplyError::Unavailable));

    first.request(&mut w.broker, get(json!(0)));
    assert_eq!(answered(&first, &mut w.broker), [], "the call is accepted");
    // A new instance begins once the requests of the last one are made up for.
    let run = w.broker.instance_of(w.store).unwrap();
    assert_eq!(w.broker.next_frame(run, now()), None);
    let mut again = Guest::start_at(&mut w.broker, w.store, at(MADE_UP_MS));
    again.request_at(&mut w.broker, read("note"), at(MADE_UP_MS));
    let frames = again.frames_at(&mut w.broker, at(MADE_UP_MS));
    assert!(matches!(frames.first(), Some(ToGuest::Call(_))));
    assert_eq!(reply_to(&frames, 1), Some(Ok(json!("kept"))));
    w.broker.tick(at(MADE_UP_MS));
    let frames = again.frames_at(&mut w.broker, at(MADE_UP_MS));
    assert_eq!(timer_events(&frames, "tick"), 1);
}

/// What the host sends of its own is never refused, so what causes it must bound it. A `cancel`
/// tells of a call the instance took, and it takes a call only after the cancels that waited
/// before it. So callers that give up each call as soon as it is taken, toward a provider that
/// then answers it, so its place is free and they call again, leave no more of them waiting than
/// the calls a provider may have.
#[test]
fn no_more_cancels_wait_than_the_calls_a_provider_may_have() {
    let mut w = world(false);
    let store = Guest::start(&mut w.broker, w.store);
    // So many callers, each with few calls, take every place.
    const CALLERS: usize = PROVIDER_CALLS / FEW_CALLS;
    let mut callers: [Guest; CALLERS] = std::array::from_fn(|n| {
        let n = 10 + u8::try_from(n).unwrap();
        caller(&mut w, &format!("acme.caller{n}"), n)
    });
    let mut open = VecDeque::new();
    for n in 0..PROVIDER_CALLS {
        let who = n % CALLERS;
        let id = callers[who].request(&mut w.broker, get(json!(0)));
        open.push_back((who, id));
    }
    let mut most = 0;
    for round in 1..=8 * PROVIDER_CALLS {
        let at = at(WITHIN_PACE_MS * u64::try_from(round).unwrap());
        let frame = w.broker.next_frame(store.id, at).unwrap();
        if let ToGuest::Call(call) = ToGuest::decode(&frame).unwrap() {
            let (who, id) = open.pop_front().unwrap();
            callers[who].send(&mut w.broker, &ToHost::Cancel(id));
            store.answer(&mut w.broker, call.id, json!(0));
            let id = callers[who].request_at(&mut w.broker, get(json!(0)), at);
            open.push_back((who, id));
        }
        let items = w.broker.instances[&store.id].outbox.iter();
        let cancels = items.filter(|item| matches!(item, Waiting::Cancel(_)));
        most = most.max(cancels.count());
    }
    assert_eq!(most, PROVIDER_CALLS);
    for caller in callers {
        let refused = answered(&caller, &mut w.broker);
        assert_eq!(refused, [], "every call was accepted");
    }
}

/// An empty answer takes several times the bytes it is long, so every item that waits counts
/// its place too, until it leaves; and the input of a call what it weighs.
#[test]
fn what_waits_counts_what_it_takes_beside_its_text() {
    let mut w = world(false);
    let mut first = caller(&mut w, "acme.first", 10);
    let store = Guest::start(&mut w.broker, w.store);
    // Of three calls one is taken and one withdrawn: what the last counts is left.
    let inputs = ["one", "another", "the last"];
    let [_, second, _] = inputs.map(|input| first.request(&mut w.broker, get(json!(input))));
    let counted = |inputs: &[&str]| -> usize {
        let weigh = inputs.iter().map(|input| json(json!(input)).weight());
        weigh.map(|weight| weight + ITEM_BYTES).sum()
    };
    assert_eq!(w.broker.queued_bytes(w.store), counted(&inputs));
    assert!(w.broker.next_frame(store.id, now()).is_some());
    assert_eq!(w.broker.queued_bytes(w.store), counted(&inputs[1..]));
    first.send(&mut w.broker, &ToHost::Cancel(second));
    assert_eq!(w.broker.queued_bytes(w.store), counted(&inputs[2..]));
    let _ = store.call(&mut w.broker);
    assert_eq!(w.broker.queued_bytes(w.store), 0);

    let mut reader = Guest::start(&mut w.broker, w.reader);
    ask(&mut reader, &mut w.broker, 3);
    let counted = w.broker.queued_bytes(w.reader);
    let taken = std::iter::from_fn(|| w.broker.next_frame(reader.id, now()));
    let text: usize = taken.map(|frame| frame.len()).sum();
    assert_eq!(counted, text + 3 * ITEM_BYTES);
    assert_eq!(w.broker.queued_bytes(w.reader), 0);

    let id = reader.request(&mut w.broker, timer("tick", 1_000, None));
    assert!(reader.reply(&mut w.broker, id).is_ok());
    w.broker.tick(at(1_000));
    assert_eq!(w.broker.queued_bytes(w.reader), "tick".len() + ITEM_BYTES);
    assert!(w.broker.next_frame(reader.id, at(1_000)).is_some());
    assert_eq!(w.broker.queued_bytes(w.reader), 0);
}

/// A text that is written a piece at a time may hold twice the room it needs; an answer waits
/// in no more than it counts.
#[test]
fn an_answer_waits_in_the_room_it_counts() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    reader.request(&mut w.broker, keep("big", json!("x".repeat(60_000))));
    reader.request(&mut w.broker, read("big"));
    let last = w.broker.instances[&reader.id].outbox.iter().last();
    let Some(answer @ Waiting::Answer { bytes, .. }) = last else {
        panic!("not an answer: {last:?}");
    };
    let room = bytes.capacity();
    assert!(bytes.len() > 60_000 && room <= answer.cost(), "{room}");
}

/// The most that can wait for an installation, as `QUEUED_BYTES` tells it: the share, the last
/// answer that share allowed and those of the calls in flight, each of the longest, a refusal of
/// the longest place for every answer that may wait, what the person did, the last of it a text that
/// had its place, and what the host sends of its own.
#[test]
fn what_can_wait_at_most_adds_up() {
    let frame = |outcome: &str| {
        let text = format!(r#"{{"type":"reply","id":{},{outcome}}}"#, (1u64 << 53) - 1);
        assert!(ToGuest::decode(text.as_bytes()).is_ok(), "{text}");
        text.len()
    };
    let place = "p".repeat(limits::FIELD_BYTES - 1);
    let refusal = cost(frame(&format!(
        r#""error":{{"code":"invalid","reason":"params","field":"/{place}"}}"#
    )));
    let answer = cost(frame(r#""result":0"#) + limits::VALUE_BYTES);
    let last = CallId::new((1u64 << 53) - 1).unwrap();
    let cancel = cost(ToGuest::Cancel(last).encode().len());
    let [calls, timers] =
        [DEFAULTS.pending_calls(), DEFAULTS.timers()].map(|n| usize::try_from(n).unwrap());
    // One `visible` for each surface: what the person did has a share of its own.
    let shown = cost(size_of::<Happened>() + limits::NAME_BYTES);
    let own = PROVIDER_CALLS * cancel
        + timers * cost(limits::NAME_BYTES)
        + (limits::WIDGETS + limits::PANELS) * shown;
    let answers = (1 + calls) * answer + OWED_ANSWERS * refusal;
    let acts = ACTS_BYTES + 3 * limits::TEXT_DATA_UNITS;
    let most = QUEUED_BYTES + answers + acts + own;
    assert!((13_400_000..13_600_000).contains(&most), "{most}");
}

/// A script that asks a thousand times for each answer it takes, through the host's pump: the
/// instance ends in its second turn, which comes once it made up for the first. Three such ends
/// suspend its plugin, and another plugin still has its turns.
#[test]
fn a_plugin_that_never_stops_asking_is_suspended() {
    let mut lab = lab::Lab::new(world(false));
    let ask = |guest: &mut crate::testing::Guest<'_>| {
        for _ in 0..1_000 {
            guest.request(MethodCall::StorageKeys);
        }
    };
    lab.script(READER, move || {
        // Were it never ended, it would stop by itself long after, and the test would say so.
        let mut turns = 1;
        on_start(ask, move |_, guest| {
            turns += 1;
            if turns < 10 {
                ask(guest);
            }
        })
    });
    lab.script(STORE, lab::echo);
    for n in 1..=3 {
        let turn = u64::try_from(2 * n).unwrap();
        lab.wake(lab.reader, at((turn - 2) * MADE_UP_MS));
        assert_eq!(lab.seen(READER).len(), 1);
        lab.pump(at((turn - 1) * MADE_UP_MS));
        assert_eq!(lab.seen(READER).len(), 1);
        let broker = lab.host.broker();
        assert_eq!(ends(broker, lab.reader), vec![EndCause::Owed; n]);
        assert_eq!(broker.instance_of(lab.reader), None);
    }
    let run = lab
        .host
        .broker()
        .registry
        .get(lab.reader)
        .map(|plugin| plugin.run);
    assert_eq!(run, Some(Run::Suspended));
    let store = lab.wake(lab.store, at(6 * MADE_UP_MS));
    assert_eq!(lab.host.broker().instance_of(lab.store), Some(store));
    assert!(!lab.seen(STORE).is_empty(), "it had its turn");
}
