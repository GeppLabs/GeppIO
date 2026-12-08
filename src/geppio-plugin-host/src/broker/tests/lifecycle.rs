//! Instances live and end, driven by the host with scripted plugins and the test's clock:
//! activation on demand and at start-up, idle suspension with the data kept, a plugin that
//! may stay alive, Stop, Pause, Disable and resuming, the failures that suspend, the start
//! deadline, timers by the clock and `init`'s budgets.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{ReplyError, StartReason, ToGuest};
use geppio_plugin_api::{Capability, EndpointKind};
use serde_json::json;

use super::lab::*;
use super::*;
use crate::authority::Policy;
use crate::broker::{EndCause, FAILURE_SPAN, Handling, IDLE_MS, REPLY_TAKE_MS, Run, START_MS};
use crate::grant::Subject;
use crate::runtime::Breach;
use crate::testing;

fn init(frames: &[ToGuest]) -> &geppio_plugin_api::protocol::Init {
    frames
        .iter()
        .find_map(|frame| match frame {
            ToGuest::Init(init) => Some(init),
            _ => None,
        })
        .unwrap()
}

/// The reader calls `store.get` with `input` as it starts.
fn calling(input: serde_json::Value) -> impl Fn() -> testing::Script {
    move || {
        let input = input.clone();
        on_start(
            move |guest| {
                guest.request(call(STORE, CallKind::Service, "store.get", input.clone()));
            },
            |_, _| {},
        )
    }
}

#[test]
fn a_call_to_a_provider_with_no_instance_starts_one() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut lab = Lab::new(w);
    lab.script(READER, calling(json!("a")));
    lab.script(STORE, echo);
    lab.wake(lab.reader, now());
    assert_eq!(reply_to(&lab.seen(READER), 1), Some(Ok(json!("a"))));
    let store = lab.seen(STORE);
    assert_eq!(init(&store).reason, StartReason::Demand);
    assert!(lab.host.broker().instance_of(lab.store).is_some());
}

#[test]
fn a_plugin_that_says_startup_starts_with_the_host_and_no_other() {
    let mut lab = Lab::new(world(false));
    let ticker = installation("acme.ticker", 9);
    let made =
        crate::fixtures::activated("acme.ticker", "startup", json!([]), json!([]), json!([]));
    lab.host
        .broker_mut()
        .install(ticker.clone(), made, Vec::new(), now())
        .unwrap();
    lab.start_up(now());
    assert_eq!(init(&lab.seen("acme.ticker")).reason, StartReason::Startup);
    for plugin in [READER, STORE, OTHER] {
        assert!(lab.seen(plugin).is_empty(), "{plugin} waits for demand");
    }
    // A paused plugin does not start with the host.
    lab.control(now()).stop(ticker.id()).unwrap();
    lab.control(now()).pause(ticker.id()).unwrap();
    lab.start_up(now());
    assert!(lab.seen("acme.ticker").is_empty());
}

#[test]
fn an_idle_instance_is_suspended_and_the_next_event_starts_one_with_its_data_and_timers() {
    let mut lab = Lab::new(world(false));
    lab.script(READER, || {
        on_start(
            |guest| {
                guest.request(read("n"));
                guest.request(keep("n", json!(1)));
                guest.request(timer("tick.wake", 60_000, None));
            },
            |_, _| {},
        )
    });
    let first = lab.wake(lab.reader, now());
    assert_eq!(reply_to(&lab.seen(READER), 1), Some(Ok(json!(null))));
    lab.tick(at(IDLE_MS - 1));
    assert_eq!(
        lab.host.broker().instance_of(lab.reader),
        Some(first),
        "not yet"
    );
    lab.tick(at(IDLE_MS));
    assert_eq!(lab.host.broker().instance_of(lab.reader), None);
    assert_eq!(lab.ended(lab.reader), Some(EndCause::Idle));
    assert!(!EndCause::Idle.failure());
    // The timer it set starts the next instance, which finds its data.
    lab.tick(at(60_000));
    let second = lab.host.broker().instance_of(lab.reader).unwrap();
    assert!(second != first);
    let frames = lab.seen(READER);
    assert_eq!(init(&frames).reason, StartReason::Demand);
    assert_eq!(
        reply_to(&frames, 1),
        Some(Ok(json!(1))),
        "its data is intact"
    );
    assert_eq!(timer_events(&frames, "tick.wake"), 1);
}

