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
//! chain (as one of at most [`ORPHANS`], then in a union kept for the instance's life), so a
//! caller cannot take itself out of the chain of a plugin still working for it. Such a call
//! keeps the instance from being idle only until its deadline.
//!
//! **A delivery's slice** ([`Slice`]): from the moment a frame is taken until the next frame is
//! taken for that instance, everything the instance sends carries what that frame carries: a
//! call's caller and the caller's chain, an endpoint event's provider and the provider's chain,
//! or, for a reply, the chain of the request it answers, with what that request was handling.

use std::collections::{BTreeMap, VecDeque};

use geppio_plugin_api::protocol::{CallId, RequestId, ToGuest};
use geppio_plugin_api::{
    Budgets, CallKind, Channel, EndpointKey, EndpointVersion, Name, PluginRef,
};

use super::chain::Chain;
use super::rate::Bucket;
use crate::identity::{Installation, InstallationId};
use crate::time::{Monotonic, SECOND};

/// The most calls an instance keeps in its chain individually after their callers stopped
/// waiting; beyond, their chains join a union kept until the instance ends.
pub const ORPHANS: usize = 64;

/// How long an instance has to start (to send `started`), in ms, counting only the time in
/// which the host owed it nothing: from each frame it takes before it started (its `init`, a
/// reply), and never while one waits for it (its installation used its time share, the pump
/// was serving others, or none came yet). One that has not started by then is ended, a
/// failure. While it waits for the answer to a call of its own, it has until that call's
/// deadline and [`REPLY_TAKE_MS`] more, if that is later; the answer then waits for it. While it waits for the answer to a call of its
/// own, it has until that call's deadline and [`REPLY_TAKE_MS`] more, if that is later.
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
}

/// What a delivery carries until the next delivery to the same instance: its chain and what
/// it handles (see the module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Slice {
    pub(crate) chain: Chain,
    pub(crate) origin: Option<Handling>,
}

