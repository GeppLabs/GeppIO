//! A running instance of a plugin, as the broker holds it: the installation it was created
//! for (its only identity), the channel that reads its frames, the frames waiting for it
//! (encoded), its requests waiting for a provider, the calls it serves, the event delivery it
//! is handling, its budgets and its counters.
//!
//! **A call to an instance** waits in its outbox as a ticket and gets its id from the
//! instance's channel only when the instance takes it, so a provider numbers exactly the calls
//! it received and can answer no other. Once delivered, the call is in the instance's chain
//! until the instance itself answers it or ends, whatever happens on the caller's side: a call
//! the caller cancelled, that timed out, whose caller ended or lost its grant stays in the
//! chain, so a caller cannot take itself out of the chain of a plugin still working for it; and
//! it keeps its place among those its caller's plugin and the instance may have
//! ([`PROVIDER_CALLS`](super::PROVIDER_CALLS)), so giving up makes no room for more. Such a call
//! keeps the instance from being idle only until its deadline.
//!
//! **A delivery's slice** ([`Slice`]): from the moment a frame is taken until the next frame is
//! taken for that instance, everything the instance sends carries what that frame carries: a
//! call's caller and the caller's chain, an endpoint event's provider and the provider's chain,
//! or, for a reply, the chain of the request it answers, with what that request was handling. An
//! act of the person carries no chain but its gesture ([`Gesture`]), and so do the answers to what
//! the instance asks while it handles it. A request that waited in the instance names the delivery
//! it was made in, and carries what that one did (`made_in.rs`).

use std::collections::{BTreeMap, VecDeque};

use geppio_plugin_api::protocol::{CallId, HeldId, ReplyError, RequestId, ToGuest};
use geppio_plugin_api::{
    Budgets, CallKind, Channel, EndpointKey, EndpointVersion, Json, Name, PluginRef,
};

use super::acts::{Gesture, Happened};
use super::chain::Chain;
use super::made_in::{HELD_BUSY, MadeIn};
use super::waiting::{Outbox, Waiting};
use crate::identity::{Installation, InstallationId};
use crate::service::Wait;
use crate::time::{Monotonic, SECOND};

/// How long an instance has to start (to send `started`), in ms, counting only the time in
/// which the host owed it nothing: from each frame it takes before it started (its `init`, a
/// reply), and never while one waits for it (its installation used its time share, the pump
/// was serving others, or none came yet). One that has not started by then is ended, a
/// failure. While it waits for the answer to a call of its own, it has until that call's
/// deadline and [`REPLY_TAKE_MS`] more, if that is later; the answer then waits for it.
pub const START_MS: u64 = 5_000;

/// The time a starting instance has to take the answer to a call it waits for (a `timeout`
/// at the latest) and go on, past that call's deadline.
pub const REPLY_TAKE_MS: u64 = 1_000;

/// What an instance is handling, by who brought it: a call's caller, an endpoint event's
/// provider (by installation), or one of its own timers. How an instance ended keeps it, so a
/// screen can say who triggered a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Handling {
    /// A call from this installation.
    Call {
        /// The caller.
        caller: InstallationId,
    },
    /// An endpoint event of this installation.
    Event {
        /// The provider.
        provider: InstallationId,
    },
    /// One of its own timers.
    Timer,
    /// What happened in one of its surfaces, or on its status item: the person did it, or the
    /// surface came into view or left it.
    Interface,
    /// What it may see of the projects changed.
    Projects,
}

/// What a delivery carries until the next delivery to the same instance: its chain, what it
/// handles and the act of the person it comes from (see the module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Slice {
    pub(crate) chain: Chain,
    pub(crate) origin: Option<Handling>,
    /// Never told from `origin`: a surface that comes into view is no act.
    pub(crate) gesture: Option<Gesture>,
}

/// A call the instance took whose caller stopped waiting, until the instance answers it or
/// ends: its chain, the installation it came from, its deadline, until which it keeps the
/// instance from being idle, and what its input weighs.
#[derive(Clone, Debug)]
pub(crate) struct Orphan {
    pub(crate) chain: Chain,
    pub(crate) from: InstallationId,
    pub(crate) deadline: Monotonic,
    pub(crate) weight: usize,
}

/// The window of the time share, in whole seconds of the monotonic clock: the computation of
/// an installation's turns and starts in the last [`SHARE_SECONDS`] seconds (the current one
/// included), whichever of its instances ran them, counted in µs, is held to
/// `Budgets::share_ms` (15,000 ms); past it, its deliveries wait (a throttle, never a
/// failure).
pub const SHARE_SECONDS: u64 = 60;

