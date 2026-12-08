//! The host's clocks and its bounded pump, with scripted plugins on a clock the test sets: a
//! time breach the plugin's thread did not compute, the host's own measure of turns and starts
//! charged to the installation's time share, the pump's deadline and its turns per plugin, the
//! time of day frozen through a pump, the wall clock jumping, plugin code only in a pump, and
//! every handle stopped when the host is dropped.

use std::cell::RefCell;
use std::rc::Rc;

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{Event, StartReason, ToGuest};
use serde_json::json;

use super::lab::*;
use super::*;
use crate::broker::Measure;
use crate::broker::{EndCause, Run, START_MS};
use crate::plugin_host::{PUMP_TURNS, PluginHost, Pumped};
use crate::runtime::{Breach, Frames, Turn, TurnEnd};
use crate::testing::{self, Counted, ManualClock, MemoryRuntime};
use crate::time::{DAY, Monotonic};

fn failures(lab: &Lab, installation: InstallationId) -> usize {
    lab.host
        .broker()
        .registry
        .get(installation)
        .map_or(0, |plugin| plugin.failures.len())
}

/// Moves both clocks `ms` on, then the host's tick and its pumps.
pub(super) fn later(lab: &mut Lab, ms: u64) {
    lab.clock.pass(ms, 0);
    lab.host.tick();
    drain(&mut lab.host);
}

