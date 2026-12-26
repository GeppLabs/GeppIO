//! Each budget at its limit and one past it, driven by the host with scripted plugins: memory
//! and computation time end the instance (failures), the time share throttles, log lines past
//! their limit are dropped and counted (never a failure, and a flood only a thousand past it),
//! a turn's other frames are bounded, and a refused request is no failure, so no plugin can get
//! another suspended by driving it into refusals (what an instance may be owed is in `owed.rs`).

use std::cell::Cell;
use std::rc::Rc;

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{Event, ReplyError, ToGuest};
use geppio_plugin_api::{Budget, EndpointKind};
use serde_json::json;

use super::lab::*;
use super::*;
use crate::broker::{EndCause, LOG_BURST, LOG_PER_SECOND, Run};
use crate::runtime::Breach;
use crate::runtime::{MAX_TURN_FRAMES, TURN_DROPPED_LOGS, TURN_LOG_LINES};
use crate::testing;

fn failures(lab: &Lab, installation: InstallationId) -> usize {
    lab.host
        .broker()
        .registry
        .get(installation)
        .map_or(0, |plugin| plugin.failures.len())
}

/// The reader calls `store.get` once for each input, as it starts.
fn calls(inputs: Vec<serde_json::Value>) -> impl Fn() -> testing::Script {
    move || {
        let inputs = inputs.clone();
        on_start(
            move |guest| {
                for input in &inputs {
                    guest.request(call(STORE, CallKind::Service, "store.get", input.clone()));
                }
            },
            |_, _| {},
        )
    }
}

fn granted() -> Lab {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    Lab::new(w)
}

#[test]
fn a_memory_breach_ends_the_instance_and_answers_its_callers_unavailable() {
    let mut lab = granted();
    lab.script(READER, calls(vec![json!(1)]));
    lab.script(STORE, || {
        testing::starting(|frame, guest| {
            if let ToGuest::Call(_) = frame {
                guest.breach(Breach::Memory);
            }
        })
    });
    lab.wake(lab.reader, now());
    assert_eq!(
        reply_to(&lab.seen(READER), 1),
        Some(Err(ReplyError::Unavailable))
    );
    assert_eq!(lab.ended(lab.store), Some(EndCause::Breach(Breach::Memory)));
    assert_eq!(failures(&lab, lab.store), 1);
    assert_eq!(lab.host.runtime().stops(), 1);
}

#[test]
fn a_turn_may_compute_its_budget_and_not_one_ms_more() {
    let limit = DEFAULTS.event_ms();
    let mut lab = granted();
    lab.script(READER, calls(vec![json!(limit), json!(limit + 1)]));
    lab.script(STORE, || {
        testing::starting(|frame, guest| {
            if let ToGuest::Call(call) = frame {
                guest.compute(call.input.value().as_u64().unwrap());
                guest.reply(call.id, call.input.clone());
            }
        })
    });
    lab.wake(lab.reader, now());
    let frames = lab.seen(READER);
    assert_eq!(reply_to(&frames, 1), Some(Ok(json!(limit))));
    assert_eq!(reply_to(&frames, 2), Some(Err(ReplyError::Unavailable)));
    assert_eq!(lab.ended(lab.store), Some(EndCause::Breach(Breach::Time)));
    assert_eq!(failures(&lab, lab.store), 1);
}

#[test]
fn the_time_share_holds_deliveries_back_for_the_rest_of_the_minute() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut lab = Lab::new(w);
    lab.script(STORE, || {
        on_start(
            |guest| {
                for n in 0..11 {
                    guest.request(emit("store.changed", json!(n)));
                }
            },
            |_, _| {},
        )
    });
    // Each event computes 1.5 s: ten of them reach the share of 15 s exactly.
    let share = DEFAULTS.share_ms();
    lab.script(READER, move || {
        testing::starting(move |frame, guest| {
            if let ToGuest::Event(_) = frame {
                guest.compute(share / 10);
            }
        })
    });
    lab.wake(lab.store, now());
    lab.tick(now());
    let events = |frames: Vec<ToGuest>| {
        frames
            .iter()
            .filter(|f| matches!(f, ToGuest::Event(Event::Endpoint { .. })))
            .count()
    };
    assert_eq!(events(lab.seen(READER)), 10);
    lab.tick(at(59_999));
    assert_eq!(events(lab.seen(READER)), 0, "the rest of the minute");
    assert!(
        lab.host.broker().instance_of(lab.reader).is_some(),
        "not idle"
    );
    lab.tick(at(60_000));
    assert_eq!(events(lab.seen(READER)), 1);
    assert_eq!(failures(&lab, lab.reader), 0, "a throttle, never a failure");
}