/// An instance, as the broker that created it names it. Only the broker makes one, so a
/// runtime holds ids it was given and nothing else, and an instance's identity is whatever
/// installation the broker created it for:
///
/// ```compile_fail
/// let forged = geppio_plugin_host::broker::InstanceId(1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstanceId(pub(super) u64);

impl InstanceId {
    /// Its number, for the interface to tell the runs of a plugin apart: from 1, and larger than
    /// that of every instance before it.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// A call between two instances, as the broker follows it from the moment it is accepted,
/// before the provider's channel gives it an id. Never seen by a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Ticket(pub(super) u64);

/// A call this instance made to a provider, waiting for its answer.
#[derive(Clone, Debug)]
pub(crate) struct Outbound {
    /// The provider's instance.
    pub(crate) provider: InstanceId,
    /// The provider's installation, as when the call was made.
    pub(crate) provider_installation: Installation,
    /// The call, as the broker follows it.
    pub(crate) ticket: Ticket,
    /// The endpoint.
    pub(crate) key: EndpointKey,
    /// Whether it rested on a grant for once, spent by the call itself.
    pub(crate) once: bool,
    /// What the caller was handling when it called, and the chain the call was checked
    /// against: its answer is handled under it too.
    pub(crate) carried: Slice,
    /// When the caller is answered `timeout`.
    pub(crate) deadline: Monotonic,
}

/// A call for this instance as a provider.
#[derive(Clone, Debug)]
pub(crate) struct Inbound {
    /// The call, as the broker follows it.
    pub(crate) ticket: Ticket,
    /// The caller's instance.
    pub(crate) caller: InstanceId,
    /// The caller's installation.
    pub(crate) from: InstallationId,
    /// When its caller stops waiting for it.
    pub(crate) deadline: Monotonic,
    /// The request it answers, in the caller's channel.
    pub(crate) request: RequestId,
    /// A command (answered `null`) or a service.
    pub(crate) kind: CallKind,
    /// What its input weighs: its handler may keep it until it answers.
    pub(crate) weight: usize,
    /// The caller and the caller's own chain: what a request made while serving this call
    /// carries.
    pub(crate) chain: Chain,
}

/// A call accepted for this instance and not taken yet: what its frame will hold, the input
/// encoded.
#[derive(Clone, Debug)]
pub(crate) struct Undelivered {
    pub(crate) inbound: Inbound,
    pub(crate) name: Name,
    pub(crate) version: EndpointVersion,
    pub(crate) caller: PluginRef,
    pub(crate) input: String,
}

/// An instance.
#[derive(Debug)]
pub(crate) struct Instance {
    pub(crate) installation: Installation,
    pub(crate) channel: Channel,
    /// What waits for it, and what that counts.
    pub(crate) outbox: Outbox,
    pub(crate) requests: BTreeMap<RequestId, Outbound>,
    /// Calls accepted for it and not taken yet, each with its place in the outbox.
    pub(crate) undelivered: BTreeMap<Ticket, (u64, Undelivered)>,
    /// Calls it took and has not answered, its caller still waiting.
    pub(crate) serving: BTreeMap<CallId, Inbound>,
    /// Calls it took and has not answered, its caller no longer waiting.
    pub(crate) orphans: BTreeMap<CallId, Orphan>,
    /// What the frame it is handling carries, from that frame's delivery until the next one.
    pub(crate) slice: Option<Slice>,
    /// What its deliveries whose requests wait carried.
    pub(crate) made_in: MadeIn,
    /// Whether its last turn left something of the delivery to go on with, before any other frame
    /// (`turns.rs`).
    pub(crate) unfinished: bool,
    /// The bytes of the trees read since it last took a frame, and of the whole texts that its
    /// pieces made.
    pub(crate) trees: usize,
    pub(crate) texts: usize,
    /// Its effective budgets, as its `init` told it.
    pub(crate) budgets: Budgets,
    /// Whether it may stay alive while idle (`background.persistent`), as at its start.
    pub(crate) persistent: bool,
    /// When it was created.
    pub(crate) since: Monotonic,
    /// When it is ended unless it sent `started` or a frame waits for it ([`START_MS`]).
    pub(crate) start_by: Monotonic,
    /// When it last took a frame that was not about its own timers: what idle counts from.
    pub(crate) active: Monotonic,
}

impl Instance {
    /// A new instance of `installation`, its `init` waiting.
    pub(crate) fn new(
        installation: Installation,
        channel: Channel,
        init: ToGuest,
        budgets: Budgets,
        persistent: bool,
        now: Monotonic,
    ) -> Instance {
        let mut instance = Instance {
            installation,
            channel,
            outbox: Outbox::default(),
            requests: BTreeMap::new(),
            undelivered: BTreeMap::new(),
            serving: BTreeMap::new(),
            orphans: BTreeMap::new(),
            slice: None,
            made_in: MadeIn::default(),
            unfinished: false,
            trees: 0,
            texts: 0,
            budgets,
            persistent,
            since: now,
            start_by: now.after(START_MS),
            active: now,
        };
        instance.outbox.push(Waiting::Init(encoded(&init)));
        instance
    }

