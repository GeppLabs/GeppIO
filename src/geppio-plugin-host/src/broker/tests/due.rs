//! When the host is next wanted (`broker/due.rs`), one reason at a time: nothing moves before the
//! moment it says, something does at that moment, and plugins at rest give it none.
//!
//! `due_runs.rs` holds all of them together, over generated runs; `due_saves.rs` what is written,
//! the grants file; `due_surfaces.rs` what surfaces add.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::{Capability, EndpointKind};
use serde_json::json;

use super::lab::*;
use super::*;
use crate::broker::{EXPIRY_CHECK_MS, EndCause, IDLE_MS, PluginMark, SHARE_SECONDS, START_MS};
use crate::testing;
use crate::{Due, Monotonic};

/// `ms` after the start, as the host answers it.
fn due_at(ms: u64) -> Due {
    Due::At(at(ms).monotonic)
}

/// What a host did: the frames its plugins received, and the mark of each.
pub(super) type Done = (Vec<(String, ToGuest)>, Vec<(InstallationId, PluginMark)>);

pub(super) fn done(lab: &Lab) -> Done {
    (
        lab.host.runtime().take_received(),
        lab.host.broker().marks().collect(),
    )
}

/// Nothing happens a millisecond before `ms`, and something does then; what is due after it.
#[track_caller]
fn only_at(lab: &mut Lab, ms: u64) -> Due {
    assert_eq!(lab.host.next_due(), due_at(ms));
    let (_, before) = done(lab);
    lab.tick(at(ms - 1));
    assert_eq!(done(lab), (Vec::new(), before.clone()), "nothing before it");
    assert_eq!(lab.host.next_due(), due_at(ms), "and still due then");
    lab.tick(at(ms));
    let (frames, after) = done(lab);
    assert!(!frames.is_empty() || after != before, "nothing at {ms}");
    let next = lab.host.next_due();
    assert!(next > due_at(ms), "{next:?} is not later than {ms}");
    next
}

