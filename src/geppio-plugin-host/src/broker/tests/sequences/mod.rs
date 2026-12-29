//! Generated sequences of turns and host changes, against the pure decision and an independent
//! model of chains: grants given and revoked, advanced modes, policies and the projects changed,
//! plugins stopped, paused, resumed and reinstalled, time moving (the time of day also set
//! forward and back on its own), and four plugins taking what
//! waits for them in turns, as the runtime's driver hands them over (`Broker::turn`), each turn
//! sending requests, answers and `started`, computing for a generated time, sometimes breaking
//! a budget or sending a frame the prelude never would, so throttles, failures and
//! suspensions are generated too. Some requests waited in their plugin, and name the delivery they
//! were made in; and some turns say that they left work. After every step:
//!
//! - a request the decision or the chain model refuses when it is dispatched is answered with
//!   an error, and a call or an emit it refused reaches nobody; and none is refused for its chain
//!   against that model;
//! - a call, an endpoint event or a timer's event reaches an instance only when the decision
//!   at that moment allows it (a call that spent a grant for once, when every other step still
//!   allows it);
//! - no plugin receives another plugin's data: a value read from storage is its own, a call
//!   names its true caller, an event its true provider, a reply answers its own request, and
//!   none it stopped waiting for;
//! - an instance goes on with a delivery, before it is given anything else, after a turn that left
//!   work and answered a call, and only then; what it asks then has the chain of that delivery;
//! - what waits for an instance counts what its items count, and its answers and calls are
//!   those among them;
//! - the calls that have a place at an instance, those their callers gave up included, are at most
//!   64, and 32 from one plugin;
//! - nothing panics.
//!
//! Each run counts the states worth reaching and holds a minimum of each.

mod interface;
mod model;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use geppio_plugin_api::protocol::{
    CallId, DenyReason, Event, HeldId, MethodCall, ReplyError, RequestId, StartReason, ToGuest,
    ToHost,
};
use geppio_plugin_api::{CallKind, Capability, EndpointKey, EndpointKind, Name, ProjectKey};
use serde_json::{Value, json};

use super::*;
use crate::authority::Need;
use crate::authority::tests::Lcg;
use crate::broker::Run as Running;
use crate::broker::instance::Ticket;
use crate::broker::waiting::Waiting;
use crate::broker::{Measure, Next, PROVIDER_CALLS};
use crate::grant::Subject;
use crate::projects::{SeenProject, Views};
use crate::runtime::{Breach, Frames, Turn, TurnEnd};
use crate::time::DAY;
use model::{Chains, Made, allowed, chain_refuses, need_of, without_grant};

const THIRD: &str = "acme.third";

/// Does the `steps` steps of the generated run `seed`, `one` for each. When one of them fails it says
/// where that was, for whoever follows that run alone.
fn follow(seed: u64, steps: usize, mut one: impl FnMut(&mut Lcg)) {
    let mut rng = Lcg(seed);
    for step in 0..steps {
        let done = catch_unwind(AssertUnwindSafe(|| one(&mut rng)));
        assert!(
            done.is_ok(),
            "the run of the seed {seed}, at its step {step}"
        );
    }
}

/// What an instance asked, by request id.
#[derive(Clone, Debug)]
enum Asked {
    Read,
    Write,
    Timer,
    Call { tag: u64, command: bool },
    Emit,
}

#[derive(Default)]
struct Side {
    next: u64,
    asked: BTreeMap<u64, (Asked, bool)>,
    /// The numbers of the deliveries whose requests wait, and the last one it gave.
    held: BTreeSet<u64>,
    last_held: u64,
    /// The requests it stopped waiting for.
    cancelled: BTreeSet<u64>,
    calls: Vec<(CallId, Value)>,
    /// Those of `calls` whose callers gave them up.
    given_up: BTreeSet<CallId>,
}

