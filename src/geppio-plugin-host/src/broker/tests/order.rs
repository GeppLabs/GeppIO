//! Runtimes that try the wrong order: the frames of a turn are read as the instance's that
//! turn was delivered to, under the chain of the frame it handled, whatever the runtime does
//! with them. A runtime that hands frames back late, or through another instance, gains
//! nothing: the late frames carry the chain of the delivery they come back with (a later
//! event of the same provider, or the reply to a request made under the event's chain), and
//! frames handed back through another instance are that instance's.

use geppio_plugin_api::protocol::{DenyReason, Event, ReplyError, ToGuest};
use geppio_plugin_api::{CallKind, EndpointKind};
use serde_json::json;

use super::lab::*;
use super::*;
use crate::broker::EndCause;
use crate::plugin_host::PluginHost;
use crate::runtime::{Breach, Frames, Launch, PluginRuntime, Turn};
use crate::testing::{self, ManualClock, MemoryInstance, MemoryRuntime};

/// The clock of a host of these tests: it reads `now()` until a test moves it.
fn clock() -> ManualClock {
    ManualClock::new(now())
}

/// The host's tick at `at` on `clock`, then its pumps until nothing waits.
fn ticked<R: PluginRuntime>(host: &mut PluginHost<R, MemoryDisk>, clock: &ManualClock, at: Now) {
    clock.set(at);
    host.tick();
    drain(host);
}

/// The host's pumps at `at` on `clock` until nothing waits.
fn pumped<R: PluginRuntime>(host: &mut PluginHost<R, MemoryDisk>, clock: &ManualClock, at: Now) {
    clock.set(at);
    drain(host);
}

const RELAY: &str = "acme.relay";
const VAULT: &str = "acme.vault";

/// The store, a vault exposing the protected `vault.save`, and a relay that consumes the
/// store's event and the vault's command, both granted. The store emits twice as it starts
/// and sets a timer for a second later; the relay saves to the vault on each event.
fn relayed() -> (World<MemoryDisk>, InstallationId, InstallationId) {
    let mut w = world(false);
    let vault = installation(VAULT, 7);
    let keeps = manifest(
        VAULT,
        json!([]),
        json!([exposure(
            "command",
            "vault.save",
            1,
            true,
            "Keeps a secret."
        )]),
        json!([]),
    );
    w.broker
        .install(vault.clone(), keeps, Vec::new(), now())
        .unwrap();
    let relay = installation(RELAY, 8);
    let relays = manifest(
        RELAY,
        json!([]),
        json!([]),
        json!([
            consumption(STORE, "event", "store.changed", 1, "Follows notes."),
            consumption(VAULT, "command", "vault.save", 1, "Saves notes."),
        ]),
    );
    w.broker
        .install(relay.clone(), relays, Vec::new(), now())
        .unwrap();
    w.grant(relay.id(), w.store, EndpointKind::Event, "store.changed");
    w.grant(relay.id(), vault.id(), EndpointKind::Command, "vault.save");
    (w, relay.id(), vault.id())
}

fn scripts(runtime: &MemoryRuntime) {
    runtime.script(STORE, || {
        on_start(
            |guest| {
                guest.request(emit("store.changed", json!(1)));
                guest.request(emit("store.changed", json!(2)));
                guest.request(lab_timer());
            },
            |_, _| {},
        )
    });
    runtime.script(RELAY, || {
        testing::starting(|frame, guest| {
            if let ToGuest::Event(Event::Endpoint { payload, .. }) = frame {
                let input = payload.value().clone();
                guest.request(call(VAULT, CallKind::Command, "vault.save", input));
            }
        })
    });
}

fn lab_timer() -> geppio_plugin_api::protocol::MethodCall {
    timer("tick.again", 1_000, None)
}

/// What a [`Late`] runtime does with the frames it holds back.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// Every instance's frames, but those of its first turn (so it starts), are handed back
    /// with its next turn.
    Own,
    /// The relay's frames, but those of its first turn, are handed back with the store's next
    /// turn.
    ToStore,
}

/// A runtime that hands frames back in the wrong turn (see [`Hold`]).
struct Late {
    inner: MemoryRuntime,
    hold: Hold,
    shared: Frames,
}

struct LateInstance {
    inner: MemoryInstance,
    plugin: String,
    held: Frames,
    turns: usize,
}

impl PluginRuntime for Late {
    type Instance = LateInstance;

    fn start(&mut self, launch: Launch<'_>, wall: Time) -> Result<LateInstance, Breach> {
        Ok(LateInstance {
            plugin: launch.manifest.id().as_str().to_owned(),
            inner: self.inner.start(launch, wall)?,
            held: Frames::new(),
            turns: 0,
        })
    }

