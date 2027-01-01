//! What the host sends an instance: what waits in its outbox ([`Outbox`](super::waiting::Outbox),
//! which says the order), taken one at a time by the runtime's driver, then the events queued for
//! it, those of each endpoint it consumes in turn. A call, a timer's event, what happened in a
//! surface, that its projects changed and an endpoint event are each authorized again as they are
//! taken.
//!
//! **A frame's slice** (a call's caller and the caller's chain, an endpoint event's provider and
//! the provider's chain, or for a reply, the chain of the request it answers) opens when the
//! frame is taken and closes only when the next frame is taken for that instance: whatever the
//! instance sends in between, in that turn, carries it, whether or not it already answered the
//! call, whatever order the code that drives the runtime calls things in; but for a request that
//! names another delivery, in which it was made (`made_in.rs`).
//!
//! What idle counts from moves with every frame taken except those about the instance's own
//! timers (a timer's event, and the answers to requests made while handling one).

use geppio_fs::Disk;
use geppio_plugin_api::Capability;
use geppio_plugin_api::protocol::{Call, Event, ReplyError, ToGuest};

use super::chain::Chain;
use super::encoded;
use super::instance::{Handling, InstanceId, START_MS, Ticket};
use super::waiting::Waiting;
use super::{Broker, EndCause};
use crate::time::Now;

impl<D: Disk> Broker<D> {
    /// The next frame for `instance`, encoded, or `None` when nothing waits or its deliveries
    /// wait ([`Broker::throttled`]); the driver asks for it only when no turn left something
    /// ([`Broker::next_turn`]). Until it may begin something
    /// ([`Instance::may_begin`](super::instance::Instance::may_begin)), only its `init`, its
    /// answers and each `cancel` are taken; then what waits in its outbox (a call is given its id
    /// as it is taken), then the events queued for it, each authorized as it is taken.
    pub(crate) fn next_frame(&mut self, instance: InstanceId, now: Now) -> Option<Vec<u8>> {
        if self.throttled(instance, now) {
            return None;
        }
        loop {
            let current = self.instances.get_mut(&instance)?;
            (current.trees, current.texts) = (0, 0);
            let (started, begins) = (current.channel.started(), current.may_begin());
            let Some(item) = current.outbox.take_next(begins) else {
                break;
            };
            let installation = current.installation.id();
            let (bytes, carried) = match item {
                Waiting::Init(bytes) | Waiting::Cancel(bytes) => (bytes, None),
                Waiting::Answer { bytes, carried, .. } => (bytes, Some(carried)),
                Waiting::Call { ticket, .. } => {
                    if let Some(frame) = self.deliver_call(instance, ticket, now) {
                        return Some(frame.encode().into_bytes());
                    }
                    continue;
                }
                // Authorized again as it is taken: a timer the policy now refuses is dropped.
                Waiting::Timer(name, _) => {
                    if self
                        .permit_for(installation, Capability::Timer, now)
                        .is_ok()
                    {
                        if let Some(current) = self.instances.get_mut(&instance) {
                            current.begin(Chain::new(), Handling::Timer, None);
                        }
                        return Some(ToGuest::Event(Event::Timer { name }).encode().into_bytes());
                    }
                    continue;
                }
                Waiting::Happened(happened) => {
                    if let Some(frame) = self.deliver_happened(instance, *happened, now) {
                        return Some(frame.encode().into_bytes());
                    }
                    continue;
                }
                Waiting::Projects => {
                    if let Some(frame) = self.deliver_projects(instance, now) {
                        return Some(frame.encode().into_bytes());
                    }
                    continue;
                }
            };
            let timer = carried
                .as_ref()
                .is_some_and(|slice| slice.origin == Some(Handling::Timer));
            if !timer {
                current.active = now.monotonic;
            }
            // Before it started, its start deadline counts from each frame it takes.
            if !started {
                current.start_by = current.start_by.max(now.monotonic.after(START_MS));
            }
            current.slice = carried;
            return Some(bytes);
        }
        if !self.instances.get(&instance)?.may_begin() {
            return None;
        }
        let (event, chain, provider) = self.next_event(instance, now)?;
        let current = self.instances.get_mut(&instance)?;
        current.begin(chain, Handling::Event { provider }, None);
        current.active = now.monotonic;
        Some(ToGuest::Event(event).encode().into_bytes())
    }

    /// Whether `instance` has a turn it could take now, its time share and its pace aside: for what
    /// its last one left, for a frame waiting in its outbox it may take, or, when it may begin
    /// something, for an event queued for it. A waiting item the broker drops as it is taken (a
    /// timer the policy now refuses, an act on a node that is gone, a change of projects it may no
    /// longer read) counts, once.
    pub(crate) fn has_work(&self, instance: InstanceId) -> bool {
        let Some(current) = self.instances.get(&instance) else {
            return false;
        };
        let begins = current.may_begin();
        current.unfinished
            || current.outbox.has_next(begins)
            || (begins && self.events.waiting(current.installation.id()))
    }

    /// `instance` takes the call `ticket`: its channel gives it an id now. `None` when the
    /// call was withdrawn, or the channel has no id left (the instance then ends).
    fn deliver_call(&mut self, instance: InstanceId, ticket: Ticket, now: Now) -> Option<ToGuest> {
        let current = self.instances.get_mut(&instance)?;
        let (_, undelivered) = current.undelivered.remove(&ticket)?;
        let inbound = undelivered.inbound;
        // The input was written by the host itself: it always reads back.
        let Some(input) = encoded::json(&undelivered.input) else {
            let unavailable = Err(ReplyError::Unavailable);
            self.answer(inbound.caller, inbound.request, inbound.ticket, unavailable);
            return None;
        };
        let Some(id) = current.channel.next_call_id() else {
            let unavailable = Err(ReplyError::Unavailable);
            self.answer(inbound.caller, inbound.request, inbound.ticket, unavailable);
            self.end(instance, EndCause::Exhausted, now);
            return None;
        };
        let kind = inbound.kind;
        let caller = inbound.from;
        current.begin(inbound.chain.clone(), Handling::Call { caller }, None);
        current.active = now.monotonic;
        current.serving.insert(id, inbound);
        Some(ToGuest::Call(Call {
            id,
            kind,
            name: undelivered.name,
            version: undelivered.version,
            caller: undelivered.caller,
            input,
        }))
    }

    /// The next event for `instance`'s installation that it may still receive, authorized as
    /// it is taken; a route it may no longer receive ends.
    fn next_event(
        &mut self,
        instance: InstanceId,
        now: Now,
    ) -> Option<(Event, Chain, crate::identity::InstallationId)> {
        let consumer = self.instances.get(&instance)?.installation.clone();
        for route in self.events.routes(consumer.id()) {
            if !self.deliver_to(&consumer, &route.provider, &route.key, now) {
                self.events.end(&route);
                continue;
            }
            let Some((queued, dropped)) = self.events.take(&route) else {
                continue;
            };
            let Some(payload) = encoded::json(&queued.payload) else {
                continue;
            };
            let event = Event::Endpoint {
                provider: route.provider.plugin().clone(),
                name: route.key.name.clone(),
                version: route.key.version,
                payload,
                dropped,
            };
            return Some((event, queued.chain, route.provider.id()));
        }
        None
    }
}