/// The states a run should reach, counted.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    calls: usize,
    events: usize,
    timers: usize,
    refusals: usize,
    reads: usize,
    chain_refusals: usize,
    protected_through_a_chain: usize,
    revoked_in_flight: usize,
    restarts: usize,
    throttled: usize,
    suspended: usize,
    /// Answers that waited, and calls not taken yet, that left with a `cancel`.
    answers_dropped: usize,
    calls_withdrawn: usize,
    /// Calls answered after their callers gave them up.
    answered_late: usize,
    /// Calls that waited which the delivery they were made in refuses, or allows, against the one
    /// they come in.
    refused_for_earlier: usize,
    allowed_for_earlier: usize,
    /// Turns that went on with a delivery.
    went_on: usize,
}

struct Run {
    broker: Broker<MemoryDisk>,
    now: Now,
    third: InstallationId,
    next_installation: u8,
    sides: BTreeMap<InstanceId, Side>,
    chains: Chains,
    tags: u64,
    /// Calls and emits the decision or the chain refused: they must reach nobody.
    refused: BTreeSet<u64>,
    /// Calls made with a grant for once.
    once: BTreeSet<u64>,
    /// Each call's instance and request id, by its tag.
    calls: BTreeMap<u64, (InstanceId, u64)>,
    /// The instances each installation ran.
    started: BTreeMap<InstallationId, BTreeSet<InstanceId>>,
    suspended: BTreeSet<InstallationId>,
    /// The instances whose last turn left work and answered a call.
    left: BTreeSet<InstanceId>,
    seen: Seen,
}

fn third_manifest() -> geppio_plugin_api::Manifest {
    manifest(
        THIRD,
        json!([]),
        json!([]),
        json!([consumption(
            STORE,
            "event",
            "store.changed",
            1,
            "Follows notes."
        )]),
    )
}

fn name_of(broker: &Broker<MemoryDisk>, installation: InstallationId) -> String {
    broker
        .registry
        .get(installation)
        .map_or_else(String::new, |p| {
            p.installation.plugin().id.as_str().to_owned()
        })
}

/// The frames of one turn, the instance's request ids taken from its side.
#[derive(Default)]
struct Building {
    frames: Vec<Vec<u8>>,
    /// Whether one of them answers a call.
    answers: bool,
}

impl Run {
    fn new() -> Run {
        let mut w = world(true);
        let third = installation(THIRD, 4);
        w.broker
            .install(third.clone(), third_manifest(), Vec::new(), now())
            .unwrap();
        Run {
            broker: w.broker,
            now: now(),
            third: third.id(),
            next_installation: 10,
            sides: BTreeMap::new(),
            chains: Chains::default(),
            tags: 0,
            refused: BTreeSet::new(),
            once: BTreeSet::new(),
            calls: BTreeMap::new(),
            started: BTreeMap::new(),
            suspended: BTreeSet::new(),
            left: BTreeSet::new(),
            seen: Seen::default(),
        }
    }

    fn plugins(&self) -> Vec<InstallationId> {
        self.broker.registry.ids()
    }

    fn pick_plugin(&self, rng: &mut Lcg) -> InstallationId {
        let all = self.plugins();
        all[rng.below(all.len())]
    }

