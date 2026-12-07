//! A running instance of a plugin, as the broker holds it: the installation it was created
//! for (its only identity), the channel that reads its frames, the frames waiting for it, its
//! requests waiting for a provider, the calls it serves, the event delivery it is handling and
//! its rate bucket.
//!
//! **A call to an instance** waits in its outbox as a ticket and gets its id from the
//! instance's channel only when the instance takes it, so a provider numbers exactly the calls
//! it received and can answer no other. Once delivered, the call is in the instance's chain
//! until the instance itself answers it or ends, whatever happens on the caller's side: a call
//! the caller cancelled, that timed out, whose caller ended or lost its grant stays in the
//! chain (as one of at most [`ORPHANS`], then in a union kept for the instance's life), so a
//! caller cannot take itself out of the chain of a plugin still working for it.

use std::collections::{BTreeMap, VecDeque};

use geppio_plugin_api::protocol::{CallId, RequestId, ToGuest};
use geppio_plugin_api::{CallKind, Channel, EndpointKey, EndpointVersion, Json, Name, PluginRef};

use super::chain::Chain;
use super::rate::Bucket;
use crate::identity::Installation;
use crate::time::Time;

/// The most calls an instance keeps in its chain individually after their callers stopped
/// waiting; beyond, their chains join a union kept until the instance ends.
pub const ORPHANS: usize = 64;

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

/// A frame waiting for an instance: a frame of the host, or a call that gets its id when the
/// instance takes it.
#[derive(Clone, Debug)]
pub(crate) enum Waiting {
    Frame(Box<ToGuest>),
    Call(Ticket),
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
    /// When the caller is answered `timeout`.
    pub(crate) deadline: Time,
}

/// A call for this instance as a provider.
#[derive(Clone, Debug)]
pub(crate) struct Inbound {
    /// The call, as the broker follows it.
    pub(crate) ticket: Ticket,
    /// The caller's instance.
    pub(crate) caller: InstanceId,
    /// The request it answers, in the caller's channel.
    pub(crate) request: RequestId,
    /// A command (answered `null`) or a service.
    pub(crate) kind: CallKind,
    /// The caller and the caller's own chain: what a request made while serving this call
    /// carries.
    pub(crate) chain: Chain,
}

/// A call accepted for this instance and not taken yet: what its frame will hold.
#[derive(Clone, Debug)]
pub(crate) struct Undelivered {
    pub(crate) inbound: Inbound,
    pub(crate) name: Name,
    pub(crate) version: EndpointVersion,
    pub(crate) caller: PluginRef,
    pub(crate) input: Json,
}

/// An instance.
#[derive(Debug)]
pub(crate) struct Instance {
    pub(crate) installation: Installation,
    pub(crate) channel: Channel,
    /// Frames for the instance, in order; before it started, only its init and replies are
    /// taken.
    pub(crate) outbox: VecDeque<Waiting>,
    pub(crate) requests: BTreeMap<RequestId, Outbound>,
    /// Calls accepted for it and not taken yet.
    pub(crate) undelivered: BTreeMap<Ticket, Undelivered>,
    /// Calls it took and has not answered, its caller still waiting.
    pub(crate) serving: BTreeMap<CallId, Inbound>,
    /// Calls it took and has not answered, its caller no longer waiting: their chains.
    pub(crate) orphans: BTreeMap<CallId, Chain>,
    /// The chains of orphans beyond [`ORPHANS`], until the instance ends.
    pub(crate) sticky: Chain,
    /// While an endpoint event's delivery runs: its provider and the provider's chain.
    pub(crate) event: Option<Chain>,
    pub(crate) rate: Bucket,
}

impl Instance {
    /// A new instance of `installation`, its first frame waiting.
    pub(crate) fn new(
        installation: Installation,
        channel: Channel,
        first: ToGuest,
        now: Time,
    ) -> Instance {
        Instance {
            installation,
            channel,
            outbox: VecDeque::from([Waiting::Frame(Box::new(first))]),
            requests: BTreeMap::new(),
            undelivered: BTreeMap::new(),
            serving: BTreeMap::new(),
            orphans: BTreeMap::new(),
            sticky: Chain::new(),
            event: None,
            rate: Bucket::full(now),
        }
    }

    /// Queues a frame of the host.
    pub(crate) fn send(&mut self, frame: ToGuest) {
        self.outbox.push_back(Waiting::Frame(Box::new(frame)));
    }

    /// The call `ticket` taken, delivered, the caller no longer waiting: it stays in the
    /// chain. `None` when it was never delivered (it is withdrawn and will never be), or the
    /// id it was delivered with, for a `cancel`.
    pub(crate) fn abandon(&mut self, ticket: Ticket) -> Option<CallId> {
        if self.undelivered.remove(&ticket).is_some() {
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
            self.orphans.insert(call, inbound.chain);
        }
        Some(call)
    }

    /// How many calls it is working on or has waiting: what makes it busy.
    pub(crate) fn load(&self) -> usize {
        self.serving.len() + self.undelivered.len()
    }
}
