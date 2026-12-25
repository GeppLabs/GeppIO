//! A plugin's timers as its instances set and clear them (`broker/timers.rs`): when one fires
//! next, and what becomes of the event it fired, while a module starts and afterwards.

use geppio_plugin_api::protocol::{MethodCall, StartReason, ToGuest, ToHost};

use super::lab::*;
use super::*;
use crate::broker::IDLE_MS;

/// `timer.clear` of `name`.
fn clear(name: &str) -> MethodCall {
    MethodCall::TimerClear {
        name: Name::parse(name).unwrap(),
    }
}

/// `timer.set` of `tick`, in idle times.
fn tick(after: u64, every: Option<u64>) -> MethodCall {
    timer("tick", after * IDLE_MS, every.map(|every| every * IDLE_MS))
}

/// When the reader's only timer is due, in idle times from the start of the test; `None` when it
/// has none.
fn due(w: &World<MemoryDisk>) -> Option<u64> {
    let timers: Vec<_> = w.broker.timers.of(&installation(READER, 1)).collect();
    assert!(timers.len() < 2, "{timers:?}");
    let (_, timer) = timers.first()?;
    Some(timer.due.since(now().monotonic) / IDLE_MS)
}

/// The event of a timer that was cleared while it waited never comes, whether the timer repeats
/// or fired its only time.
#[test]
fn a_cleared_timer_takes_its_waiting_event_along() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    for (name, every) in [("a", None), ("b", Some(1_000)), ("c", None)] {
        reader.request(&mut w.broker, timer(name, 1_000, every));
    }
    assert_eq!(reader.frames(&mut w.broker).len(), 3);
    w.broker.tick(at(1_000));
    for name in ["a", "b"] {
        reader.request_at(&mut w.broker, clear(name), at(1_000));
    }
    let came = |frames: &[ToGuest]| ["a", "b", "c"].map(|name| timer_events(frames, name));
    assert_eq!(came(&reader.frames(&mut w.broker)), [0, 0, 1]);
    w.broker.tick(at(2_000));
    assert_eq!(came(&reader.frames(&mut w.broker)), [0, 0, 0]);
}

/// Setting a timer again says when it fires next; the event it fired before still comes, once.
#[test]
fn a_timer_set_again_keeps_the_event_it_fired() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    reader.request(&mut w.broker, timer("tick", 1_000, Some(1_000)));
    assert_eq!(reader.frames(&mut w.broker).len(), 1);
    w.broker.tick(at(1_000));
    reader.request_at(&mut w.broker, timer("tick", 5_000, None), at(1_000));
    let came = |second: u64| {
        w.broker.tick(at(second * 1_000));
        timer_events(&reader.frames(&mut w.broker), "tick")
    };
    assert_eq!([1, 5, 6, 12].map(came), [1, 0, 1, 0]);
}

/// What the module of a plugin asks for as it starts, `asked`, when its timer `tick`, set for
/// every two idle times, has just started it: how many of its events the instance then takes,
/// once it started, and when the timer is due next.
fn started_by_its_timer(asked: Vec<MethodCall>) -> (usize, Option<u64>) {
    let mut w = world(false);
    let mut first = Guest::start(&mut w.broker, w.reader);
    first.request(&mut w.broker, tick(2, Some(2)));
    assert_eq!(first.frames(&mut w.broker).len(), 1);
    w.broker.tick(at(IDLE_MS));
    assert_eq!(w.broker.instance_of(w.reader), None, "suspended");
    w.broker.tick(at(2 * IDLE_MS));
    let id = w.broker.instance_of(w.reader).unwrap();
    let mut second = Guest { id, next: 0 };
    assert_eq!(second.frames(&mut w.broker).len(), 1, "its `init`");
    for call in asked {
        let what = format!("{call:?}");
        let id = second.request_at(&mut w.broker, call, at(2 * IDLE_MS));
        assert!(second.reply(&mut w.broker, id).is_ok(), "{what}");
    }
    second.send(&mut w.broker, &ToHost::Started);
    (timer_events(&second.frames(&mut w.broker), "tick"), due(&w))
}

/// A module sets its timers as it starts, and some clear them first. Neither undoes the event
/// that started the plugin, or it would never see one. What it asked for of the timer holds.
#[test]
fn a_start_takes_the_event_that_started_it_whatever_it_asks_of_the_timer() {
    let cases = [
        (vec![], Some(4)),
        (vec![tick(2, Some(2))], Some(4)),
        (vec![tick(1, None)], Some(3)),
        (vec![clear("tick"), tick(2, Some(2))], Some(4)),
        (vec![clear("tick")], None),
    ];
    for (n, (asked, next)) in cases.into_iter().enumerate() {
        assert_eq!(started_by_its_timer(asked), (1, next), "case {n}");
    }
}

/// When the reader's timer is due, one that its first instance set for every ten idle times, once
/// the next instance, started by something else after five, asked for `asked`: as its module
/// starts, or after it `started`.
fn due_once_asked(started: bool, asked: Vec<MethodCall>) -> Option<u64> {
    let mut w = world(false);
    let mut first = Guest::start(&mut w.broker, w.reader);
    first.request(&mut w.broker, tick(10, Some(10)));
    assert_eq!(first.frames(&mut w.broker).len(), 1);
    w.broker.tick(at(IDLE_MS));
    assert_eq!(w.broker.instance_of(w.reader), None, "suspended");
    let halfway = at(5 * IDLE_MS);
    let id = w
        .broker
        .activate(w.reader, StartReason::Demand, halfway)
        .unwrap();
    let mut second = Guest { id, next: 0 };
    assert_eq!(second.frames(&mut w.broker).len(), 1, "its `init`");
    if started {
        second.send(&mut w.broker, &ToHost::Started);
    }
    for call in asked {
        second.request_at(&mut w.broker, call, halfway);
    }
    due(&w)
}

/// A plugin that others start more often than its timer fires would never see it fire if each
/// start began the wait anew: a timer that a module sets with the numbers it has goes on. Other
/// numbers, one that was cleared first and one set after the start begin anew.
#[test]
fn a_timer_a_start_sets_as_it_was_goes_on_as_it_was() {
    let same = || tick(10, Some(10));
    assert_eq!(due_once_asked(false, vec![same()]), Some(10));
    assert_eq!(due_once_asked(false, vec![same(), same()]), Some(10));
    for (started, asked, next) in [
        (false, vec![tick(9, Some(10))], 14),
        (false, vec![tick(10, Some(9))], 15),
        (false, vec![tick(10, None)], 15),
        (false, vec![clear("tick"), same()], 15),
        (true, vec![same()], 15),
    ] {
        let what = format!("{asked:?}, started: {started}");
        assert_eq!(due_once_asked(started, asked), Some(next), "{what}");
    }
}