    /// One host change.
    fn change(&mut self, rng: &mut Lcg) {
        let (reader, store, other, third) = (
            installation(READER, 1).id(),
            installation(STORE, 2).id(),
            installation(OTHER, 3).id(),
            self.third,
        );
        let edges = [
            (reader, store, EndpointKind::Service, "store.get"),
            (reader, store, EndpointKind::Command, "store.put"),
            (reader, store, EndpointKind::Event, "store.changed"),
            (other, reader, EndpointKind::Service, "reader.list"),
            (other, store, EndpointKind::Command, "store.put"),
            (third, store, EndpointKind::Event, "store.changed"),
        ];
        let lifetimes = [
            Lifetime::Once,
            Lifetime::Session,
            Lifetime::UntilRevoked,
            Lifetime::UntilRevoked,
        ];
        let now = self.now;
        match rng.below(13) {
            0..=3 => {
                let (holder, provider, kind, name) = edges[rng.below(edges.len())];
                let give = Give::Edge {
                    provider,
                    key: crate::fixtures::key(kind, name, 1),
                    lifetime: lifetimes[rng.below(lifetimes.len())],
                };
                let _ = self.broker.give(holder, give, now);
            }
            4 => {
                let grants: Vec<(InstallationId, Subject)> = self
                    .broker
                    .grants
                    .grants()
                    .map(|g| (g.holder().id(), g.subject().clone()))
                    .collect();
                if !grants.is_empty() {
                    let (holder, subject) = grants[rng.below(grants.len())].clone();
                    let _ = self.broker.revoke(holder, &subject, now);
                }
            }
            5 => {
                let _ = self.broker.set_advanced(reader, rng.below(2) == 0, now);
                let give = Give::Capability {
                    capability: Capability::BudgetMemory,
                    scope: None,
                    lifetime: lifetimes[rng.below(lifetimes.len())],
                };
                let _ = self.broker.give(reader, give, now);
            }
            6 => {
                let policies = [
                    Policy::open(),
                    Policy::open(),
                    Policy::open(),
                    Policy::open().without_edges(),
                    Policy::open().denying(Capability::Storage),
                    Policy::open().denying(Capability::Timer),
                    Policy::open().without_advanced(),
                ];
                self.broker
                    .set_policy(policies[rng.below(policies.len())].clone(), now);
            }
            // None of the four may read projects, so none is ever told of this.
            7 => {
                let target = self.pick_plugin(rng);
                let owner = self.broker.registry.get(target);
                let owner = owner.map(|plugin| plugin.installation.clone());
                let mut views = Views::default();
                if let Some(owner) = owner {
                    let seen = SeenProject {
                        key: ProjectKey::from_bytes([1; 16]),
                        name: String::from("Notes"),
                        trusted: rng.below(2) == 0,
                    };
                    views.give(owner, vec![seen]);
                }
                self.broker.projects.set(views);
            }
            8 => {
                let target = self.pick_plugin(rng);
                let _ = match rng.below(8) {
                    0 => self.broker.stop(target, now),
                    1 => self.broker.pause(target, now),
                    2 => self.broker.disable(target, now),
                    _ => self.broker.resume(target),
                };
            }
            9..=11 => {
                self.now = self.now.after(rng.next() % 6_000);
                // Now and then the time of day is set forward or back on its own, by up to a
                // day: grants count by it, nothing scheduled does.
                let wall = self.now.wall.millis();
                match rng.below(8) {
                    0 => self.now.wall = Time::from_millis(wall + rng.next() % DAY),
                    1 => self.now.wall = Time::from_millis(wall.saturating_sub(rng.next() % DAY)),
                    _ => {}
                }
                self.broker.tick(self.now);
            }
            _ => {
                // The third plugin uninstalled and installed again under a new installation id.
                if self.next_installation < 250
                    && self
                        .broker
                        .uninstall(self.third, DataChoice::Remove, now)
                        .is_ok()
                {
                    self.next_installation += 1;
                    let again = installation(THIRD, self.next_installation);
                    if self
                        .broker
                        .install(again.clone(), third_manifest(), Vec::new(), now)
                        .is_ok()
                    {
                        self.third = again.id();
                    }
                }
            }
        }
        self.settle();
    }

    /// What waits for each instance adds up to what its queue says, and the calls that have a
    /// place at it are no more than may.
    fn counts(&self) {
        for (id, instance) in &self.broker.instances {
            let (mut bytes, mut answers) = (0, 0);
            let mut calls: BTreeSet<Ticket> = BTreeSet::new();
            for item in instance.outbox.iter() {
                bytes += item.cost();
                match item {
                    Waiting::Answer { .. } => answers += 1,
                    Waiting::Call { ticket, .. } => assert!(calls.insert(*ticket)),
                    Waiting::Init(_)
                    | Waiting::Cancel(_)
                    | Waiting::Timer(..)
                    | Waiting::Happened(_)
                    | Waiting::Projects => {}
                }
            }
            assert_eq!(instance.outbox.bytes(), bytes, "{id:?}");
            assert_eq!(instance.outbox.answers(), answers, "{id:?}");
            assert!(calls.iter().eq(instance.undelivered.keys()), "{id:?}");
            assert!(instance.load() <= PROVIDER_CALLS, "{id:?}");
            let from = self.started.keys().map(|plugin| instance.load_of(*plugin));
            let most = from.map(|(calls, _)| calls).max().unwrap_or(0);
            assert!(most <= PROVIDER_CALLS / 2, "{id:?}: {most} from one plugin");
        }
    }