#[test]
fn log_lines_past_their_limit_are_dropped_and_counted_never_a_failure() {
    let burst = usize::try_from(LOG_BURST).unwrap();
    let per_second = usize::try_from(LOG_PER_SECOND).unwrap();
    let mut lab = Lab::new(world(false));
    lab.script(READER, move || {
        on_start(
            move |guest| {
                for n in 0..=burst {
                    guest.send(&line(&format!("line {n}")));
                }
                guest.request(timer("tick.log", 1_000, None));
            },
            move |frame, guest| {
                if let ToGuest::Event(_) = frame {
                    for n in 0..=per_second {
                        guest.send(&line(&format!("later {n}")));
                    }
                }
            },
        )
    });
    lab.wake(lab.reader, now());
    assert_eq!(lab.host.broker().log(lab.reader).count(), burst);
    assert_eq!(lab.host.broker().log_dropped(lab.reader), 1);
    lab.tick(at(1_000));
    assert_eq!(
        lab.host.broker().log(lab.reader).count(),
        burst + per_second
    );
    assert_eq!(lab.host.broker().log_dropped(lab.reader), 2);
    assert_eq!(failures(&lab, lab.reader), 0);
    assert!(lab.host.broker().instance_of(lab.reader).is_some());
}

/// The reader's first instance sends, in its first turn, a `storage.set`, `reads` reads and
/// `lines` log lines, then `started`; every later one reads what was set.
fn flooding(reads: usize, lines: usize) -> Lab {
    let mut lab = Lab::new(world(false));
    let made = Rc::new(Cell::new(0));
    lab.script(READER, move || {
        made.set(made.get() + 1);
        if made.get() > 1 {
            return on_start(
                |guest| {
                    guest.request(read("n"));
                },
                |_, _| {},
            );
        }
        on_start(
            move |guest| {
                guest.request(keep("n", json!(1)));
                for _ in 0..reads {
                    guest.request(read("x"));
                }
                for _ in 0..lines {
                    guest.send(&line("x"));
                }
            },
            |_, _| {},
        )
    });
    lab.wake(lab.reader, now());
    lab
}

/// Whether the reader's next instance finds what its first one set, once it begins: the requests of
/// the first are made up for.
fn kept_after(lab: &mut Lab) -> Option<Result<serde_json::Value, ReplyError>> {
    let _ = lab.seen(READER);
    if lab.host.broker().instance_of(lab.reader).is_some() {
        lab.host.broker_mut().stop(lab.reader, now()).unwrap();
    }
    lab.wake(lab.reader, at(MADE_UP_MS));
    reply_to(&lab.seen(READER), 1)
}

#[test]
fn a_turn_may_send_its_frames_and_not_one_more() {
    // At the limit: the set, the reads and `started` are the turn's frames.
    let mut lab = flooding(MAX_TURN_FRAMES - 2, 0);
    assert!(lab.host.broker().instance_of(lab.reader).is_some());
    assert_eq!(kept_after(&mut lab), Some(Ok(json!(1))));

    let mut lab = flooding(MAX_TURN_FRAMES - 1, 0);
    assert_eq!(lab.ended(lab.reader), Some(EndCause::Flood));
    assert_eq!(failures(&lab, lab.reader), 1);
    assert_eq!(
        kept_after(&mut lab),
        Some(Ok(json!(null))),
        "no frame of the flood was read"
    );
}

#[test]
fn log_lines_flood_a_turn_only_far_past_their_allowance() {
    // The allowance and a thousand more log lines, and the frames at their limit: nothing
    // ends, the log keeps at most its allowance and counts the rest.
    let lines = TURN_LOG_LINES + usize::try_from(TURN_DROPPED_LOGS).unwrap();
    let mut lab = flooding(MAX_TURN_FRAMES - 2, lines);
    assert!(lab.host.broker().instance_of(lab.reader).is_some());
    assert!(lab.ended(lab.reader).is_none());
    let burst = usize::try_from(LOG_BURST).unwrap();
    // One line more is the host's own, beside that: that it waits for its requests.
    assert_eq!(lab.host.broker().log(lab.reader).count(), 1 + burst);
    assert_eq!(
        lab.host.broker().log_dropped(lab.reader),
        u64::try_from(lines - burst).unwrap()
    );
    assert_eq!(failures(&lab, lab.reader), 0);
    assert_eq!(kept_after(&mut lab), Some(Ok(json!(1))));

    // One more is a flood: none of the turn's frames is read.
    let mut lab = flooding(0, lines + 1);
    assert_eq!(lab.ended(lab.reader), Some(EndCause::Flood));
    assert_eq!(lab.host.broker().log(lab.reader).count(), 0);
    assert_eq!(kept_after(&mut lab), Some(Ok(json!(null))));
}