/// The reader sets a timer every second as it starts, and does `turn` on each of its events.
fn every_second(
    turn: impl Fn(&mut testing::Guest<'_>) + Clone + 'static,
) -> impl Fn() -> testing::Script {
    move || {
        let turn = turn.clone();
        on_start(
            |guest| {
                guest.request(timer("tick.work", 1_000, Some(1_000)));
            },
            move |frame, guest| {
                if let ToGuest::Event(Event::Timer { .. }) = frame {
                    turn(guest);
                }
            },
        )
    }
}

fn causes(lab: &Lab, installation: InstallationId) -> Vec<EndCause> {
    lab.host
        .broker()
        .ends(installation)
        .map(|end| end.cause.clone())
        .collect()
}

#[test]
fn a_time_breach_its_thread_did_not_compute_is_slowness_and_never_suspends() {
    let budget = DEFAULTS.event_ms();
    let mut lab = Lab::timed(world(false));
    // Each event computes a tenth of its budget, then waits for the processor past it.
    lab.script(
        READER,
        every_second(move |guest| {
            guest.compute(budget / 10);
            guest.wait(budget);
        }),
    );
    lab.wake(lab.reader, now());
    for _ in 0..4 {
        later(&mut lab, 1_000);
    }
    assert_eq!(causes(&lab, lab.reader), vec![EndCause::Slow; 4]);
    assert!(!EndCause::Slow.failure());
    assert_eq!(failures(&lab, lab.reader), 0);
    assert_eq!(lab.host.broker().run_state(lab.reader), Some(Run::Enabled));

    // The same breach after computing its budget is the plugin's: three suspend it.
    lab.script(READER, every_second(move |guest| guest.compute(budget + 1)));
    for _ in 0..3 {
        later(&mut lab, 1_000);
    }
    let all = causes(&lab, lab.reader);
    assert_eq!(all[4..], vec![EndCause::Breach(Breach::Time); 3]);
    assert_eq!(
        lab.host.broker().run_state(lab.reader),
        Some(Run::Suspended)
    );
}

#[test]
fn the_host_charges_what_it_measured_and_the_share_belongs_to_the_installation() {
    let mut lab = Lab::timed(world(false));
    // Each event reports no computation but takes 1.9 s: the host's measure is what counts.
    lab.script(READER, every_second(|guest| guest.wait(1_900)));
    lab.wake(lab.reader, now());
    let events = |lab: &mut Lab| timer_events(&lab.seen(READER), "tick.work");
    for _ in 0..8 {
        later(&mut lab, 1_000);
    }
    assert_eq!(events(&mut lab), 8, "15.2 s measured");
    later(&mut lab, 1_000);
    assert_eq!(events(&mut lab), 0, "throttled");

    // A new instance of the same installation starts with what the old one computed: it is
    // not started while the share is used, and its start deadline waits with it.
    let reader = lab.reader;
    lab.host.control().stop(reader).unwrap();
    drain(&mut lab.host);
    let now = lab.host.now();
    lab.host
        .broker_mut()
        .activate(reader, StartReason::Demand, now);
    let starts = lab.host.runtime().starts();
    later(&mut lab, 2 * START_MS);
    assert_eq!(lab.host.runtime().starts(), starts, "not started");
    assert!(lab.host.broker().instance_of(reader).is_some());
    later(&mut lab, 60_000);
    assert_eq!(lab.host.runtime().starts(), starts + 1);
    assert!(
        lab.seen(READER)
            .iter()
            .any(|f| matches!(f, ToGuest::Init(_)))
    );
    assert_eq!(failures(&lab, reader), 0);
}

#[test]
fn starting_counts_in_the_time_share() {
    let mut lab = Lab::timed(world(false));
    lab.host
        .runtime()
        .start_cost(READER, DEFAULTS.share_ms() + 1_000);
    lab.wake(lab.reader, now());
    assert!(lab.seen(READER).is_empty(), "its init waits for the share");
    later(&mut lab, 2 * START_MS);
    assert!(lab.seen(READER).is_empty());
    assert!(
        lab.host.broker().instance_of(lab.reader).is_some(),
        "no start timeout"
    );
    later(&mut lab, 60_000);
    assert!(
        lab.seen(READER)
            .iter()
            .any(|f| matches!(f, ToGuest::Init(_)))
    );
    assert_eq!(failures(&lab, lab.reader), 0);
}

#[test]
fn a_pump_returns_at_its_deadline_and_begins_no_turn_after_it() {
    let clock = ManualClock::new(now());
    clock.track_processor();
    let runtime = MemoryRuntime::with_clock(clock.clone());
    let begun: Rc<RefCell<Vec<Monotonic>>> = Rc::default();
    let (seen, reading) = (Rc::clone(&begun), clock.clone());
    runtime.script(READER, move || {
        let (seen, reading) = (Rc::clone(&seen), reading.clone());
        Box::new(move |frame, guest| {
            seen.borrow_mut().push(reading.now().monotonic);
            if let ToGuest::Init(_) = frame {
                for _ in 0..40 {
                    guest.request(read("n"));
                }
                guest.started();
            }
            guest.compute(30);
        })
    });
    let w = world(false);
    let reader = w.reader;
    let mut host = PluginHost::new(w.broker, runtime, clock.boxed());
    host.broker_mut()
        .activate(reader, StartReason::Demand, now());
    let deadline = now().monotonic.after(100);
    assert_eq!(host.pump(100), Pumped::More);
    let turns = begun.borrow().clone();
    assert_eq!(turns.len(), 4, "at 0, 30, 60 and 90 ms");
    assert!(turns.iter().all(|at| *at < deadline), "{turns:?}");
    assert!(
        clock.now().monotonic <= deadline.after(30),
        "past its deadline by one turn at most"
    );
    drain(&mut host);
    assert_eq!(
        begun.borrow().len(),
        41,
        "the next pumps went on with the rest"
    );
}

#[test]
fn a_plugin_gets_at_most_its_turns_in_a_pump_and_the_others_run_meanwhile() {
    let mut lab = Lab::new(world(false));
    let asking = |n: usize| {
        move || {
            on_start(
                move |guest| {
                    for _ in 0..n {
                        guest.request(read("n"));
                    }
                },
                |_, _| {},
            )
        }
    };
    lab.script(READER, asking(100));
    lab.script(STORE, asking(10));
    for plugin in [lab.reader, lab.store] {
        lab.host
            .broker_mut()
            .activate(plugin, StartReason::Demand, now());
    }
    assert_eq!(lab.host.pump(PUMP_MS), Pumped::More);
    assert_eq!(
        lab.seen(READER).len(),
        PUMP_TURNS - 1,
        "its start was a turn"
    );
    assert_eq!(
        lab.seen(STORE).len(),
        11,
        "all it had: init and ten replies"
    );
    drain(&mut lab.host);
    assert_eq!(lab.seen(READER).len(), 101 - (PUMP_TURNS - 1));
}

#[test]
fn plugins_take_turns_across_pumps() {
    let mut lab = Lab::timed(world(false));
    // Each delivery computes 30 ms: a pump of 10 ms runs one turn, its start aside.
    let busy = || {
        Box::new(|frame: &ToGuest, guest: &mut testing::Guest<'_>| {
            if let ToGuest::Init(_) = frame {
                for _ in 0..10 {
                    guest.request(read("n"));
                }
                guest.started();
            }
            guest.compute(30);
        }) as testing::Script
    };
    lab.script(READER, busy);
    lab.script(STORE, busy);
    for plugin in [lab.reader, lab.store] {
        lab.host
            .broker_mut()
            .activate(plugin, StartReason::Demand, now());
    }
    let mut served = Vec::new();
    for _ in 0..6 {
        assert_eq!(lab.host.pump(10), Pumped::More);
        let (reader, store) = (lab.seen(READER).len(), lab.seen(STORE).len());
        served.push((reader, store));
    }
    assert_eq!(
        served,
        [(1, 0), (0, 1), (1, 0), (0, 1), (1, 0), (0, 1)],
        "one turn each, in turn"
    );
}