    /// Forgets the instances that ended and counts the plugins newly suspended.
    fn settle(&mut self) {
        self.counts();
        let live: BTreeSet<InstanceId> = self.broker.live().into_iter().collect();
        self.sides.retain(|id, _| live.contains(id));
        self.chains.forget(&live);
        for plugin in self.plugins() {
            let suspended = self.broker.run_state(plugin) == Some(Running::Suspended);
            if suspended && self.suspended.insert(plugin) {
                self.seen.suspended += 1;
            } else if !suspended {
                self.suspended.remove(&plugin);
            }
        }
    }

    /// Starts an instance of a random plugin, as a call or an event would.
    fn wake(&mut self, rng: &mut Lcg) {
        let plugin = self.pick_plugin(rng);
        let _ = self.broker.activate(plugin, StartReason::Demand, self.now);
        self.settle();
    }

    /// A request `id` (of `holder`, named `me`) makes in the turn being built.
    fn request(
        &mut self,
        id: InstanceId,
        holder: InstallationId,
        me: &str,
        turn: &mut Building,
        rng: &mut Lcg,
        handling_call: bool,
    ) {
        self.tags += 1;
        let tag = self.tags;
        // Mostly what its manifest consumes, sometimes what it does not.
        let targets: &[(&str, CallKind, &str)] = match me {
            READER => &[
                (STORE, CallKind::Service, "store.get"),
                (STORE, CallKind::Command, "store.put"),
                (STORE, CallKind::Service, "store.list"),
            ],
            OTHER => &[
                (READER, CallKind::Service, "reader.list"),
                (READER, CallKind::Service, "reader.list"),
                (STORE, CallKind::Command, "store.put"),
            ],
            _ => &[
                (STORE, CallKind::Service, "store.get"),
                (THIRD, CallKind::Service, "third.none"),
            ],
        };
        // A plugin handling a call often calls the protected `store.put` on.
        let pick = if handling_call && rng.below(2) == 0 {
            2
        } else {
            [0, 1, 2, 2, 2, 2, 3, 3, 4, 0][rng.below(10)]
        };
        let (call, asked) = match pick {
            0 => (MethodCall::StorageGet { key: skey("k") }, Asked::Read),
            1 => (
                MethodCall::StorageSet {
                    key: skey("k"),
                    value: json(json!({ "owner": me })),
                },
                Asked::Write,
            ),
            2 => {
                let (provider, kind, name) = if handling_call {
                    (STORE, CallKind::Command, "store.put")
                } else {
                    targets[rng.below(targets.len())]
                };
                let call = super::call(provider, kind, name, json!({ "from": me, "n": tag }));
                let asked = Asked::Call {
                    tag,
                    command: kind == CallKind::Command,
                };
                (call, asked)
            }
            3 => {
                let name = ["store.changed", "store.changed", "reader.list"][rng.below(3)];
                (emit(name, json!({ "from": me, "n": tag })), Asked::Emit)
            }
            _ => (
                MethodCall::TimerSet {
                    name: Name::parse("tick.t").unwrap(),
                    after_ms: 1_000,
                    every_ms: Some(1_000 + rng.next() % 2_000),
                },
                Asked::Timer,
            ),
        };
        let need = need_of(&call);
        let mut refused = !allowed(&self.broker, holder, &need, self.now);
        let side = self.sides.get(&id);
        let next = side.map_or(1, |side| side.next + 1);
        // One of three waited, when any does: a random one of the numbers that are open.
        let held = side.filter(|side| !side.held.is_empty() && rng.below(3) == 0);
        let held = held.and_then(|side| side.held.iter().nth(rng.below(side.held.len())).copied());
        let besides = self.chains.upstream(id, holder, None);
        let made = match asked {
            Asked::Call { tag, .. } => Made::Call(tag),
            Asked::Emit => Made::Emit(tag),
            _ => Made::Other,
        };
        let upstream = self.chains.made(id, holder, (next, held), made);
        if let Need::Edge { provider, key } = &need {
            let caller = self
                .broker
                .registry
                .get(holder)
                .map(|p| p.installation.clone());
            let target = self
                .broker
                .registry
                .by_ref(provider)
                .map(|p| p.installation.clone());
            if let (Some(caller), Some(target)) = (caller, target) {
                let once = self
                    .broker
                    .grants
                    .find_edge(&caller, &target, key)
                    .is_some_and(|g| g.lifetime() == Lifetime::Once);
                if once {
                    self.once.insert(tag);
                }
                let along =
                    |upstream| chain_refuses(&self.broker, target.id(), &need, upstream, self.now);
                let (by_chain, by_the_other) = (along(&upstream), along(&besides));
                if !refused {
                    self.seen.refused_for_earlier += usize::from(by_chain && !by_the_other);
                    self.seen.allowed_for_earlier += usize::from(by_the_other && !by_chain);
                    refused = by_chain;
                    self.seen.chain_refusals += usize::from(by_chain);
                }
            }
        }
        if refused && matches!(asked, Asked::Call { .. } | Asked::Emit) {
            self.refused.insert(tag);
        }
        if matches!(asked, Asked::Call { .. }) {
            self.calls.insert(tag, (id, next));
        }
        let side = self.sides.entry(id).or_default();
        side.next = next;
        side.asked.insert(next, (asked, refused));
        let frame = ToHost::Request {
            id: RequestId::new(next).unwrap(),
            held: held.and_then(HeldId::new),
            call,
        };
        turn.frames.push(frame.encode().into_bytes());
    }