/// How many of `frames` are refusals by `budget`.
fn refused(frames: &[ToGuest], budget: Budget) -> usize {
    frames
        .iter()
        .filter(|f| {
            matches!(f, ToGuest::Reply { outcome: Err(ReplyError::BudgetExceeded(b)), .. }
                if *b == budget)
        })
        .count()
}

/// How many of `frames` begin something for their plugin: a call, or an event.
fn begun(frames: &[ToGuest]) -> usize {
    let begins = |frame: &&ToGuest| matches!(frame, ToGuest::Call(_) | ToGuest::Event(_));
    frames.iter().filter(begins).count()
}

/// Each answer is to a request, and none of them is a refusal.
fn nothing_refused(frames: &[ToGuest]) -> bool {
    let refusal = |frame: &ToGuest| {
        matches!(
            frame,
            ToGuest::Reply {
                outcome: Err(_),
                ..
            }
        )
    };
    !frames.iter().any(refusal)
}

#[test]
fn a_caller_driving_a_provider_past_its_pace_makes_it_wait_and_gets_nobody_suspended() {
    let mut lab = granted();
    let calls: Vec<serde_json::Value> = (0..32).map(|n| json!(n)).collect();
    lab.script(READER, self::calls(calls));
    // Each call makes the store read five times before it answers.
    lab.script(STORE, || {
        testing::starting(|frame, guest| {
            if let ToGuest::Call(call) = frame {
                for _ in 0..5 {
                    guest.request(read("x"));
                }
                guest.reply(call.id, call.input.clone());
            }
        })
    });
    lab.wake(lab.reader, now());
    let first = lab.seen(STORE);
    assert_eq!(begun(&first), 25, "the last one went past the burst");
    // A second makes up for that, and brings enough for the other calls.
    lab.pump(at(1_000));
    let rest = lab.seen(STORE);
    assert_eq!(begun(&rest), 7);
    assert!(nothing_refused(&first) && nothing_refused(&rest));
    for plugin in [lab.reader, lab.store] {
        assert_eq!(failures(&lab, plugin), 0);
        assert_eq!(lab.host.broker().run_state(plugin), Some(Run::Enabled));
        assert!(lab.host.broker().instance_of(plugin).is_some());
    }
}

#[test]
fn an_event_provider_driving_a_consumer_past_its_pace_makes_it_wait_and_no_more() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut lab = Lab::new(w);
    lab.script(STORE, || {
        on_start(
            |guest| {
                for n in 0..16 {
                    guest.request(emit("store.changed", json!(n)));
                }
            },
            |_, _| {},
        )
    });
    // Each event makes the reader read ten times.
    lab.script(READER, || {
        testing::starting(|frame, guest| {
            if let ToGuest::Event(_) = frame {
                for _ in 0..10 {
                    guest.request(read("x"));
                }
            }
        })
    });
    lab.wake(lab.store, now());
    lab.tick(now());
    let first = lab.seen(READER);
    assert_eq!(begun(&first), 13);
    lab.pump(at(1_000));
    let rest = lab.seen(READER);
    assert_eq!(begun(&rest), 3);
    assert!(nothing_refused(&first) && nothing_refused(&rest));
    assert_eq!(failures(&lab, lab.reader), 0);
    assert_eq!(lab.host.broker().run_state(lab.reader), Some(Run::Enabled));
}

#[test]
fn a_silent_provider_making_a_caller_hit_its_pending_calls_gets_nobody_suspended() {
    let mut lab = granted();
    let pending = usize::try_from(DEFAULTS.pending_calls()).unwrap();
    // Three turns, each calling past the pending calls, at a second from one another.
    lab.script(READER, move || {
        on_start(
            |guest| {
                guest.request(timer("tick.again", 1_000, Some(1_000)));
            },
            move |frame, guest| {
                if let ToGuest::Event(_) = frame {
                    for n in 0..=pending {
                        guest.request(call(STORE, CallKind::Service, "store.get", json!(n)));
                    }
                }
            },
        )
    });
    lab.script(STORE, testing::quiet);
    lab.wake(lab.reader, now());
    let mut refusals = 0;
    for second in 1..=3 {
        lab.tick(at(second * 1_000));
        refusals += refused(&lab.seen(READER), Budget::PendingCalls);
    }
    assert!(refusals >= 3, "{refusals}");
    for plugin in [lab.reader, lab.store] {
        assert_eq!(failures(&lab, plugin), 0);
        assert_eq!(lab.host.broker().run_state(plugin), Some(Run::Enabled));
    }
}
