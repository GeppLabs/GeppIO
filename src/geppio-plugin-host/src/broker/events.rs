//! Endpoint events (the plugin API's design, §5.2 and §6.8). An emit is answered at once and
//! waits, as one encoded payload, for the host's event tick ([`PENDING_EMITS`] per provider,
//! the oldest dropped); the tick hands it to each installed plugin that consumes that endpoint
//! and may receive it then, sharing the one payload. So what an emitter's request costs does
//! not depend on how many plugins receive its events. Each consumer has at most [`QUEUE`]
//! events and [`ROUTE_BYTES`] waiting per provider and endpoint (the oldest dropped and counted
//! in the next one's `dropped`); a consumer is served its providers' events in turn. The
//! provider learns nothing of who received an event or of a drop.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use geppio_plugin_api::{EndpointKey, limits};

use super::chain::Chain;
use crate::identity::{Installation, InstallationId};

/// The most events waiting per consumer, provider and endpoint.
pub const QUEUE: usize = 16;
/// The most emits of one provider waiting for the event tick.
pub const PENDING_EMITS: usize = 64;
/// The most bytes of payloads waiting on one route (consumer, provider and endpoint): past it
/// the route drops its oldest, so one provider's events cannot fill what a consumer may have
/// waiting and make another provider's events drop.
pub const ROUTE_BYTES: usize = 1_048_576;

/// Where an event goes: a consumer, from a provider's endpoint.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Route {
    pub(crate) consumer: InstallationId,
    pub(crate) provider: Installation,
    pub(crate) key: EndpointKey,
}

/// An event's payload, encoded once and shared by every consumer, with the chain its
/// delivery carries (the provider and the provider's chain when it emitted).
#[derive(Clone, Debug)]
pub(crate) struct Queued {
    pub(crate) payload: Arc<str>,
    pub(crate) chain: Chain,
}

/// An emit waiting for the event tick.
#[derive(Clone, Debug)]
pub(crate) struct Emitted {
    pub(crate) provider: Installation,
    pub(crate) key: EndpointKey,
    pub(crate) queued: Queued,
}

#[derive(Debug, Default)]
struct Queue {
    items: VecDeque<Queued>,
    /// The bytes of the payloads of `items`.
    bytes: usize,
    dropped: u64,
}

/// Every consumer's queued events and the emits waiting for the tick.
#[derive(Debug, Default)]
pub(crate) struct Events {
    queues: BTreeMap<Route, Queue>,
    /// The bytes of the payloads waiting for each consumer.
    bytes: BTreeMap<InstallationId, usize>,
    /// The route each consumer was last served from.
    served: BTreeMap<InstallationId, Route>,
    emits: VecDeque<Emitted>,
}

impl Events {
    /// Keeps an emit for the next tick, dropping its provider's oldest beyond
    /// [`PENDING_EMITS`].
    pub(crate) fn emitted(&mut self, emitted: Emitted) {
        let provider = emitted.provider.id();
        let count = self
            .emits
            .iter()
            .filter(|e| e.provider.id() == provider)
            .count();
        if count >= PENDING_EMITS
            && let Some(oldest) = self.emits.iter().position(|e| e.provider.id() == provider)
        {
            self.emits.remove(oldest);
        }
        self.emits.push_back(emitted);
    }

    /// Takes every emit waiting for the tick.
    pub(crate) fn take_emits(&mut self) -> Vec<Emitted> {
        self.emits.drain(..).collect()
    }

    /// The bytes of the payloads waiting for `consumer`.
    pub(crate) fn bytes(&self, consumer: InstallationId) -> usize {
        self.bytes.get(&consumer).copied().unwrap_or(0)
    }

