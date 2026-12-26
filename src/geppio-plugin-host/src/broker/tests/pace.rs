//! The pace of a plugin's requests. What comes past it is done and owed by the plugin, whichever of
//! its instances asked (`rate.rs`); and one with much of its own waiting takes up nothing more
//! (`made_in.rs`). Whom a request that waited is for is in `chains.rs` and `gestures.rs`.

use geppio_plugin_api::protocol::{HeldId, MethodCall, ToGuest, ToHost};
use geppio_plugin_api::{CallKind, EndpointKind, FrameProblem};
use serde_json::json;

use super::*;
use crate::broker::{EndCause, HELD_BUSY, LOG_BURST};

/// `guest` asks `n` times.
fn ask(guest: &mut Guest, broker: &mut Broker<MemoryDisk>, n: usize) {
    for _ in 0..n {
        guest.request(broker, MethodCall::StorageKeys);
    }
}

#[test]
fn a_new_instance_begins_once_the_last_one_is_made_up_for() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    // Thirty past the burst: half a second.
    ask(&mut reader, &mut w.broker, 150);
    w.broker.stop(w.reader, now()).unwrap();
    let next = w.broker.activate(w.reader, StartReason::Demand, now());
    let next = Guest {
        id: next.unwrap(),
        next: 0,
    };
    assert!(w.broker.throttled(next.id, now().after(499)));
    assert_eq!(next.next(&mut w.broker, now().after(499)), None);
    let init = next.next(&mut w.broker, now().after(500));
    assert!(matches!(init, Some(ToGuest::Init(_))), "{init:?}");
}

/// Its author reads why it is slow. A wait of a second or less says nothing.
#[test]
fn a_long_wait_is_told_in_the_plugins_log() {
    for (asked, told) in [(180, 0), (181, 1), (1_000, 1)] {
        let mut w = world(false);
        let mut reader = Guest::start(&mut w.broker, w.reader);
        ask(&mut reader, &mut w.broker, asked);
        let lines: Vec<&str> = w.broker.log(w.reader).map(|line| line.raw()).collect();
        assert_eq!(lines.len(), told, "{asked}: {lines:?}");
        assert!(
            lines
                .iter()
                .all(|line| line.starts_with("61 requests came faster than 60 a second")),
            "{lines:?}"
        );
    }
}

/// The host's line takes nothing from what the plugin may log, and is there whatever it logged.
#[test]
fn the_hosts_word_is_not_among_the_lines_a_plugin_may_write() {
    let burst = usize::try_from(LOG_BURST).unwrap();
    for (before, after) in [(0, burst), (burst, 0), (burst + 5, 0)] {
        let mut w = world(false);
        let mut reader = Guest::start(&mut w.broker, w.reader);
        let log = |w: &mut World<MemoryDisk>, reader: &Guest, n: usize| {
            for _ in 0..n {
                reader.raw(
                    &mut w.broker,
                    r#"{"type":"log","level":"info","message":"its own"}"#,
                );
            }
        };
        log(&mut w, &reader, before);
        ask(&mut reader, &mut w.broker, 181);
        log(&mut w, &reader, after);
        let lines = w.broker.log(w.reader).map(|line| line.raw());
        let (own, hosts): (Vec<&str>, Vec<&str>) = lines.partition(|line| *line == "its own");
        assert_eq!((own.len(), hosts.len()), (burst, 1), "{before}: {hosts:?}");
        let past = u64::try_from(before + after - burst).unwrap();
        assert_eq!(w.broker.log_dropped(w.reader), past, "{before}");
    }
}

/// The three usual plugins, all started: the reader calls the store and the other calls the reader.
/// The reader made a call that is not answered, and requests of `held` deliveries of it wait.
fn waiting(held: usize) -> (World<MemoryDisk>, Guest, Guest, Guest) {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.grant(w.other, w.reader, EndpointKind::Service, "reader.list");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let other = Guest::start(&mut w.broker, w.other);
    reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    for n in 1..=u64::try_from(held).unwrap() {
        reader.holds(&mut w.broker, n);
    }
    (w, reader, store, other)
}

/// The other plugin calls the reader.
fn calls_it(w: &mut World<MemoryDisk>, other: &mut Guest) {
    let list = call(READER, CallKind::Service, "reader.list", json!(0));
    other.request(&mut w.broker, list);
}

#[test]
fn a_plugin_with_much_waiting_takes_up_nothing_more_while_an_answer_comes() {
    let (mut w, reader, _, mut other) = waiting(HELD_BUSY - 1);
    calls_it(&mut w, &mut other);
    assert!(w.broker.has_work(reader.id));
    let begun = reader.next(&mut w.broker, now());
    assert!(matches!(begun, Some(ToGuest::Call(_))), "{begun:?}");

    // With one more it takes only its answers.
    let (mut w, reader, store, mut other) = waiting(HELD_BUSY);
    calls_it(&mut w, &mut other);
    assert!(!w.broker.has_work(reader.id), "or the thread would spin");
    assert_eq!(reader.next(&mut w.broker, now()), None);
    let (asked, _) = store.call(&mut w.broker);
    store.answer(&mut w.broker, asked, json!("a note"));
    let answer = reader.next(&mut w.broker, now());
    assert!(matches!(answer, Some(ToGuest::Reply { .. })), "{answer:?}");
    // None is to come any more, so nothing would let go what waits: it goes on with the call.
    let begun = reader.next(&mut w.broker, now());
    assert!(matches!(begun, Some(ToGuest::Call(_))), "{begun:?}");

    // Or once one of them is through.
    let (mut w, reader, _, mut other) = waiting(HELD_BUSY);
    calls_it(&mut w, &mut other);
    let freed = ToHost::Freed(HeldId::new(7).unwrap());
    assert_eq!(reader.send(&mut w.broker, &freed), Dispatched::Read);
    let begun = reader.next(&mut w.broker, now());
    assert!(matches!(begun, Some(ToGuest::Call(_))), "{begun:?}");
}

/// The shipped prelude never sends one of these. The channel refuses them, and the instance ends, a
/// failure of its plugin.
#[test]
fn a_number_that_is_not_open_ends_the_instance() {
    let id = |n| HeldId::new(n).unwrap();
    let request = ToHost::Request {
        id: RequestId::new(1).unwrap(),
        held: Some(id(1)),
        call: MethodCall::StorageKeys,
    };
    for frame in [ToHost::Held(id(2)), ToHost::Freed(id(1)), request] {
        let mut w = world(false);
        let reader = Guest::start(&mut w.broker, w.reader);
        assert_eq!(reader.send(&mut w.broker, &frame), Dispatched::Ended);
        let end = w.broker.ends(w.reader).last().unwrap();
        assert_eq!(end.cause, EndCause::Frame(FrameProblem::Sequence));
        assert!(end.cause.failure());
    }
}