#[test]
fn a_call_its_caller_stopped_waiting_for_keeps_its_provider_only_until_its_deadline() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut lab = Lab::new(w);
    lab.script(READER, calling(json!(1)));
    // The store takes the call at 0 and never answers it.
    lab.script(STORE, testing::quiet);
    lab.wake(lab.reader, now());
    let store = lab.host.broker().instance_of(lab.store).unwrap();
    let deadline = DEFAULTS.call_timeout_ms();
    lab.tick(at(deadline));
    assert_eq!(
        reply_to(&lab.seen(READER), 1),
        Some(Err(ReplyError::Timeout)),
        "the call timed out"
    );
    // The call stays in the store's chain, but it is pending work only until its deadline.
    let held = &lab.host.broker().instances[&store];
    assert_eq!(held.orphans.len(), 1);
    assert!(held.busy(at(deadline - 1).monotonic));
    assert!(!held.busy(at(deadline).monotonic));
    // Its last delivery was the `cancel` of that call, at the deadline.
    lab.tick(at(deadline + IDLE_MS - 1));
    assert_eq!(lab.host.broker().instance_of(lab.store), Some(store));
    lab.tick(at(deadline + IDLE_MS));
    assert_eq!(lab.host.broker().instance_of(lab.store), None);
    assert_eq!(lab.ended(lab.store), Some(EndCause::Idle));
}

#[test]
fn its_own_timers_never_keep_an_instance_alive() {
    let mut lab = Lab::new(world(false));
    lab.script(READER, || {
        on_start(
            |guest| {
                guest.request(timer("tick.every", 1_000, Some(1_000)));
            },
            // Each timer event reads its data: the answer is about the timer too.
            |frame, guest| {
                if let ToGuest::Event(_) = frame {
                    guest.request(read("n"));
                }
            },
        )
    });
    let first = lab.wake(lab.reader, now());
    for second in 1..IDLE_MS / 1_000 {
        lab.tick(at(second * 1_000));
    }
    assert_eq!(timer_events(&lab.seen(READER), "tick.every"), 29);
    lab.tick(at(IDLE_MS - 1));
    assert_eq!(lab.host.broker().instance_of(lab.reader), Some(first));
    // Thirty seconds after it last took something other than its timers': suspended, and
    // the timer due then starts a new instance, as any event would.
    lab.tick(at(IDLE_MS));
    assert_eq!(lab.ended(lab.reader), Some(EndCause::Idle));
    let second = lab.host.broker().instance_of(lab.reader).unwrap();
    assert!(second != first);
    let frames = lab.seen(READER);
    assert_eq!(init(&frames).reason, StartReason::Demand);
    assert_eq!(timer_events(&frames, "tick.every"), 1);
}

#[test]
fn a_timer_has_at_most_one_event_waiting() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let id = reader.request(&mut w.broker, timer("tick.every", 1_000, Some(1_000)));
    assert!(reader.reply(&mut w.broker, id).is_ok());
    // Nothing is taken for ten seconds: one event waits, not ten.
    for second in 1..=10 {
        w.broker.tick(at(second * 1_000));
    }
    let frames = reader.frames(&mut w.broker);
    assert_eq!(timer_events(&frames, "tick.every"), 1, "{frames:?}");
}

#[test]
fn a_start_that_waits_for_a_silent_callee_gets_its_timeout_and_goes_on() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut lab = Lab::new(w);
    // The reader's module awaits a call before it starts; the store never answers.
    lab.script(READER, || {
        Box::new(
            |frame: &ToGuest, guest: &mut testing::Guest<'_>| match frame {
                ToGuest::Init(_) => {
                    guest.request(call(STORE, CallKind::Service, "store.get", json!(1)));
                }
                ToGuest::Reply { .. } => guest.started(),
                _ => {}
            },
        )
    });
    lab.script(STORE, testing::quiet);
    let id = lab.wake(lab.reader, now());
    let deadline = DEFAULTS.call_timeout_ms();
    assert_eq!(deadline, START_MS, "the call's deadline is the start's");
    lab.tick(at(deadline));
    assert_eq!(
        reply_to(&lab.seen(READER), 1),
        Some(Err(ReplyError::Timeout))
    );
    lab.tick(at(deadline + REPLY_TAKE_MS));
    assert_eq!(
        lab.host.broker().instance_of(lab.reader),
        Some(id),
        "it started"
    );
    assert!(lab.ended(lab.reader).is_none());

    // One that never starts still ends: its start deadline counts again from the answer it
    // took, the timeout, delivered at the call's deadline.
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut lab = Lab::new(w);
    lab.script(READER, || {
        Box::new(|frame: &ToGuest, guest: &mut testing::Guest<'_>| {
            if let ToGuest::Init(_) = frame {
                guest.request(call(STORE, CallKind::Service, "store.get", json!(1)));
            }
        })
    });
    lab.script(STORE, testing::quiet);
    lab.wake(lab.reader, now());
    lab.tick(at(deadline));
    lab.tick(at(deadline + START_MS - 1));
    assert!(lab.ended(lab.reader).is_none());
    lab.tick(at(deadline + START_MS));
    assert_eq!(lab.ended(lab.reader), Some(EndCause::StartTimeout));
}