    fn deliver(&mut self, instance: &mut LateInstance, frame: &[u8], wall: Time) -> Turn {
        let (mut frames, end) = self
            .inner
            .deliver(&mut instance.inner, frame, wall)
            .into_parts();
        instance.turns += 1;
        let first = instance.turns == 1;
        // Frames move only through the host's bounded builder, a runtime's own included.
        let append = |to: &mut Frames, from: Frames| {
            for frame in from.iter() {
                let _ = to.push(frame.to_vec());
            }
        };
        match self.hold {
            Hold::Own if !first => {
                frames = std::mem::replace(&mut instance.held, frames);
            }
            Hold::ToStore if instance.plugin == RELAY && !first => {
                append(&mut self.shared, std::mem::take(&mut frames));
            }
            Hold::ToStore if instance.plugin == STORE => {
                append(&mut frames, std::mem::take(&mut self.shared));
            }
            _ => {}
        }
        Turn::new(frames, end)
    }

    fn go_on(&mut self, instance: &mut LateInstance, wall: Time) -> Turn {
        self.inner.go_on(&mut instance.inner, wall)
    }

    fn stop(&mut self, instance: LateInstance) {
        self.inner.stop(instance.inner);
    }
}

fn late(
    hold: Hold,
) -> (
    PluginHost<Late, MemoryDisk>,
    ManualClock,
    InstallationId,
    InstallationId,
    InstallationId,
) {
    let (w, relay, vault) = relayed();
    let inner = MemoryRuntime::new();
    scripts(&inner);
    let runtime = Late {
        inner,
        hold,
        shared: Frames::new(),
    };
    let clock = clock();
    let host = PluginHost::new(w.broker, runtime, clock.boxed());
    (host, clock, w.store, relay, vault)
}

fn denied_chain(received: &[(String, ToGuest)]) -> usize {
    received
        .iter()
        .filter(|(plugin, frame)| {
            plugin == RELAY
                && matches!(
                    frame,
                    ToGuest::Reply {
                        outcome: Err(ReplyError::Denied(DenyReason::Chain)),
                        ..
                    }
                )
        })
        .count()
}

fn vault_calls(received: &[(String, ToGuest)]) -> usize {
    received
        .iter()
        .filter(|(plugin, frame)| plugin == VAULT && matches!(frame, ToGuest::Call(_)))
        .count()
}

#[test]
fn a_call_made_while_handling_an_event_carries_the_events_provider() {
    let (w, relay, _) = relayed();
    let clock = clock();
    let mut host: Host = PluginHost::new(w.broker, MemoryRuntime::new(), clock.boxed());
    scripts(host.runtime());
    host.broker_mut().activate(
        w.store,
        geppio_plugin_api::protocol::StartReason::Demand,
        now(),
    );
    // The store emits as it starts; the next tick fans its events out to the relay.
    ticked(&mut host, &clock, now());
    ticked(&mut host, &clock, now());
    let received = host.runtime().take_received();
    assert_eq!(
        denied_chain(&received),
        2,
        "the store holds no grant for it"
    );
    assert_eq!(vault_calls(&received), 0);
    assert!(host.broker().instance_of(relay).is_some());
}

#[test]
fn a_runtime_that_hands_frames_back_late_gains_nothing() {
    let (mut host, clock, store, relay, _) = late(Hold::Own);
    host.broker_mut().activate(
        store,
        geppio_plugin_api::protocol::StartReason::Demand,
        now(),
    );
    // The store emits as it starts; the next tick fans its events out to the relay.
    for _ in 0..3 {
        ticked(&mut host, &clock, now());
    }
    let received = host.runtime().inner.take_received();
    assert!(host.broker().instance_of(relay).is_some());
    // The first event's call comes back with the second event; the second's with the reply
    // to the first, which carries the chain it was made under.
    assert_eq!(denied_chain(&received), 2);
    assert_eq!(vault_calls(&received), 0);
}

#[test]
fn a_runtime_that_hands_frames_back_through_another_instance_speaks_for_that_one() {
    let (mut host, clock, store, relay, vault) = late(Hold::ToStore);
    host.broker_mut().activate(
        store,
        geppio_plugin_api::protocol::StartReason::Demand,
        now(),
    );
    ticked(&mut host, &clock, now());
    ticked(&mut host, &clock, now());
    assert!(host.broker().ends(store).next().is_none());
    // The store's timer: its turn hands back the relay's two calls, read as the store's. Its
    // channel had used request ids 1 to 3, so the relay's id 1 is one it never would send.
    ticked(&mut host, &clock, at(1_000));
    let received = host.runtime().inner.take_received();
    assert_eq!(vault_calls(&received), 0);
    assert!(
        host.broker().instance_of(vault).is_none(),
        "nothing reached the vault"
    );
    assert!(matches!(
        host.broker().ends(store).last().map(|end| &end.cause),
        Some(EndCause::Frame(_))
    ));
    assert!(host.broker().ends(relay).next().is_none());
    assert!(host.broker().instance_of(relay).is_some());
}