/// The reader does `first` as it starts, and nothing else.
fn reader_does(lab: &Lab, first: impl Fn(&mut testing::Guest<'_>) + Clone + 'static) {
    lab.host
        .runtime()
        .script(READER, move || on_start(first.clone(), |_, _| {}));
}

/// The usual plugins, the reader allowed to call the store's `store.get`.
fn calling_lab() -> Lab {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    Lab::new(w)
}

#[test]
fn idle_plugins_have_no_due_time() {
    let mut lab = Lab::new(world(false));
    lab.tick(now());
    assert_eq!(lab.host.next_due(), Due::Never, "installed, none running");
    lab.wake(lab.reader, now());
    assert_eq!(only_at(&mut lab, IDLE_MS), Due::Never, "suspended");
}

#[test]
fn nothing_happens_before_a_timer_or_a_suspension() {
    let mut lab = Lab::new(world(false));
    reader_does(&lab, |guest| {
        guest.request(timer("tick.wake", 45_000, None));
        guest.request(timer("tick.first", 2_500, Some(20_000)));
    });
    lab.wake(lab.reader, now());
    // Its own timers never keep it alive: it is suspended at 30 s and started by the next one.
    assert_eq!(only_at(&mut lab, 2_500), due_at(22_500));
    assert_eq!(only_at(&mut lab, 22_500), due_at(IDLE_MS));
    assert_eq!(only_at(&mut lab, IDLE_MS), due_at(42_500));
    // A paused plugin's timers are gone.
    let reader = lab.reader;
    lab.control(at(IDLE_MS)).pause(reader).unwrap();
    assert_eq!(lab.host.next_due(), Due::Never);
}

#[test]
fn nothing_happens_before_a_call_times_out_and_its_provider_is_let_go() {
    let mut lab = calling_lab();
    reader_does(&lab, |guest| {
        guest.request(call(STORE, CallKind::Service, "store.get", json!(1)));
    });
    lab.wake(lab.reader, now());
    let deadline = DEFAULTS.call_timeout_ms();
    // The answer the reader gets and the `cancel` the store gets are what they do last.
    assert_eq!(only_at(&mut lab, deadline), due_at(deadline + IDLE_MS));
    let next = only_at(&mut lab, deadline + IDLE_MS);
    assert_eq!(next, Due::Never, "both suspended, the grant left alone");
}

#[test]
fn an_abandoned_call_holds_its_provider_until_its_deadline() {
    let mut lab = calling_lab();
    reader_does(&lab, |guest| {
        guest.request(call(STORE, CallKind::Service, "store.get", json!(1)));
    });
    lab.wake(lab.reader, now());
    let store = lab.host.broker().instance_of(lab.store).unwrap();
    // As if the call had been abandoned long before the end of its time.
    let reader = lab.reader;
    lab.control(now()).stop(reader).unwrap();
    lab.pump(now());
    let late = at(IDLE_MS + 700).monotonic;
    let held = lab.host.broker_mut().instances.get_mut(&store).unwrap();
    for orphan in held.orphans.values_mut() {
        orphan.deadline = late;
    }
    assert_eq!(held.orphans.len(), 1);
    assert_eq!(only_at(&mut lab, IDLE_MS + 700), Due::Never);
}

#[test]
fn nothing_happens_before_a_start_is_late() {
    let mut lab = Lab::new(world(false));
    // It never says `started`.
    lab.script(READER, || Box::new(|_, _| {}));
    lab.wake(lab.reader, now());
    assert_eq!(only_at(&mut lab, START_MS), Due::Never);
}

#[test]
fn a_throttled_plugin_is_due_when_its_share_returns() {
    let mut lab = Lab::new(world(false));
    let event = DEFAULTS.event_ms();
    // Each answer costs a whole delivery's budget and asks for the next one: endless work, all
    // of it in the first second, until the share is used up with an answer waiting.
    lab.script(READER, move || {
        on_start(
            |guest| {
                guest.request(read("n"));
            },
            move |frame, guest| {
                if matches!(frame, ToGuest::Reply { .. }) {
                    guest.compute(event);
                    guest.request(read("n"));
                }
            },
        )
    });
    lab.wake(lab.reader, now());
    let window = SHARE_SECONDS * 1_000;
    assert_eq!(only_at(&mut lab, window), due_at(2 * window));
}

/// Its answers wait all that time, and the thread sleeps.
#[test]
fn a_plugin_past_its_pace_is_due_when_it_made_up_for_it() {
    let mut lab = Lab::new(world(false));
    // Thirty more than it may ask for at once: half a second.
    reader_does(&lab, |guest| {
        for _ in 0..150 {
            guest.request(read("n"));
        }
    });
    lab.wake(lab.reader, now());
    assert_eq!(only_at(&mut lab, 500), due_at(500 + IDLE_MS));
}

#[test]
fn a_share_returns_with_the_last_of_the_excess() {
    let mut share = crate::broker::instance::Share::default();
    let second = |s: u64| Monotonic::from_millis(s * 1_000);
    share.charge(4_000, second(10));
    share.charge(3_000, second(12));
    share.charge(2_000, second(13));
    // 9 ms used: below 7 once the first left, below 4 once the second did.
    let frees_at = |share_us| share.frees_at(share_us, second(20));
    assert_eq!(frees_at(7_000), Some(second(10 + SHARE_SECONDS)));
    assert_eq!(frees_at(4_000), Some(second(12 + SHARE_SECONDS)));
    assert_eq!(frees_at(1), Some(second(13 + SHARE_SECONDS)));
    assert_eq!(frees_at(0), None, "a share of nothing");
    let just = second(10 + SHARE_SECONDS);
    assert!(share.used(just) < 7_000);
    assert!(share.used(Monotonic::from_millis(just.millis() - 1)) >= 7_000);
}

#[test]
fn an_emit_is_due_at_once() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut lab = Lab::new(w);
    lab.script(STORE, || {
        on_start(
            |guest| {
                guest.request(emit("store.changed", json!(1)));
            },
            |_, _| {},
        )
    });
    lab.wake(lab.store, now());
    assert_eq!(
        lab.host.next_due(),
        Due::Now,
        "its consumers wait for a tick"
    );
    lab.tick(now());
    assert_eq!(lab.host.next_due(), due_at(IDLE_MS));
}

