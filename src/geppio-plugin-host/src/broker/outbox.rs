//! What the host sends an instance: the frames waiting in its outbox (encoded), taken one at a
//! time by the runtime's driver, then the events queued for it, its providers in turn. A call,
//! a timer's event and an endpoint event are each authorized again as they are taken.
//!
//! **A frame's slice** (a call's caller and the caller's chain, an endpoint event's provider and
//! the provider's chain, or for a reply, the chain of the request it answers) opens when the
//! frame is taken and closes only when the next frame is taken for that instance: whatever the
//! instance sends in between, in that turn, carries it, whether or not it already answered the
//! call, whatever order the code that drives the runtime calls things in.
//!
//! What idle counts from moves with every frame taken except those about the instance's own
//! timers (a timer's event, and the answers to requests made while handling one).

use geppio_fs::Disk;
use geppio_plugin_api::Capability;
use geppio_plugin_api::protocol::{Call, Event, ReplyError, ToGuest};

use super::chain::Chain;
use super::encoded;
use super::instance::{Handling, InstanceId, START_MS, Slice, Ticket, Waiting};
use super::{Broker, EndCause};
use crate::time::Now;

impl<D: Disk> Broker<D> {
    /// The next frame for `instance`, encoded, or `None` when nothing waits or its deliveries
    /// wait for its time share. Before the instance started, only its `init` and replies are
    /// taken; then calls (each given its id as it is taken) and cancels in order, then the
    /// events queued for it, each authorized as it is taken.
    pub(crate) fn next_frame(&mut self, instance: InstanceId, now: Now) -> Option<Vec<u8>> {
        if self.throttled(instance, now) {
            return None;
        }
        loop {
            let current = self.instances.get_mut(&instance)?;
            let started = current.channel.started();
            let position = current.outbox.iter().position(|waiting| {
                started || matches!(waiting, Waiting::Frame { early: true, .. })
            });
            let Some(position) = position else {
                break;
            };
            let installation = current.installation.id();
            match current.take(position)? {
                Waiting::Frame { bytes, carried, .. } => {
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
                Waiting::Call(ticket) => {
                    if let Some(frame) = self.deliver_call(instance, ticket, now) {
                        return Some(frame.encode().into_bytes());
                    }
                }
                // Authorized again as it is taken: a timer the policy now refuses is dropped.
                Waiting::Timer(name) => {
                    if self
                        .permit_for(installation, Capability::Timer, now)
                        .is_ok()
                    {
                        if let Some(current) = self.instances.get_mut(&instance) {
                            current.slice = Some(Slice {
                                chain: Chain::new(),
                                origin: Some(Handling::Timer),
                            });
                        }
                        return Some(ToGuest::Event(Event::Timer { name }).encode().into_bytes());
                    }
                }
            }
        }
        if !self.instances.get(&instance)?.channel.started() {
            return None;
        }
        let (event, chain, provider) = self.next_event(instance, now)?;
        let current = self.instances.get_mut(&instance)?;
        current.slice = Some(Slice {
            chain,
            origin: Some(Handling::Event { provider }),
        });
        current.active = now.monotonic;
        Some(ToGuest::Event(event).encode().into_bytes())
    }

    /// Whether `instance` has a frame it could take now, its time share aside: a frame waiting
    /// in its outbox it may take (before it started, only its `init` and replies), or, once it
    /// started, an event queued for it. A waiting item the broker drops as it is taken (a timer
    /// the policy now refuses) counts, once.
    pub(crate) fn has_work(&self, instance: InstanceId) -> bool {
        let Some(current) = self.instances.get(&instance) else {
            return false;
        };
        let started = current.channel.started();
        current
            .outbox
            .iter()
            .any(|waiting| started || matches!(waiting, Waiting::Frame { early: true, .. }))
            || (started && self.events.waiting(current.installation.id()))
    }

    /// `instance` takes the call `ticket`: its channel gives it an id now. `None` when the
    /// call was withdrawn, or the channel has no id left (the instance then ends).
    fn deliver_call(&mut self, instance: InstanceId, ticket: Ticket, now: Now) -> Option<ToGuest> {
        let current = self.instances.get_mut(&instance)?;
        let undelivered = current.take_call(ticket)?;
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
        current.slice = Some(Slice {
            chain: inbound.chain.clone(),
            origin: Some(Handling::Call {
                caller: inbound.from,
            }),
        });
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