/// A runtime that panics where it is told to, around the in-memory one.
struct Panicky {
    inner: MemoryRuntime,
    start: bool,
    stop: bool,
}

impl PluginRuntime for Panicky {
    type Instance = MemoryInstance;

    fn start(&mut self, launch: Launch<'_>, wall: Time) -> Result<MemoryInstance, Breach> {
        if self.start && launch.manifest.id().as_str() == STORE {
            panic!("the runtime failed to start the store");
        }
        self.inner.start(launch, wall)
    }

    fn deliver(&mut self, instance: &mut MemoryInstance, frame: &[u8], wall: Time) -> Turn {
        self.inner.deliver(instance, frame, wall)
    }

    fn go_on(&mut self, instance: &mut MemoryInstance, wall: Time) -> Turn {
        self.inner.go_on(instance, wall)
    }

    fn stop(&mut self, instance: MemoryInstance) {
        if self.stop {
            panic!("the runtime failed to stop an instance");
        }
        self.inner.stop(instance);
    }
}

fn panicky(start: bool, stop: bool) -> (PluginHost<Panicky, MemoryDisk>, ManualClock) {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let inner = MemoryRuntime::new();
    inner.script(READER, || {
        on_start(
            |guest| {
                guest.request(call(STORE, CallKind::Service, "store.get", json!(1)));
            },
            |_, _| {},
        )
    });
    // The store's script panics on a call, as a runtime's bug would.
    inner.script(STORE, || {
        testing::starting(|frame, _guest| {
            if let ToGuest::Call(_) = frame {
                panic!("the runtime failed while running the store");
            }
        })
    });
    let clock = clock();
    let host = PluginHost::new(w.broker, Panicky { inner, start, stop }, clock.boxed());
    (host, clock)
}

#[test]
fn a_runtime_that_panics_is_a_trap_for_that_instance_and_the_host_goes_on() {
    for (start, stop) in [(false, false), (true, false), (false, true)] {
        let (mut host, clock) = panicky(start, stop);
        let (reader, store) = (installation(READER, 1).id(), installation(STORE, 2).id());
        host.broker_mut().activate(
            reader,
            geppio_plugin_api::protocol::StartReason::Demand,
            now(),
        );
        pumped(&mut host, &clock, now());
        let received = host.runtime().inner.take_received();
        let answered = received.iter().any(|(plugin, frame)| {
            plugin == READER
                && matches!(
                    frame,
                    ToGuest::Reply {
                        outcome: Err(ReplyError::Unavailable),
                        ..
                    }
                )
        });
        assert!(answered, "{start} {stop}: the caller is answered");
        assert_eq!(
            host.broker()
                .ends(store)
                .last()
                .map(|end| end.cause.clone()),
            Some(EndCause::Breach(Breach::Trap)),
            "{start} {stop}"
        );
        // The host goes on: the reader runs, and a Stop that panics in the runtime too.
        assert!(host.broker().instance_of(reader).is_some());
        host.control().stop(reader).unwrap();
        pumped(&mut host, &clock, now());
        assert!(host.broker().instance_of(reader).is_none());
        ticked(&mut host, &clock, now().after(1_000));
    }
}

#[test]
fn a_runtime_cannot_hand_the_host_an_unbounded_turn() {
    let w = world(false);
    let inner = MemoryRuntime::new();
    inner.script(READER, || {
        on_start(
            |guest| {
                guest.request(keep("n", json!(1)));
                // Ten thousand frames that are not log lines, and as many log lines.
                for n in 0..10_000 {
                    guest.raw(&format!(r#"{{"type":"cancel","id":{n}}}"#));
                    guest.send(&line("x"));
                }
            },
            |_, _| {},
        )
    });
    let clock = clock();
    let mut host: Host = PluginHost::new(w.broker, inner, clock.boxed());
    let reader = installation(READER, 1).id();
    host.broker_mut().activate(
        reader,
        geppio_plugin_api::protocol::StartReason::Demand,
        now(),
    );
    pumped(&mut host, &clock, now());
    assert_eq!(
        host.broker()
            .ends(reader)
            .last()
            .map(|end| end.cause.clone()),
        Some(EndCause::Flood)
    );
    assert_eq!(
        host.broker().log(reader).count(),
        0,
        "none of its frames was read"
    );
}