    /// `id` says that what it asks now waits, under a new number or one that is open; or that
    /// nothing of an open one waits any more.
    fn hold(
        &mut self,
        (id, holder): (InstanceId, InstallationId),
        turn: &mut Building,
        rng: &mut Lcg,
    ) {
        let side = self.sides.entry(id).or_default();
        let open: Vec<u64> = side.held.iter().copied().collect();
        let one = open.get(rng.below(4)).copied();
        let frame = match one {
            Some(one) if rng.below(2) == 0 => {
                side.held.remove(&one);
                self.chains.frees(id, one);
                ToHost::Freed(HeldId::new(one).unwrap())
            }
            _ => {
                let one = one.unwrap_or_else(|| {
                    side.last_held += 1;
                    side.held.insert(side.last_held);
                    side.last_held
                });
                self.chains.holds(id, holder, one);
                ToHost::Held(HeldId::new(one).unwrap())
            }
        };
        turn.frames.push(frame.encode().into_bytes());
    }

    /// `id` stops waiting for one of its last requests, those of this turn included.
    fn cancel(&mut self, id: InstanceId, turn: &mut Building, rng: &mut Lcg) {
        let Some(side) = self.sides.get_mut(&id).filter(|side| side.next > 0) else {
            return;
        };
        let back = rng.next() % side.next.min(4);
        side.cancelled.insert(side.next - back);
        let request = RequestId::new(side.next - back).unwrap();
        turn.frames
            .push(ToHost::Cancel(request).encode().into_bytes());
        let Some(instance) = self.broker.instances.get(&id) else {
            return;
        };
        let answered =
            |item: &Waiting| matches!(item, Waiting::Answer { request: r, .. } if *r == request);
        self.seen.answers_dropped += usize::from(instance.outbox.iter().any(answered));
        let call = instance.requests.get(&request);
        let untaken = call.is_some_and(|call| {
            let provider = self.broker.instances.get(&call.provider);
            provider.is_some_and(|p| p.undelivered.contains_key(&call.ticket))
        });
        self.seen.calls_withdrawn += usize::from(untaken);
    }

    /// A random instance takes what waits for it, one frame at a time, each in its own turn.
    fn deliver(&mut self, rng: &mut Lcg) {
        let live = self.broker.live();
        if live.is_empty() {
            return;
        }
        let id = live[rng.below(live.len())];
        for _ in 0..1 + rng.below(4) {
            if !self.broker.is_live(id) {
                break;
            }
            self.take_one(id, rng);
        }
        self.settle();
    }