#[test]
fn how_an_instance_ended_says_what_it_was_handling() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut lab = Lab::new(w);
    lab.script(READER, calling(json!(1)));
    // The store traps on the call; the reader, later, on the store's event.
    lab.script(STORE, || {
        testing::starting(|frame, guest| {
            if let ToGuest::Call(_) = frame {
                guest.breach(Breach::Trap);
            }
        })
    });
    lab.wake(lab.reader, now());
    let end = lab.host.broker().ends(lab.store).last().cloned().unwrap();
    assert_eq!(end.cause, EndCause::Breach(Breach::Trap));
    assert_eq!(end.handling, Some(Handling::Call { caller: lab.reader }));

    lab.script(STORE, || {
        on_start(
            |guest| {
                guest.request(emit("store.changed", json!(1)));
            },
            |_, _| {},
        )
    });
    lab.script(READER, || {
        testing::starting(|frame, guest| {
            if let ToGuest::Event(_) = frame {
                guest.breach(Breach::Memory);
            }
        })
    });
    let id = lab.reader;
    lab.control(now()).stop(id).unwrap();
    lab.wake(lab.store, now());
    lab.tick(now());
    let end = lab.host.broker().ends(lab.reader).last().cloned().unwrap();
    assert_eq!(end.cause, EndCause::Breach(Breach::Memory));
    assert_eq!(
        end.handling,
        Some(Handling::Event {
            provider: lab.store
        })
    );
    assert_eq!(
        lab.host.broker().ends(lab.store).last().unwrap().handling,
        Some(Handling::Call { caller: lab.reader }),
        "each installation keeps its own"
    );
}

#[test]
fn a_call_refused_by_authority_or_by_the_chain_and_an_ungranted_event_start_nothing() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    // No grant: refused before anything starts the store.
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    assert!(reader.reply(&mut w.broker, id).is_err());
    assert_eq!(w.broker.instance_of(w.store), None);
    // A protected command through a deputy whose caller holds no grant for it: refused by
    // the chain, the store not started.
    w.grant(w.reader, w.store, EndpointKind::Command, "store.put");
    w.grant(w.other, w.reader, EndpointKind::Service, "reader.list");
    let mut other = Guest::start(&mut w.broker, w.other);
    other.request(
        &mut w.broker,
        call(READER, CallKind::Service, "reader.list", json!({})),
    );
    let _ = reader.call(&mut w.broker);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(1)),
    );
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(geppio_plugin_api::protocol::ReplyError::Denied(
            geppio_plugin_api::protocol::DenyReason::Chain
        ))
    );
    assert_eq!(w.broker.instance_of(w.store), None);
    // An event for a consumer without a grant: the tick starts nobody.
    let third = installation("acme.third", 4);
    let follows = manifest(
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
        .install(third.clone(), follows, Vec::new(), now())
        .unwrap();
    let mut store = Guest::start(&mut w.broker, w.store);
    store.request(&mut w.broker, emit("store.changed", json!(1)));
    w.broker.tick(now());
    assert_eq!(w.broker.instance_of(third.id()), None);
}

#[test]
fn a_plugin_that_may_stay_alive_is_not_suspended_until_that_is_taken_away() {
    let mut w = world(false);
    w.broker.set_advanced(w.reader, true, now()).unwrap();
    let give = Give::Capability {
        capability: Capability::BackgroundPersistent,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    };
    w.broker.give(w.reader, give, now()).unwrap();
    let mut lab = Lab::new(w);
    let id = lab.wake(lab.reader, now());
    assert!(init(&lab.seen(READER)).persistent);
    lab.tick(at(10 * IDLE_MS));
    assert_eq!(lab.host.broker().instance_of(lab.reader), Some(id));
    let subject = Subject::Capability(Capability::BackgroundPersistent);
    lab.host
        .broker_mut()
        .revoke(lab.reader, &subject, at(10 * IDLE_MS))
        .unwrap();
    assert_eq!(
        lab.host.broker().instance_of(lab.reader),
        None,
        "it ends at once"
    );
    assert_eq!(lab.ended(lab.reader), Some(EndCause::Narrowed));
    lab.pump(at(10 * IDLE_MS));
    assert_eq!(
        lab.host.runtime().stops(),
        1,
        "its runtime instance stopped"
    );
    lab.wake(lab.reader, at(10 * IDLE_MS));
    assert!(!init(&lab.seen(READER)).persistent);
}

