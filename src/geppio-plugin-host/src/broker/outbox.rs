//! What the host sends an instance: the frames waiting in its outbox, taken one at a time by
//! the runtime, then the events queued for it.

use geppio_fs::Disk;
use geppio_plugin_api::protocol::{Event, ToGuest};

use super::Broker;
use super::chain::Chain;
use super::instance::{InstanceId, Waiting};
use crate::time::Time;

impl<D: Disk> Broker<D> {
    /// The next frame for `instance`, encoded, or `None` when nothing waits. Before the
    /// instance started, only its `init` and replies are taken; then calls (each given its id
    /// as it is taken) and cancels in order, then the events queued for it, each authorized
    /// as it is taken. Taking an endpoint event opens its delivery, which
    /// [`Broker::turn_ended`] closes: the requests the instance makes meanwhile carry the
    /// event's chain.
    pub fn next_frame(&mut self, instance: InstanceId, now: Time) -> Option<Vec<u8>> {
        loop {
            let current = self.instances.get_mut(&instance)?;
            current.event = None;
            let started = current.channel.started();
            let position = current.outbox.iter().position(|waiting| {
                started
                    || matches!(waiting, Waiting::Frame(frame)
                        if matches!(**frame, ToGuest::Init(_) | ToGuest::Reply { .. }))
            });
            let Some(position) = position else {
                break;
            };
            match current.outbox.remove(position)? {
                Waiting::Frame(frame) => return Some(frame.encode().into_bytes()),
                Waiting::Call(ticket) => {
                    if let Some(frame) = self.deliver_call(instance, ticket) {
                        return Some(frame.encode().into_bytes());
                    }
                }
            }
        }
        if !self.instances.get(&instance)?.channel.started() {
            return None;
        }
        let (event, chain) = self.next_event(instance, now)?;
        let current = self.instances.get_mut(&instance)?;
        current.event = Some(chain);
        Some(ToGuest::Event(event).encode().into_bytes())
    }

    /// The delivery `instance` was handling ended: its requests no longer carry its chain.
    pub fn turn_ended(&mut self, instance: InstanceId) {
        if let Some(current) = self.instances.get_mut(&instance) {
            current.event = None;
        }
    }

    /// The next event for `instance`'s installation that it may still receive.
    fn next_event(&mut self, instance: InstanceId, now: Time) -> Option<(Event, Chain)> {
        let consumer = self.instances.get(&instance)?.installation.clone();
        for route in self.events.routes(consumer.id()) {
            if !self.deliver_to(&consumer, &route.provider, &route.key, now) {
                self.events.end(&route);
                continue;
            }
            let Some((queued, dropped)) = self.events.take(&route) else {
                continue;
            };
            let event = Event::Endpoint {
                provider: route.provider.plugin().clone(),
                name: route.key.name.clone(),
                version: route.key.version,
                payload: queued.payload,
                dropped,
            };
            return Some((event, queued.chain));
        }
        None
    }
}