    /// Queues an event on `route`, dropping the route's oldest beyond [`QUEUE`] events or
    /// [`ROUTE_BYTES`]; or, when it does not fit the consumer's `room` bytes even then, drops
    /// it and counts it. Every drop is counted in the route's next delivery.
    pub(crate) fn push(&mut self, route: Route, queued: Queued, room: usize) {
        let consumer = route.consumer;
        let queue = self.queues.entry(route).or_default();
        let size = queued.payload.len();
        // The oldest the route gives up for this one, by its own bounds.
        let mut evict = 0;
        let mut freed = 0;
        while let Some(oldest) = queue.items.get(evict) {
            let left = queue.items.len().saturating_sub(evict);
            let kept = queue.bytes.saturating_sub(freed).saturating_add(size);
            if left < QUEUE && kept <= ROUTE_BYTES {
                break;
            }
            freed = freed.saturating_add(oldest.payload.len());
            evict = evict.saturating_add(1);
        }
        let count = |dropped: u64, n: usize| {
            dropped
                .saturating_add(u64::try_from(n).unwrap_or(u64::MAX))
                .min(limits::DROPPED_MAX)
        };
        if size > room.saturating_add(freed) || size > ROUTE_BYTES {
            queue.dropped = count(queue.dropped, 1);
            return;
        }
        queue.items.drain(..evict);
        queue.dropped = count(queue.dropped, evict);
        queue.bytes = queue.bytes.saturating_sub(freed).saturating_add(size);
        queue.items.push_back(queued);
        let bytes = self.bytes.entry(consumer).or_default();
        *bytes = bytes.saturating_sub(freed).saturating_add(size);
    }

    /// Whether events wait for `consumer`.
    pub(crate) fn waiting(&self, consumer: InstallationId) -> bool {
        self.queues
            .iter()
            .any(|(route, queue)| route.consumer == consumer && !queue.items.is_empty())
    }

    /// The routes with events waiting for `consumer`, starting after the one it was last
    /// served from, so its providers take turns.
    pub(crate) fn routes(&self, consumer: InstallationId) -> Vec<Route> {
        let mut routes: Vec<Route> = self
            .queues
            .iter()
            .filter(|(route, queue)| route.consumer == consumer && !queue.items.is_empty())
            .map(|(route, _)| route.clone())
            .collect();
        if let Some(last) = self.served.get(&consumer) {
            let next = routes.iter().position(|route| route > last).unwrap_or(0);
            routes.rotate_left(next);
        }
        routes
    }

    /// The next event on `route`, with how many were dropped before it.
    pub(crate) fn take(&mut self, route: &Route) -> Option<(Queued, u64)> {
        let queue = self.queues.get_mut(route)?;
        let queued = queue.items.pop_front()?;
        queue.bytes = queue.bytes.saturating_sub(queued.payload.len());
        let dropped = std::mem::take(&mut queue.dropped);
        if let Some(bytes) = self.bytes.get_mut(&route.consumer) {
            *bytes = bytes.saturating_sub(queued.payload.len());
        }
        self.served.insert(route.consumer, route.clone());
        Some((queued, dropped))
    }

    /// Ends `route`'s subscription: its waiting events are discarded.
    pub(crate) fn end(&mut self, route: &Route) {
        if let Some(queue) = self.queues.remove(route)
            && let Some(bytes) = self.bytes.get_mut(&route.consumer)
        {
            *bytes = bytes.saturating_sub(queue.bytes);
        }
    }

    /// Every route, for a check of every subscription.
    pub(crate) fn all(&self) -> Vec<Route> {
        self.queues.keys().cloned().collect()
    }

    /// Discards every event waiting for `consumer`.
    pub(crate) fn drop_for(&mut self, consumer: InstallationId) {
        for route in self.all() {
            if route.consumer == consumer {
                self.end(&route);
            }
        }
    }

    /// Discards everything for or from `installation`, its waiting emits included.
    pub(crate) fn forget(&mut self, installation: InstallationId) {
        for route in self.all() {
            if route.consumer == installation || route.provider.id() == installation {
                self.end(&route);
            }
        }
        self.bytes.remove(&installation);
        self.served.remove(&installation);
        self.emits.retain(|e| e.provider.id() != installation);
    }
}