#[test]
fn every_delivery_of_a_pump_sees_the_same_time_of_day() {
    let mut lab = Lab::timed(world(false));
    lab.script(READER, || {
        Box::new(|frame, guest| {
            if let ToGuest::Init(_) = frame {
                for _ in 0..5 {
                    guest.request(read("n"));
                }
                guest.started();
            }
            guest.compute(100);
        })
    });
    lab.wake(lab.reader, now());
    let walls = lab.host.runtime().walls();
    assert_eq!(
        walls,
        vec![now().wall; 6],
        "the clock moved 600 ms meanwhile"
    );
    assert!(lab.clock.now().wall > now().wall);
}

#[test]
fn the_wall_clock_jumping_suspends_nothing_and_fires_nothing_in_a_burst() {
    let mut lab = Lab::new(world(false));
    lab.script(READER, every_second(|_| {}));
    let first = lab.wake(lab.reader, now());
    let wall = now().wall.millis();
    let jumps = [wall + 365 * DAY, wall - 365 * DAY, wall + 3_650 * DAY, wall];
    for (n, jumped) in (1u64..).zip(jumps) {
        lab.clock.set(now().after(n * 1_000));
        lab.clock.set_wall(crate::time::Time::from_millis(jumped));
        lab.host.tick();
        drain(&mut lab.host);
        assert_eq!(timer_events(&lab.seen(READER), "tick.work"), 1, "jump {n}");
    }
    assert_eq!(
        lab.host.broker().instance_of(lab.reader),
        Some(first),
        "never idle"
    );
    assert!(lab.host.broker().ends(lab.reader).next().is_none());
    assert_eq!(failures(&lab, lab.reader), 0);
}