#[test]
fn a_handle_to_stop_is_due_at_once() {
    let mut lab = Lab::new(world(false));
    lab.wake(lab.reader, now());
    let reader = lab.reader;
    lab.control(now()).stop(reader).unwrap();
    assert_eq!(lab.host.next_due(), Due::Now);
    lab.pump(now());
    assert_eq!(lab.host.runtime().stops(), 1);
    assert_eq!(lab.host.next_due(), Due::Never);
}

/// The reader runs, and may stay alive while idle.
fn stays_alive() -> Lab {
    let mut w = world(false);
    w.broker.set_advanced(w.reader, true, now()).unwrap();
    let give = Give::Capability {
        capability: Capability::BackgroundPersistent,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    };
    w.broker.give(w.reader, give, now()).unwrap();
    let mut lab = Lab::new(w);
    lab.wake(lab.reader, now());
    lab.tick(now());
    lab
}

#[test]
fn a_plugin_that_may_stay_alive_costs_one_look_an_hour() {
    let mut lab = stays_alive();
    assert_eq!(lab.host.next_due(), due_at(EXPIRY_CHECK_MS));
    lab.tick(at(EXPIRY_CHECK_MS));
    assert!(lab.host.broker().instance_of(lab.reader).is_some());
    assert_eq!(lab.host.next_due(), due_at(2 * EXPIRY_CHECK_MS));
}

/// Staying alive was decided as it started, so it goes on until the look after the day the
/// permission ended on; then the plugin ends with it.
#[test]
fn a_permission_to_stay_alive_that_ends_ends_the_plugin_at_the_look() {
    let mut lab = stays_alive();
    let span = crate::grant::unused_span(geppio_plugin_api::Tier::Advanced).unwrap();
    let mut look = at(EXPIRY_CHECK_MS);
    look.wall = now().wall.after(span + 1);
    // The person's clock went on by the whole span, the host's by less than the hour.
    assert_eq!(lab.host.next_due(), due_at(EXPIRY_CHECK_MS));
    lab.tick(look);
    assert_eq!(lab.ended(lab.reader), Some(EndCause::Narrowed));
    assert_eq!(lab.host.broker().grants().grants().count(), 0);
}

#[test]
fn a_mark_moves_with_what_a_screen_shows_and_only_then() {
    let mut lab = Lab::new(world(false));
    let marks = |lab: &Lab| lab.host.broker().marks().collect::<Vec<_>>();
    let moved = |lab: &Lab, before: &[(InstallationId, PluginMark)]| {
        let after = marks(lab);
        let one = |(id, mark): &(InstallationId, PluginMark)| !before.contains(&(*id, *mark));
        after
            .iter()
            .filter(|m| one(m))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>()
    };
    let installed = marks(&lab);
    lab.tick(now());
    assert!(
        moved(&lab, &installed).is_empty(),
        "a tick alone moves none"
    );
    lab.wake(lab.reader, now());
    let running = marks(&lab);
    assert_eq!(moved(&lab, &installed), vec![lab.reader], "it runs");
    let id = lab.host.broker().instance_of(lab.reader).unwrap();
    let broker = lab.host.broker_mut();
    broker
        .dispatch(id, line("a line").encode().as_bytes(), now())
        .unwrap();
    assert_eq!(moved(&lab, &running), vec![lab.reader], "it wrote a line");
    let wrote = marks(&lab);
    let reader = lab.reader;
    lab.control(now()).stop(reader).unwrap();
    assert_eq!(moved(&lab, &wrote), vec![lab.reader], "it ended");
    let stopped = marks(&lab);
    lab.control(now()).pause(reader).unwrap();
    assert_eq!(moved(&lab, &stopped), vec![lab.reader], "it is paused");
}