#[test]
fn stop_ends_the_instance_and_its_timers_at_once() {
    let mut lab = Lab::new(world(false));
    lab.script(READER, || {
        on_start(
            |guest| {
                guest.request(timer("tick.every", 1_000, Some(1_000)));
            },
            |_, _| {},
        )
    });
    lab.wake(lab.reader, now());
    let owner = installation(READER, 1);
    assert_eq!(lab.host.broker().timers.of(&owner).count(), 1);
    let id = lab.reader;
    lab.control(now()).stop(id).unwrap();
    assert_eq!(lab.host.broker().instance_of(lab.reader), None);
    assert_eq!(lab.ended(lab.reader), Some(EndCause::Stopped));
    assert_eq!(lab.host.broker().timers.of(&owner).count(), 0, "at once");
    let _ = lab.seen(READER);
    lab.tick(at(5_000));
    assert!(
        lab.seen(READER).is_empty(),
        "no timer fires, nothing starts"
    );
    assert_eq!(lab.host.runtime().stops(), 1);
    assert_eq!(lab.host.broker().run_state(lab.reader), Some(Run::Enabled));
    assert!(
        lab.host
            .broker_mut()
            .activate(lab.reader, StartReason::Demand, at(5_000))
            .is_some()
    );
}

#[test]
fn pause_and_disable_keep_a_plugin_from_starting_until_it_is_resumed() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut lab = Lab::new(w);
    lab.script(READER, calling(json!(1)));
    lab.script(STORE, echo);
    let id = lab.store;
    lab.control(now()).pause(id).unwrap();
    assert_eq!(lab.host.broker().run_state(lab.store), Some(Run::Paused));
    lab.wake(lab.reader, now());
    assert_eq!(
        reply_to(&lab.seen(READER), 1),
        Some(Err(ReplyError::Unavailable))
    );
    assert!(
        lab.seen(STORE).is_empty(),
        "a paused provider does not start"
    );
    let id = lab.store;
    lab.control(now()).disable(id).unwrap();
    assert_eq!(lab.host.broker().run_state(lab.store), Some(Run::Disabled));
    assert!(
        lab.host
            .broker_mut()
            .activate(lab.store, StartReason::Demand, now())
            .is_none()
    );
    let id = lab.store;
    lab.control(now()).resume(id).unwrap();
    let id = lab.reader;
    lab.control(now()).stop(id).unwrap();
    lab.wake(lab.reader, now());
    assert_eq!(reply_to(&lab.seen(READER), 1), Some(Ok(json!(1))));
}

#[test]
fn three_failures_within_ten_minutes_suspend_a_plugin_until_it_is_resumed() {
    // At the limit: the third failure exactly ten minutes after the first.
    let mut lab = Lab::new(world(false));
    lab.host.runtime().refuse(STORE);
    for at_ms in [0, FAILURE_SPAN / 2, FAILURE_SPAN] {
        assert_eq!(lab.host.broker().run_state(lab.store), Some(Run::Enabled));
        lab.wake(lab.store, at(at_ms));
        assert!(matches!(lab.ended(lab.store), Some(EndCause::Breach(_))));
    }
    assert_eq!(lab.host.broker().run_state(lab.store), Some(Run::Suspended));
    assert!(
        lab.host
            .broker_mut()
            .activate(lab.store, StartReason::Demand, at(FAILURE_SPAN))
            .is_none()
    );
    let id = lab.store;
    lab.control(now()).resume(id).unwrap();
    assert_eq!(lab.host.broker().run_state(lab.store), Some(Run::Enabled));
    // One past: the first failure is forgotten 10 min and 1 ms later.
    let mut lab = Lab::new(world(false));
    lab.host.runtime().refuse(STORE);
    for at_ms in [0, FAILURE_SPAN / 2, FAILURE_SPAN + 1] {
        lab.wake(lab.store, at(at_ms));
    }
    assert_eq!(lab.host.broker().run_state(lab.store), Some(Run::Enabled));
}