    /// Queues the `cancel` of the call `call`, whose caller stopped waiting.
    pub(crate) fn cancel(&mut self, call: CallId) {
        let bytes = encoded(&ToGuest::Cancel(call));
        self.outbox.push(Waiting::Cancel(bytes));
    }

    /// Queues the answer to its request `request`, made under `carried`: the instance handles
    /// it under that slice, so what it does once the request is answered still carries it.
    pub(crate) fn answer(
        &mut self,
        request: RequestId,
        outcome: Result<Json, ReplyError>,
        carried: Slice,
    ) {
        let id = request;
        let bytes = encoded(&ToGuest::Reply { id, outcome });
        self.outbox.push(Waiting::Answer {
            request,
            bytes,
            carried,
        });
    }

    /// It takes something that begins: a call, an event or a timer's event, which `origin`
    /// brought along `chain`, or something that happened in a surface, with the `gesture` of an
    /// act of the person.
    pub(crate) fn begin(&mut self, chain: Chain, origin: Handling, gesture: Option<Gesture>) {
        self.slice = Some(Slice {
            chain,
            origin: Some(origin),
            gesture,
        });
    }

    /// What a request it makes now carries, for the delivery of its answer.
    pub(crate) fn slice_now(&self) -> Slice {
        Slice {
            chain: super::chain::of(self),
            origin: self.slice.as_ref().and_then(|slice| slice.origin),
            gesture: self.slice.as_ref().and_then(|slice| slice.gesture),
        }
    }

    /// Requests that it made in this delivery wait in it, under the number `id`.
    pub(crate) fn hold(&mut self, id: HeldId) {
        let slice = self.slice_now();
        self.made_in.hold(id, slice);
    }

    /// Whether it may be handed something that begins: once it started, unless so much waits in it
    /// ([`HELD_BUSY`]) that it first goes on with that, for which answers still come.
    pub(crate) fn may_begin(&self) -> bool {
        let answers = !self.requests.is_empty() || self.outbox.answers() > 0;
        self.channel.started() && !(answers && self.made_in.open() >= HELD_BUSY)
    }

    /// Queues what its surfaces hold for it as it starts, in that order.
    pub(crate) fn queue_first(&mut self, first: Vec<Happened>) {
        for happened in first {
            self.outbox.push(Waiting::Happened(Box::new(happened)));
        }
    }

    /// Queues a call that waits to be taken.
    pub(crate) fn queue_call(&mut self, ticket: Ticket, call: Undelivered) {
        let weight = call.inbound.weight;
        let place = self.outbox.push(Waiting::Call { ticket, weight });
        self.undelivered.insert(ticket, (place, call));
    }

    /// Queues the event of its timer `name`, set with `wait`, which fired, unless one waits
    /// already: a timer has at most one event waiting, so a pause or a throttle brings no burst.
    pub(crate) fn queue_timer(&mut self, name: Name, wait: Wait) {
        if self.outbox.timer(&name).is_none() {
            self.outbox.push(Waiting::Timer(name, wait));
        }
    }

    /// Queues that what it may see of the projects changed, unless that waits already: it says
    /// nothing of what changed, so one stands for all.
    pub(crate) fn queue_projects(&mut self) {
        if !self.outbox.has_projects() {
            self.outbox.push(Waiting::Projects);
        }
    }

    /// The event its timer `name` fired leaves, if it waits.
    pub(crate) fn drop_timer(&mut self, name: &Name) {
        if let Some(place) = self.outbox.timer(name) {
            self.outbox.drop_at(place);
        }
    }

    /// The caller of the call `ticket` stopped waiting. `None` when the call was never
    /// delivered (it is withdrawn and will never be); otherwise the id it was delivered with,
    /// for a `cancel`: the call stays in the chain and keeps its place.
    pub(crate) fn abandon(&mut self, ticket: Ticket) -> Option<CallId> {
        if let Some((place, _)) = self.undelivered.remove(&ticket) {
            self.outbox.drop_at(place);
            return None;
        }
        let call = self
            .serving
            .iter()
            .find(|(_, inbound)| inbound.ticket == ticket)
            .map(|(call, _)| *call)?;
        let inbound = self.serving.remove(&call)?;
        let orphan = Orphan {
            chain: inbound.chain,
            from: inbound.from,
            deadline: inbound.deadline,
            weight: inbound.weight,
        };
        self.orphans.insert(call, orphan);
        Some(call)
    }