#[test]
fn plugin_code_runs_only_in_a_pump_and_dropping_the_host_stops_every_handle() {
    let mut w = world(false);
    w.grant(
        w.reader,
        w.store,
        geppio_plugin_api::EndpointKind::Service,
        "store.get",
    );
    let (reader, store) = (w.reader, w.store);
    let clock = ManualClock::new(now());
    let runtime = Counted::new(MemoryRuntime::new());
    runtime.inner().script(READER, || {
        on_start(
            |guest| {
                guest.request(call(STORE, CallKind::Service, "store.get", json!(1)));
                guest.request(timer("tick.work", 1_000, Some(1_000)));
            },
            |_, _| {},
        )
    });
    runtime.inner().script(STORE, echo);
    let counts = runtime.counts();
    let mut host = PluginHost::new(w.broker, runtime, clock.boxed());
    let ticker = installation("acme.ticker", 9);
    let made =
        crate::fixtures::activated("acme.ticker", "startup", json!([]), json!([]), json!([]));
    host.control().install(ticker, made, Vec::new()).unwrap();
    // Everything but a pump only decides and queues.
    host.start_up();
    host.broker_mut()
        .activate(reader, StartReason::Demand, now());
    clock.pass(1_000, 0);
    host.tick();
    host.control().stop(store).unwrap();
    assert_eq!(counts.runs(), 0, "no plugin code ran");
    drain(&mut host);
    assert!(counts.runs() > 0);
    let running = counts.starts() - counts.stops();
    assert_eq!(running, 3, "the ticker, the reader and the store it called");
    clock.pass(1_000, 0);
    let before = counts.runs();
    host.tick();
    host.control().pause(reader).unwrap();
    assert_eq!(counts.runs(), before);
    drop(host);
    assert_eq!(counts.stops(), counts.starts(), "every handle stopped");
}

#[test]
fn many_short_turns_cost_what_they_took() {
    let mut w = world(false);
    let guest = Guest::start(&mut w.broker, w.reader);
    // Sixty thousand turns of 200 µs, as callers could cause: 12 s, within the share. Each
    // rounded up to a millisecond, they would have cost 60 s.
    let short = Measure {
        elapsed_us: 200,
        processor_us: None,
    };
    for _ in 0..60_000 {
        let turn = Turn::new(Frames::new(), TurnEnd::Settled { used_us: 150 });
        assert!(w.broker.turn(guest.id, turn, short, now()));
    }
    assert_eq!(w.broker.computed_us(w.reader, now()), 12_000_000);
    assert!(!w.broker.throttled(guest.id, now()));
}

#[test]
fn a_pump_says_more_only_when_work_is_left() {
    let mut lab = Lab::new(world(false));
    assert_eq!(lab.host.pump(0), Pumped::Done, "nothing to run");
    lab.host
        .broker_mut()
        .activate(lab.reader, StartReason::Demand, now());
    assert_eq!(lab.host.pump(0), Pumped::More, "a budget of 0 runs nothing");
    assert_eq!(lab.host.runtime().starts(), 0);
    drain(&mut lab.host);
    assert_eq!(
        lab.host.pump(0),
        Pumped::Done,
        "the instance waits for nothing"
    );

    // A deadline that passes while the rest wait for nothing is not more work.
    let mut lab = Lab::timed(world(false));
    lab.script(READER, || {
        Box::new(|_: &ToGuest, guest: &mut testing::Guest<'_>| {
            guest.compute(30);
            guest.started();
        })
    });
    lab.host
        .broker_mut()
        .activate(lab.reader, StartReason::Demand, now());
    assert_eq!(lab.host.pump(10), Pumped::Done);
    assert!(
        lab.clock.now().monotonic > now().monotonic.after(10),
        "past its deadline"
    );
}

#[test]
fn an_instance_whose_plugin_is_gone_ends_as_a_trap() {
    let mut lab = Lab::new(world(false));
    let id = lab
        .host
        .broker_mut()
        .activate(lab.reader, StartReason::Demand, now())
        .unwrap();
    // Not reachable through the host's API (uninstalling ends the instance first).
    lab.host.broker_mut().registry.remove(lab.reader);
    assert_eq!(lab.host.pump(PUMP_MS), Pumped::Done);
    assert!(!lab.host.broker().is_live(id));
    assert_eq!(lab.ended(lab.reader), Some(EndCause::Breach(Breach::Trap)));
    assert_eq!(lab.host.runtime().starts(), 0);
}
