//! A delivery that takes more turns than one (`turns.rs`): the runtime ended a turn with work left,
//! since its plugin wrote so much of answers in it, and the host goes on with it without a frame.
//! Whether the engine's module ends its turns so is its crate's to show.

use std::cell::RefCell;
use std::rc::Rc;

use geppio_plugin_api::protocol::{DenyReason, ReplyError, ToGuest};
use geppio_plugin_api::{CallKind, EndpointKind};
use serde_json::{Value, json};

use super::caps::{get, may_call};
use super::lab::*;
use super::*;
use crate::broker::{Due, EndCause, FEW_CALLS, IDLE_MS, KEPT_CALLS, PROVIDER_CALLS};
use crate::plugin_host::Pumped;
use crate::runtime::Breach;
use crate::testing::{self, Script};

/// The most calls that one plugin may have unanswered.
const CALLS: usize = 32;

/// What happened, in order.
type Told = Rc<RefCell<Vec<String>>>;

fn tell(told: &Told, what: &str) {
    told.borrow_mut().push(what.to_owned());
}

/// Answers the last of `calls`, computing for `ms`, and leaves the others, each to a turn of its
/// own; `then`, once none is left.
fn one_a_turn(
    mut calls: Vec<CallId>,
    ms: u64,
    told: Told,
    then: fn(&mut testing::Guest<'_>),
    guest: &mut testing::Guest<'_>,
) {
    let Some(call) = calls.pop() else {
        tell(&told, "nothing left");
        then(guest);
        return;
    };
    guest.compute(ms);
    guest.reply(call, json(json!("done")));
    tell(&told, "answered");
    guest.leave(move |guest| one_a_turn(calls, ms, told, then, guest));
}

/// Says that there is more, for ever.
fn again(guest: &mut testing::Guest<'_>) {
    guest.leave(again);
}

/// A script that takes `calls` calls, then answers them by [`one_a_turn`]; it tells of each frame.
fn slowly(calls: usize, ms: u64, told: &Told, then: fn(&mut testing::Guest<'_>)) -> Script {
    let told = Rc::clone(told);
    let mut waiting = Vec::new();
    testing::starting(move |frame, guest| {
        if let ToGuest::Call(call) = frame {
            tell(&told, "a call");
            waiting.push(call.id);
            if waiting.len() == calls {
                let calls = std::mem::take(&mut waiting);
                one_a_turn(calls, ms, Rc::clone(&told), then, guest);
            }
        }
    })
}

/// A plugin that calls the reader so many times as it starts.
fn calling(calls: usize) -> impl Fn() -> Script {
    move || {
        on_start(
            move |guest| {
                for _ in 0..calls {
                    guest.request(call(READER, CallKind::Service, "reader.list", json!(0)));
                }
            },
            |_, _| {},
        )
    }
}

/// The usual plugins, the other one allowed to call the reader, in the lab that `make` makes.
fn driven(make: fn(World<MemoryDisk>) -> Lab) -> (Lab, InstallationId) {
    let mut w = world(false);
    w.grant(w.other, w.reader, EndpointKind::Service, "reader.list");
    let other = w.other;
    (make(w), other)
}

/// Starts `plugin`, which runs with the next pump.
fn activate(lab: &mut Lab, plugin: InstallationId) {
    let broker = lab.host.broker_mut();
    broker.activate(plugin, StartReason::Demand, now()).unwrap();
}

/// What each call of the other plugin came to.
fn outcomes(lab: &mut Lab) -> Vec<Result<Value, ReplyError>> {
    let frames = lab.seen(OTHER).into_iter();
    let replies = frames.filter_map(|frame| match frame {
        ToGuest::Reply { outcome, .. } => Some(outcome.map(|value| value.value().clone())),
        _ => None,
    });
    replies.collect()
}

#[test]
fn a_delivery_goes_on_before_any_other_frame_of_its_plugin() {
    let (mut lab, other) = driven(Lab::new);
    let told = Told::default();
    let shared = Rc::clone(&told);
    lab.script(READER, move || slowly(3, 0, &shared, |_| {}));
    lab.script(OTHER, calling(4));
    lab.wake(other, now());
    let calls = ["a call"; 3];
    let turns = ["answered", "answered", "answered", "nothing left"];
    assert_eq!(
        *told.borrow(),
        [&calls[..], &turns[..], &["a call"][..]].concat()
    );
    assert_eq!(outcomes(&mut lab), vec![Ok(json!("done")); 3]);
}

/// The store always has something to do, and does it between any two turns of the reader's.
#[test]
fn the_others_have_their_turns_before_a_delivery_goes_on() {
    let (mut lab, other) = driven(Lab::new);
    let told = Told::default();
    let shared = Rc::clone(&told);
    lab.script(READER, move || slowly(3, 0, &shared, |_| {}));
    let shared = Rc::clone(&told);
    lab.script(STORE, move || {
        let told = Rc::clone(&shared);
        on_start(
            |guest| {
                guest.request(read("n"));
            },
            move |_, guest| {
                tell(&told, "the store");
                guest.request(read("n"));
            },
        )
    });
    lab.script(OTHER, calling(3));
    let store = lab.store;
    activate(&mut lab, store);
    activate(&mut lab, other);
    // All in one pump, in which the store has turns for four rows.
    assert_eq!(lab.host.pump(PUMP_MS), Pumped::More);
    let told = told.borrow();
    let parts: Vec<_> = told.split(|what| what == "answered").collect();
    assert_eq!(parts.len(), 4, "{told:?}");
    for between in &parts[1..3] {
        assert!(between.contains(&"the store".to_owned()), "{told:?}");
    }
}

/// A plugin that calls the store so many times as it starts and tells of each answer. An `eager`
/// one calls once more at the first of them.
fn asking(calls: usize, mut eager: bool, told: &Told) -> Script {
    let told = Rc::clone(told);
    on_start(
        move |guest| {
            for n in 0..calls {
                guest.request(get(json!(n)));
            }
        },
        move |frame, guest| {
            if let ToGuest::Reply { .. } = frame {
                tell(&told, "heard");
                if std::mem::take(&mut eager) {
                    tell(&told, "one more");
                    guest.request(get(json!(0)));
                }
            }
        },
    )
}

/// The bound of `turns.rs`, which nothing counts: a provider with every one of its places taken
/// answers one call a turn and says each time, and then for ever, that there is more. It goes on as
/// often as it held calls and not once more; another plugin has a turn between any two; and a call
/// that comes meanwhile is handed over only once it is through.
#[test]
fn a_delivery_goes_on_no_more_often_than_its_plugin_held_calls() {
    let mut w = world(false);
    let second = PROVIDER_CALLS - KEPT_CALLS - CALLS;
    let places = [CALLS, second, FEW_CALLS, FEW_CALLS, FEW_CALLS, FEW_CALLS];
    assert_eq!(places.iter().sum::<usize>(), PROVIDER_CALLS);
    let ids = [10, 11, 12, 13, 14, 15].map(|n: u8| (n, format!("acme.caller{n}")));
    let callers = ids.map(|(n, id)| (may_call(&mut w, &id, n), id));
    let mut lab = Lab::new(w);
    let told = Told::default();
    let shared = Rc::clone(&told);
    lab.script(STORE, move || slowly(PROVIDER_CALLS, 0, &shared, again));
    for ((caller, id), calls) in callers.into_iter().zip(places) {
        // The last of them is answered first, and its place is free for one more.
        let eager = id == "acme.caller15";
        let shared = Rc::clone(&told);
        lab.script(&id, move || asking(calls, eager, &shared));
        lab.wake(caller, now());
    }

    let told = told.borrow();
    let theirs = ["heard", "one more"];
    let store: Vec<&String> = told
        .iter()
        .filter(|what| !theirs.contains(&what.as_str()))
        .collect();
    let mut expected = vec!["a call"; PROVIDER_CALLS];
    expected.extend(["answered"; PROVIDER_CALLS]);
    // One turn more, the last it is given though it says that there is more, and then that call.
    expected.extend(["nothing left", "a call"]);
    assert_eq!(store, expected);
    let parts: Vec<_> = told.split(|what| what == "answered").collect();
    let between = &parts[1..PROVIDER_CALLS];
    let with = |what: &str| {
        let has = |part: &&&[String]| part.iter().any(|one| one == what);
        between.iter().filter(has).count()
    };
    assert_eq!(with("heard"), between.len());
    assert_eq!(with("one more"), 1, "it came meanwhile");
    assert_ne!(lab.host.next_due(), Due::Now, "nothing waits");
}

/// The host does not take the runtime's word for it: a turn that says there is more and answered
/// nothing is the last. That ends no plugin: what it left runs with its next delivery. And its time
/// counts in the minute like any other's.
#[test]
fn saying_that_there_is_more_brings_no_turn_without_an_answer() {
    let (mut lab, other) = driven(Lab::timed);
    let told = Told::default();
    let shared = Rc::clone(&told);
    lab.script(READER, move || {
        let told = Rc::clone(&shared);
        testing::starting(move |_, guest| {
            tell(&told, "delivered");
            guest.compute(300);
            let told = Rc::clone(&told);
            guest.leave(move |guest| {
                tell(&told, "went on");
                guest.compute(50);
            });
        })
    });
    lab.script(OTHER, calling(2));
    lab.wake(other, now());
    assert_eq!(*told.borrow(), ["delivered", "delivered", "went on"]);
    assert_ne!(lab.host.next_due(), Due::Now, "nothing waits");
    let broker = lab.host.broker();
    assert!(broker.instance_of(lab.reader).is_some());
    let at = lab.clock.now();
    assert_eq!(broker.computed_us(lab.reader, at), 650_000);
}

/// Eight turns of 1.9 s: none is past the 2 s that one has, and together they use up the 15 s of a
/// minute. The two answers left wait for the next, and the plugin stays for them, whose callers
/// have long stopped waiting.
#[test]
fn each_turn_has_the_whole_time_and_all_count_in_the_minute() {
    let (mut lab, other) = driven(Lab::timed);
    let told = Told::default();
    let shared = Rc::clone(&told);
    lab.script(READER, move || slowly(10, 1_900, &shared, |_| {}));
    lab.script(OTHER, calling(10));
    lab.wake(other, now());
    let instance = lab.host.broker().instance_of(lab.reader);
    let answered = |told: &Told| {
        let told = told.borrow();
        told.iter().filter(|what| *what == "answered").count()
    };
    assert_eq!(answered(&told), 8);
    let at = lab.clock.now();
    assert_eq!(lab.host.broker().computed_us(lab.reader, at), 15_200_000);
    // Past the callers' patience and what an idle instance is let live.
    for second in 1..=(IDLE_MS / 1_000 + 10) {
        lab.tick(at.after(second * 1_000));
        assert_eq!(lab.host.broker().instance_of(lab.reader), instance);
        assert_ne!(lab.host.next_due(), Due::Now, "the thread sleeps");
    }
    assert_eq!(answered(&told), 8);
    // The first of the turns ended in the second after `now`, which leaves the minute then.
    let returns = now().monotonic.after(61_000);
    assert_eq!(lab.host.next_due(), Due::At(returns));
    lab.tick(at.after(61_000));
    assert_eq!(answered(&told), 10);
    assert!(lab.host.broker().ends(lab.reader).next().is_none());
}

/// The same with every call answered, so that no caller and no frame stands for the plugin: what its
/// last turn left keeps it, and is what the thread wakes for once the minute allows it.
#[test]
fn what_a_turn_left_is_gone_on_with_though_every_call_has_its_answer() {
    let (mut lab, other) = driven(Lab::timed);
    let told = Told::default();
    let shared = Rc::clone(&told);
    lab.script(READER, move || slowly(8, 1_900, &shared, |_| {}));
    lab.script(OTHER, calling(8));
    lab.wake(other, now());
    let instance = lab.host.broker().instance_of(lab.reader);
    let last = |told: &Told| told.borrow().last().cloned().unwrap();
    assert_eq!(outcomes(&mut lab), vec![Ok(json!("done")); 8]);
    assert_eq!(last(&told), "answered");
    let at = lab.clock.now();
    for second in 1..=(IDLE_MS / 1_000 + 10) {
        lab.tick(at.after(second * 1_000));
        assert_eq!(lab.host.broker().instance_of(lab.reader), instance);
    }
    let returns = now().monotonic.after(61_000);
    assert_eq!(lab.host.next_due(), Due::At(returns));
    assert_eq!(last(&told), "answered");
    lab.tick(at.after(61_000));
    assert_eq!(last(&told), "nothing left");
}

/// What ends a plugin between two turns ends it as at any other time: the callers that have no
/// answer hear that it is unavailable, and nothing of the delivery is gone on with.
#[test]
fn a_plugin_that_ends_between_two_turns_leaves_its_callers_unavailable() {
    enum How {
        Stopped,
        Replaced,
        Fails,
    }
    for how in [How::Stopped, How::Replaced, How::Fails] {
        let (mut lab, other) = driven(Lab::timed);
        let told = Told::default();
        let shared = Rc::clone(&told);
        let fails = matches!(how, How::Fails);
        lab.script(READER, move || {
            let told = Rc::clone(&shared);
            let mut waiting = Vec::new();
            testing::starting(move |frame, guest| {
                let ToGuest::Call(call) = frame else { return };
                waiting.push(call.id);
                if waiting.len() < 3 {
                    return;
                }
                guest.compute(30);
                guest.reply(waiting[0], json(json!("done")));
                tell(&told, "answered");
                let (told, second) = (Rc::clone(&told), waiting[1]);
                guest.leave(move |guest| {
                    tell(&told, "went on");
                    if fails {
                        guest.breach(Breach::Trap);
                    }
                    guest.reply(second, json(json!("done")));
                });
            })
        });
        lab.script(OTHER, calling(3));
        activate(&mut lab, other);
        // A pump that has time for one turn: it ends between the two.
        let pumps = (0..100).take_while(|_| {
            lab.host.pump(1);
            told.borrow().is_empty()
        });
        assert!(pumps.count() < 100, "it answered");
        assert_eq!(*told.borrow(), ["answered"]);
        let at = lab.clock.now();
        let (reader, went_on) = (lab.reader, if fails { 1 } else { 0 });
        match how {
            How::Stopped => lab.control(at).stop(reader).unwrap(),
            How::Replaced => {
                let (after, manifest) = (installation(READER, 1), reader_manifest());
                let mut control = lab.control(at);
                control.update(reader, after, manifest, Vec::new()).unwrap();
            }
            How::Fails => {}
        }
        lab.pump(at);
        assert_eq!(told.borrow().len(), 1 + went_on);
        assert_eq!(
            outcomes(&mut lab),
            [
                Ok(json!("done")),
                Err(ReplyError::Unavailable),
                Err(ReplyError::Unavailable)
            ]
        );
        let ended = lab.ended(reader);
        assert_eq!(
            matches!(ended, Some(EndCause::Breach(Breach::Trap))),
            fails,
            "{ended:?}"
        );
    }
}

/// It is still the same delivery: what the plugin asks in a turn that goes on, for a call it
/// answered in the one before, carries the caller.
#[test]
fn what_a_turn_that_goes_on_asks_is_of_its_delivery() {
    let mut w = world(true);
    w.grant(w.reader, w.store, EndpointKind::Command, "store.put");
    w.grant(w.other, w.reader, EndpointKind::Service, "reader.list");
    let other = w.other;
    let mut lab = Lab::new(w);
    lab.script(READER, || {
        testing::starting(|frame, guest| {
            if let ToGuest::Call(call) = frame {
                guest.reply(call.id, json(json!("done")));
                guest.leave(|guest| {
                    let one = json!(1);
                    guest.request(super::call(STORE, CallKind::Command, "store.put", one));
                });
            }
        })
    });
    lab.script(OTHER, calling(1));
    lab.wake(other, now());
    let reader = lab.seen(READER);
    assert_eq!(
        reply_to(&reader, 1),
        Some(Err(ReplyError::Denied(DenyReason::Chain)))
    );
}