    /// Whether something waits for it that it may take at any time (its `init`, an answer, a
    /// `cancel`): the host owes it that, so its start cannot be late.
    pub(crate) fn owed(&self) -> bool {
        self.outbox.has_next(false)
    }

    /// How many calls have a place here: waiting for it, or taken and not answered, whether or
    /// not their callers still wait.
    pub(crate) fn load(&self) -> usize {
        self.undelivered.len() + self.to_answer()
    }

    /// How many of them came from the installation `from`, and what their inputs weigh.
    pub(crate) fn load_of(&self, from: InstallationId) -> (usize, usize) {
        let waiting = self.undelivered.values().map(|(_, call)| &call.inbound);
        let waiting = waiting.map(|call| (call.from, call.weight));
        let theirs = waiting
            .chain(self.taken())
            .filter(|(caller, _)| *caller == from);
        theirs.fold((0, 0), |(calls, weight), (_, one)| {
            (calls + 1, weight + one)
        })
    }

    /// How many calls it took and has not answered, their callers still waiting or not.
    pub(crate) fn to_answer(&self) -> usize {
        self.serving.len() + self.orphans.len()
    }

    /// What the inputs of the calls it took and has not answered weigh.
    pub(crate) fn taken_bytes(&self) -> usize {
        self.taken().map(|(_, weight)| weight).sum()
    }

    /// The calls it took and has not answered, its caller still waiting or not: where each came
    /// from and what its input weighs.
    fn taken(&self) -> impl Iterator<Item = (InstallationId, usize)> {
        let serving = self.serving.values().map(|call| (call.from, call.weight));
        let given_up = self.orphans.values().map(|call| (call.from, call.weight));
        serving.chain(given_up)
    }

    /// Whether it has work at `now`: something its last turn left, a frame waiting (a timer's event
    /// and a change of its projects aside), a call to answer, a call whose caller stopped waiting
    /// until that call's deadline, or a request waiting for an answer. Its own timers never keep it
    /// alive: it is suspended without other work and started again when one fires. Nor do its
    /// projects: what it runs again for reads them anew.
    pub(crate) fn busy(&self, now: Monotonic) -> bool {
        self.unfinished
            || self.owed()
            || self.outbox.has_happened()
            || !self.requests.is_empty()
            || !self.serving.is_empty()
            || self.orphans.values().any(|orphan| now < orphan.deadline)
            || !self.undelivered.is_empty()
    }
}

/// `frame` as it waits: encoded, in the room it needs and no more (a text that was written a
/// piece at a time may hold twice its length).
fn encoded(frame: &ToGuest) -> Vec<u8> {
    let mut bytes = frame.encode().into_bytes();
    bytes.shrink_to_fit();
    bytes
}

/// The time share of one installation: the computation of its instances' turns and starts in
/// the window, per second of the monotonic clock: which second, and how long in µs. At most
/// [`SHARE_SECONDS`] entries. It belongs to the installation, so a new instance starts with
/// what the ended ones computed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Share {
    seconds: VecDeque<(u64, u64)>,
}

impl Share {
    /// Records `used_us` of computation at `now`.
    pub(crate) fn charge(&mut self, used_us: u64, now: Monotonic) {
        let second = now.millis() / SECOND;
        self.forget(second);
        match self.seconds.back_mut() {
            Some((at, us)) if *at >= second => *us = us.saturating_add(used_us),
            _ => self.seconds.push_back((second, used_us)),
        }
    }

    /// The computation recorded in the window that ends at `now`, in µs.
    pub(crate) fn used(&self, now: Monotonic) -> u64 {
        let second = now.millis() / SECOND;
        self.seconds
            .iter()
            .filter(|(at, _)| second.saturating_sub(*at) < SHARE_SECONDS)
            .fold(0u64, |sum, (_, us)| sum.saturating_add(*us))
    }

    /// When less than `share_us` of what is recorded will be left in the window, for one that
    /// holds as much or more at `now`: the end of the second the last of the excess leaves it
    /// in. `None` when time alone never brings it there.
    pub(crate) fn frees_at(&self, share_us: u64, now: Monotonic) -> Option<Monotonic> {
        let mut left = self.used(now);
        let second = now.millis() / SECOND;
        for (at, us) in &self.seconds {
            if second.saturating_sub(*at) >= SHARE_SECONDS {
                continue;
            }
            left = left.saturating_sub(*us);
            if left < share_us {
                let gone = at.saturating_add(SHARE_SECONDS).saturating_mul(SECOND);
                return Some(Monotonic::from_millis(gone));
            }
        }
        None
    }

    /// Forgets the seconds that left the window by `second`.
    fn forget(&mut self, second: u64) {
        while self
            .seconds
            .front()
            .is_some_and(|(at, _)| second.saturating_sub(*at) >= SHARE_SECONDS)
        {
            self.seconds.pop_front();
        }
    }
}