/// A call the instance took whose caller stopped waiting: its chain, until the instance
/// answers it or ends, and its deadline, until which it keeps the instance from being idle.
#[derive(Clone, Debug)]
pub(crate) struct Orphan {
    pub(crate) chain: Chain,
    pub(crate) deadline: Monotonic,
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

/// A call between two instances, as the broker follows it from the moment it is accepted,
/// before the provider's channel gives it an id. Never seen by a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Ticket(pub(super) u64);

/// A frame waiting for an instance: a frame of the host, encoded (with whether it may reach
/// the instance before it started: its `init` and replies; and, for a reply, the chain of the
/// request it answers, which the instance handles it under), a call that gets its id when the
/// instance takes it, or a timer that fired, authorized again when the instance takes it.
#[derive(Clone, Debug)]
pub(crate) enum Waiting {
    Frame {
        early: bool,
        bytes: Vec<u8>,
        carried: Option<Slice>,
    },
    Call(Ticket),
    Timer(Name),
}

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
    /// The chain the call was checked against.
    pub(crate) chain: Chain,
    /// What the caller was handling when it called: its answer is handled under it too.
    pub(crate) origin: Option<Handling>,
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
    /// Frames for the instance, in order.
    pub(crate) outbox: VecDeque<Waiting>,
    /// The bytes of the frames and call inputs waiting for it.
    pub(crate) waiting_bytes: usize,
    pub(crate) requests: BTreeMap<RequestId, Outbound>,
    /// Calls accepted for it and not taken yet.
    pub(crate) undelivered: BTreeMap<Ticket, Undelivered>,
    /// Calls it took and has not answered, its caller still waiting.
    pub(crate) serving: BTreeMap<CallId, Inbound>,
    /// Calls it took and has not answered, its caller no longer waiting.
    pub(crate) orphans: BTreeMap<CallId, Orphan>,
    /// The chains of orphans beyond [`ORPHANS`], until the instance ends.
    pub(crate) sticky: Chain,
    /// What the frame it is handling carries, from that frame's delivery until the next one.
    pub(crate) slice: Option<Slice>,
    pub(crate) rate: Bucket,
    /// Its effective budgets, as its `init` told it.
    pub(crate) budgets: Budgets,
    /// Whether it may stay alive while idle (`background.persistent`), as at its start.
    pub(crate) persistent: bool,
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
            outbox: VecDeque::new(),
            waiting_bytes: 0,
            requests: BTreeMap::new(),
            undelivered: BTreeMap::new(),
            serving: BTreeMap::new(),
            orphans: BTreeMap::new(),
            sticky: Chain::new(),
            slice: None,
            rate: Bucket::requests(now),
            budgets,
            persistent,
            start_by: now.after(START_MS),
            active: now,
        };
        instance.send(&init);
        instance
    }

    /// Queues a frame of the host, encoded.
    pub(crate) fn send(&mut self, frame: &ToGuest) {
        self.queue_frame(frame, None);
    }

    /// Queues a reply to a request made under `slice`: the instance handles it under that
    /// slice, so what it does once the request is answered still carries it.
    pub(crate) fn answer(&mut self, frame: &ToGuest, slice: Slice) {
        self.queue_frame(frame, Some(slice));
    }

    /// What a request it makes now carries, for the delivery of its answer.
    pub(crate) fn slice_now(&self) -> Slice {
        Slice {
            chain: super::chain::of(self),
            origin: self.slice.as_ref().and_then(|slice| slice.origin),
        }
    }

    fn queue_frame(&mut self, frame: &ToGuest, carried: Option<Slice>) {
        let early = matches!(frame, ToGuest::Init(_) | ToGuest::Reply { .. });
        let bytes = frame.encode().into_bytes();
        self.waiting_bytes = self.waiting_bytes.saturating_add(bytes.len());
        self.outbox.push_back(Waiting::Frame {
            early,
            bytes,
            carried,
        });
    }

    /// Queues a call that waits to be taken.
    pub(crate) fn queue_call(&mut self, ticket: Ticket, call: Undelivered) {
        self.waiting_bytes = self.waiting_bytes.saturating_add(call.input.len());
        self.undelivered.insert(ticket, call);
        self.outbox.push_back(Waiting::Call(ticket));
    }

    /// Queues the event of its timer `name`, which fired, unless one waits already: a timer
    /// has at most one event waiting, so a pause or a throttle brings no burst.
    pub(crate) fn queue_timer(&mut self, name: Name) {
        let waiting = self
            .outbox
            .iter()
            .any(|w| matches!(w, Waiting::Timer(n) if *n == name));
        if waiting {
            return;
        }
        self.waiting_bytes = self.waiting_bytes.saturating_add(name.as_str().len());
        self.outbox.push_back(Waiting::Timer(name));
    }

    /// Takes the call `ticket` out of the waiting ones.
    pub(crate) fn take_call(&mut self, ticket: Ticket) -> Option<Undelivered> {
        let call = self.undelivered.remove(&ticket)?;
        self.waiting_bytes = self.waiting_bytes.saturating_sub(call.input.len());
        Some(call)
    }

    /// Takes the frame at `position` of the outbox.
    pub(crate) fn take(&mut self, position: usize) -> Option<Waiting> {
        let waiting = self.outbox.remove(position)?;
        let bytes = match &waiting {
            Waiting::Frame { bytes, .. } => bytes.len(),
            Waiting::Timer(name) => name.as_str().len(),
            Waiting::Call(_) => 0,
        };
        self.waiting_bytes = self.waiting_bytes.saturating_sub(bytes);
        Some(waiting)
    }

    /// The call `ticket` taken, delivered, the caller no longer waiting: it stays in the
    /// chain. `None` when it was never delivered (it is withdrawn and will never be), or the
    /// id it was delivered with, for a `cancel`.
    pub(crate) fn abandon(&mut self, ticket: Ticket) -> Option<CallId> {
        if self.take_call(ticket).is_some() {
            self.outbox
                .retain(|waiting| !matches!(waiting, Waiting::Call(t) if *t == ticket));
            return None;
        }
        let call = self
            .serving
            .iter()
            .find(|(_, inbound)| inbound.ticket == ticket)
            .map(|(call, _)| *call)?;
        let inbound = self.serving.remove(&call)?;
        if self.orphans.len() >= ORPHANS {
            self.sticky.extend(inbound.chain);
        } else {
            let orphan = Orphan {
                chain: inbound.chain,
                deadline: inbound.deadline,
            };
            self.orphans.insert(call, orphan);
        }
        Some(call)
    }

    /// Whether a frame it may take before it started (its `init`, a reply) waits for it: the
    /// host owes it something, so its start cannot be late.
    pub(crate) fn owed(&self) -> bool {
        self.outbox
            .iter()
            .any(|waiting| matches!(waiting, Waiting::Frame { early: true, .. }))
    }

    /// How many calls it is working on or has waiting: what makes it busy.
    pub(crate) fn load(&self) -> usize {
        self.serving.len() + self.undelivered.len()
    }

    /// Whether it has work at `now`: a frame waiting (a timer's event aside), a call to
    /// answer, a call whose caller stopped waiting until that call's deadline, or a request
    /// waiting for an answer. Its own timers never keep it alive: it is suspended without
    /// other work and started again when one fires.
    pub(crate) fn busy(&self, now: Monotonic) -> bool {
        self.outbox
            .iter()
            .any(|waiting| !matches!(waiting, Waiting::Timer(_)))
            || !self.requests.is_empty()
            || !self.serving.is_empty()
            || self.orphans.values().any(|orphan| now < orphan.deadline)
            || !self.undelivered.is_empty()
    }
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