    fn take_one(&mut self, id: InstanceId, rng: &mut Lcg) {
        let Some(holder) = self.broker.instances.get(&id).map(|i| i.installation.id()) else {
            return;
        };
        let me = name_of(&self.broker, holder);
        // What the decision allows now, before the frame is taken: `holder` receiving
        // another plugin's events, and other plugins calling `holder`.
        let mut events = BTreeMap::new();
        let mut callers = BTreeMap::new();
        for other in self.plugins().into_iter().filter(|p| *p != holder) {
            let Some(plugin) = self.broker.registry.get(other) else {
                continue;
            };
            let (provider, manifest) = (
                plugin.installation.plugin().clone(),
                plugin.manifest.clone(),
            );
            for exposure in manifest.exposures() {
                let need = Need::Edge {
                    provider: provider.clone(),
                    key: exposure.key().clone(),
                };
                events.insert(
                    (other, exposure.key().clone()),
                    allowed(&self.broker, holder, &need, self.now),
                );
            }
        }
        if let Some(plugin) = self.broker.registry.get(holder) {
            let (provider, manifest) = (
                plugin.installation.plugin().clone(),
                plugin.manifest.clone(),
            );
            for caller in self.plugins().into_iter().filter(|c| *c != holder) {
                for exposure in manifest.exposures() {
                    let need = Need::Edge {
                        provider: provider.clone(),
                        key: exposure.key().clone(),
                    };
                    let yes = allowed(&self.broker, caller, &need, self.now);
                    let spent = without_grant(&self.broker, caller, &need, self.now);
                    callers.insert(
                        (name_of(&self.broker, caller), exposure.key().clone()),
                        (yes, spent),
                    );
                }
            }
        }
        let timers = self.broker.policy.allows(Capability::Timer);
        if self.broker.throttled(id, self.now) {
            self.seen.throttled += 1;
        }
        let bytes = match self.broker.next_turn(id, self.now) {
            None => return,
            Some(Next::Frame(bytes)) => bytes,
            Some(Next::GoOn) => {
                assert!(self.left.remove(&id), "{me} goes on with nothing");
                self.seen.went_on += 1;
                return self.act((id, holder), &me, Building::default(), false, rng);
            }
        };
        assert!(!self.left.contains(&id), "{me} did not go on first");
        let frame = ToGuest::decode(&bytes).unwrap();
        let mut turn = Building::default();
        let mut handling_call = false;
        match frame {
            ToGuest::Init(_) => {
                self.chains.took_other(id);
                let runs = self.started.entry(holder).or_default();
                if runs.insert(id) && runs.len() > 1 {
                    self.seen.restarts += 1;
                }
                for _ in 0..rng.below(3) {
                    self.request(id, holder, &me, &mut turn, rng, false);
                }
                turn.frames.push(ToHost::Started.encode().into_bytes());
            }
            ToGuest::Event(Event::Timer { .. }) => {
                assert!(timers, "a timer the policy refuses");
                self.chains.took_other(id);
                self.seen.timers += 1;
            }
            ToGuest::Event(Event::Ui(event)) => {
                panic!("nobody opened a surface or did anything here: {event:?}")
            }
            ToGuest::Event(Event::Projects) => panic!("{me} may not read projects"),
            ToGuest::Event(Event::Endpoint {
                provider,
                name,
                version,
                payload,
                ..
            }) => {
                let from = payload.value()["from"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                assert_eq!(
                    from,
                    provider.id.as_str(),
                    "an event names its true provider"
                );
                let n = payload.value()["n"].as_u64().unwrap_or_default();
                assert!(!self.refused.contains(&n), "a refused emit was delivered");
                let source = self
                    .broker
                    .registry
                    .by_ref(&provider)
                    .map(|p| p.installation.id());
                let key = EndpointKey {
                    kind: EndpointKind::Event,
                    name,
                    version,
                };
                let ok = source.is_some_and(|s| events.get(&(s, key)).copied().unwrap_or(false));
                assert!(ok, "an event {me} may not receive now");
                self.chains.took_event(id, n);
                self.seen.events += 1;
            }
            ToGuest::Call(call) => {
                let input = call.input.value().clone();
                let from = input["from"].as_str().unwrap_or_default().to_owned();
                assert_eq!(
                    from,
                    call.caller.id.as_str(),
                    "a call names its true caller"
                );
                let n = input["n"].as_u64().unwrap_or_default();
                assert!(!self.refused.contains(&n), "a refused call was delivered");
                let key = model::edge(
                    call.caller.clone(),
                    call.kind,
                    EndpointKey {
                        kind: EndpointKind::Service,
                        name: call.name.clone(),
                        version: call.version,
                    },
                );
                let Need::Edge { key, .. } = key else {
                    return;
                };
                let (yes, spent) = callers
                    .get(&(from, key.clone()))
                    .copied()
                    .unwrap_or((false, false));
                // A call made with a grant for once, or that took one when it was decided
                // again (the broker marks it), is held to every step but the grant.
                let marked = self.calls.get(&n).is_some_and(|(caller, request)| {
                    self.broker
                        .instances
                        .get(caller)
                        .and_then(|i| i.requests.get(&RequestId::new(*request).unwrap()))
                        .is_some_and(|o| o.once)
                });
                assert!(
                    yes || ((self.once.contains(&n) || marked) && spent),
                    "a call {me} may not receive now: tag {n}"
                );
                let upstream = self.chains.took_call(id, call.id, n);
                if key.name.as_str() == "store.put" && upstream.len() > 1 {
                    self.seen.protected_through_a_chain += 1;
                }
                handling_call = true;
                self.sides
                    .entry(id)
                    .or_default()
                    .calls
                    .push((call.id, input));
                self.seen.calls += 1;
            }
            ToGuest::Cancel(call) => {
                // Its handler stops, and never answers it, or answers it all the same.
                self.chains.took_other(id);
                let stops = rng.below(2) == 0;
                if let Some(side) = self.sides.get_mut(&id) {
                    side.calls.retain(|(c, _)| *c != call || !stops);
                    side.given_up.insert(call);
                }
            }
            ToGuest::Reply {
                id: request,
                outcome,
            } => {
                let side = self.sides.get(&id);
                let cancelled = side.is_some_and(|side| side.cancelled.contains(&request.get()));
                assert!(!cancelled, "{me} got an answer it stopped waiting for");
                self.chains.took_reply(id, request.get());
                self.answered(id, &me, request.get(), outcome);
            }
        }
        self.act((id, holder), &me, turn, handling_call, rng);
    }

    /// The rest of a turn of `id`, named `me`: it answers a call it holds, sometimes, then asks for
    /// more.
    fn act(
        &mut self,
        (id, holder): (InstanceId, InstallationId),
        me: &str,
        mut turn: Building,
        handling_call: bool,
        rng: &mut Lcg,
    ) {
        if rng.below(2) == 0
            && let Some(side) = self.sides.get_mut(&id)
            && let Some((call, input)) = side.calls.pop()
        {
            let reply = ToHost::Reply {
                id: call,
                outcome: Ok(super::json(json!({ "by": me, "for": input }))),
            };
            turn.frames.push(reply.encode().into_bytes());
            turn.answers = true;
            self.seen.answered_late += usize::from(side.given_up.remove(&call));
            self.chains.answered(id, call);
        }
        if rng.below(3) == 0 {
            self.hold((id, holder), &mut turn, rng);
        }
        for _ in 0..rng.below(3) {
            self.request(id, holder, me, &mut turn, rng, handling_call);
        }
        if rng.below(8) == 0 {
            self.cancel(id, &mut turn, rng);
        }
        self.end_turn(id, turn, rng);
    }

    /// Checks the answer to `request` of `id`.
    fn answered(
        &mut self,
        id: InstanceId,
        me: &str,
        request: u64,
        outcome: Result<geppio_plugin_api::Json, ReplyError>,
    ) {
        let asked = self
            .sides
            .get(&id)
            .and_then(|s| s.asked.get(&request))
            .cloned();
        let Some((asked, refused)) = asked else {
            return;
        };
        if refused {
            assert!(outcome.is_err(), "{me}: a refused request was allowed");
            self.seen.refusals += 1;
        }
        match outcome {
            Ok(value) => {
                let value = value.value().clone();
                match asked {
                    Asked::Read => {
                        assert!(
                            value.is_null() || value["owner"] == json!(me),
                            "{me} read another plugin's data: {value}"
                        );
                        self.seen.reads += usize::from(!value.is_null());
                    }
                    Asked::Call {
                        tag,
                        command: false,
                    } => {
                        assert_eq!(value["for"]["from"], json!(me));
                        assert_eq!(value["for"]["n"], json!(tag));
                    }
                    Asked::Call { command: true, .. }
                    | Asked::Write
                    | Asked::Timer
                    | Asked::Emit => {
                        assert!(value.is_null());
                    }
                }
            }
            Err(ReplyError::Revoked) if matches!(asked, Asked::Call { .. }) => {
                self.seen.revoked_in_flight += 1;
            }
            Err(ReplyError::Denied(DenyReason::Chain)) => {
                assert!(refused, "{me}: refused for a chain it does not have");
            }
            Err(_) => {}
        }
    }

    /// Hands the turn to the broker as the runtime's driver would: a generated computation,
    /// sometimes work left, a breach or a frame the prelude never sends.
    fn end_turn(&mut self, id: InstanceId, turn: Building, rng: &mut Lcg) {
        let mut frames = Frames::new();
        for frame in turn.frames {
            assert!(frames.push(frame).is_ok());
        }
        let end = match rng.below(200) {
            0 => TurnEnd::Breach(Breach::Time),
            1 => {
                let _ = frames.push(br#"{"type":"bogus"}"#.to_vec());
                TurnEnd::Settled { used_us: 0 }
            }
            2..=5 => TurnEnd::Settled {
                used_us: (1_500 + rng.next() % 500) * 1_000,
            },
            6..=45 => {
                if turn.answers {
                    self.left.insert(id);
                }
                TurnEnd::More {
                    used_us: rng.next() % 20_000,
                }
            }
            _ => TurnEnd::Settled {
                used_us: rng.next() % 20_000,
            },
        };
        self.broker
            .turn(id, Turn::new(frames, end), Measure::default(), self.now);
    }
}

#[test]
fn generated_sequences_keep_every_delivery_within_the_decision_and_the_chain() {
    let mut total = Seen::default();
    for seed in 0..64u64 {
        let mut run = Run::new();
        follow(seed, 800, |rng| match rng.below(10) {
            0..=2 => run.change(rng),
            3 => run.wake(rng),
            _ => run.deliver(rng),
        });
        let seen = run.seen;
        // Every sequence reaches the common states.
        assert!(
            seen.timers > 0 && seen.refusals > 0 && seen.restarts > 0,
            "seed {seed}: {seen:?}"
        );
        total.calls += seen.calls;
        total.events += seen.events;
        total.timers += seen.timers;
        total.refusals += seen.refusals;
        total.reads += seen.reads;
        total.chain_refusals += seen.chain_refusals;
        total.protected_through_a_chain += seen.protected_through_a_chain;
        total.revoked_in_flight += seen.revoked_in_flight;
        total.restarts += seen.restarts;
        total.throttled += seen.throttled;
        total.suspended += seen.suspended;
        total.answers_dropped += seen.answers_dropped;
        total.calls_withdrawn += seen.calls_withdrawn;
        total.answered_late += seen.answered_late;
        total.refused_for_earlier += seen.refused_for_earlier;
        total.allowed_for_earlier += seen.allowed_for_earlier;
        total.went_on += seen.went_on;
    }
    // And the run reaches the rarer ones, each many times.
    let rare = [
        total.calls,
        total.events,
        total.reads,
        total.chain_refusals,
        total.protected_through_a_chain,
        total.revoked_in_flight,
        total.throttled,
        total.suspended,
        total.answers_dropped,
        total.calls_withdrawn,
        total.answered_late,
        total.refused_for_earlier,
        total.allowed_for_earlier,
        total.went_on,
    ];
    assert!(rare.iter().all(|n| *n >= 10), "{total:?}");
}