#[test]
fn a_suspended_plugin_gets_no_events_and_no_timers() {
    let mut lab = Lab::new(world(false));
    lab.script(READER, || {
        on_start(
            |guest| {
                guest.request(timer("tick.every", 1_000, Some(1_000)));
            },
            |frame, guest| {
                if matches!(frame, ToGuest::Event(_)) {
                    guest.unchecked(b"{}".to_vec());
                }
            },
        )
    });
    lab.wake(lab.reader, now());
    // Each timer event makes it send a frame the prelude never would: three failures.
    for second in 1..=3 {
        lab.tick(at(second * 1_000));
    }
    assert_eq!(
        lab.host.broker().run_state(lab.reader),
        Some(Run::Suspended)
    );
    assert_eq!(
        lab.host
            .broker()
            .timers
            .of(&installation(READER, 1))
            .count(),
        0
    );
    let _ = lab.seen(READER);
    lab.tick(at(10_000));
    assert!(lab.seen(READER).is_empty());
    assert_eq!(lab.host.broker().instance_of(lab.reader), None);
}

#[test]
fn an_instance_that_does_not_start_in_time_ends_a_failure() {
    let mut lab = Lab::new(world(false));
    lab.script(STORE, || Box::new(|_, _| {}));
    let id = lab.wake(lab.store, now());
    lab.tick(at(START_MS - 1));
    assert_eq!(lab.host.broker().instance_of(lab.store), Some(id));
    lab.tick(at(START_MS));
    assert_eq!(lab.host.broker().instance_of(lab.store), None);
    assert_eq!(lab.ended(lab.store), Some(EndCause::StartTimeout));
    assert!(EndCause::StartTimeout.failure());
}

#[test]
fn a_timer_fires_by_the_clock_no_sooner_than_the_minimum_interval() {
    let mut lab = Lab::new(world(false));
    lab.script(READER, || {
        on_start(
            |guest| {
                guest.request(timer("tick.every", 1_000, Some(1_000)));
            },
            |_, _| {},
        )
    });
    lab.wake(lab.reader, now());
    lab.tick(at(999));
    assert_eq!(timer_events(&lab.seen(READER), "tick.every"), 0);
    lab.tick(at(1_000));
    assert_eq!(timer_events(&lab.seen(READER), "tick.every"), 1);
    // A late tick fires it once, and the next is a whole minimum interval later.
    lab.tick(at(5_000));
    assert_eq!(timer_events(&lab.seen(READER), "tick.every"), 1);
    let next = 5_000 + DEFAULTS.timer_min_ms();
    lab.tick(at(next - 1));
    assert_eq!(timer_events(&lab.seen(READER), "tick.every"), 0);
    lab.tick(at(next));
    assert_eq!(timer_events(&lab.seen(READER), "tick.every"), 1);
}

#[test]
fn a_timer_is_authorized_when_it_fires() {
    let mut lab = Lab::new(world(false));
    lab.script(READER, || {
        on_start(
            |guest| {
                guest.request(timer("tick.every", 1_000, Some(1_000)));
            },
            |_, _| {},
        )
    });
    lab.wake(lab.reader, now());
    lab.host
        .broker_mut()
        .set_policy(Policy::open().denying(Capability::Timer), now());
    lab.tick(at(1_000));
    assert_eq!(timer_events(&lab.seen(READER), "tick.every"), 0, "refused");
    lab.control(at(1_000)).set_policy(Policy::open());
    lab.tick(at(2_000));
    assert_eq!(timer_events(&lab.seen(READER), "tick.every"), 1);
}

#[test]
fn init_carries_the_effective_budgets_and_the_runtime_holds_them() {
    let mut lab = Lab::new(world(false));
    lab.wake(lab.reader, now());
    let defaults = init(&lab.seen(READER)).budgets;
    assert_eq!(defaults, DEFAULTS);
    let id = lab.reader;
    lab.control(now()).stop(id).unwrap();

    let mut w = world(false);
    w.broker.set_advanced(w.reader, true, now()).unwrap();
    for capability in [Capability::BudgetMemory, Capability::BudgetTime] {
        let give = Give::Capability {
            capability,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        w.broker.give(w.reader, give, now()).unwrap();
    }
    let mut lab = Lab::new(w);
    lab.wake(lab.reader, now());
    let budgets = init(&lab.seen(READER)).budgets;
    assert_eq!((budgets.memory_mib(), budgets.event_ms()), (64, 4_000));
    assert_eq!(
        lab.host.broker().effective_budgets(lab.reader, now()),
        (budgets, false)
    );
    // Advanced mode off: the raised instance ends; the next starts with the defaults.
    lab.host
        .broker_mut()
        .set_advanced(lab.reader, false, now())
        .unwrap();
    assert_eq!(lab.ended(lab.reader), Some(EndCause::Narrowed));
    lab.wake(lab.reader, now());
    assert_eq!(init(&lab.seen(READER)).budgets, DEFAULTS);
}
