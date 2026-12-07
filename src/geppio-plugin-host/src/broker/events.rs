//! Endpoint events (the plugin API's design, §5.2 and §6.8): a provider emits one of its own
//! events; each installed plugin that consumes that endpoint and may receive it now (its own
//! edge, decided as at every dispatch) gets it queued, at most [`QUEUE`] per consumer and
//! endpoint, the oldest dropped and counted in the next event's `dropped`. The provider is
//! answered `null` whoever receives it, and learns nothing of who did or of a drop. An event
//! is decided again when it is delivered: a consumer whose edge no longer counts loses its
//! queue for that endpoint (its subscription ends).

use std::collections::{BTreeMap, VecDeque};

use geppio_plugin_api::{EndpointKey, Json, limits};

use super::chain::Chain;
use crate::identity::{Installation, InstallationId};

/// The most events queued per consumer and endpoint.
pub const QUEUE: usize = 16;

/// Where an event goes: a consumer, from a provider's endpoint.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Route {
    pub(crate) consumer: InstallationId,
    pub(crate) provider: Installation,
    pub(crate) key: EndpointKey,
}

/// An event waiting for its consumer: the payload and the chain its delivery carries (the
/// provider and the provider's chain when it emitted).
#[derive(Clone, Debug)]
pub(crate) struct Queued {
    pub(crate) payload: Json,
    pub(crate) chain: Chain,
}

#[derive(Debug, Default)]
struct Queue {
    items: VecDeque<Queued>,
    dropped: u64,
}

/// Every consumer's queued events.
#[derive(Debug, Default)]
pub(crate) struct Events {
    queues: BTreeMap<Route, Queue>,
}

impl Events {
    /// Queues an event on `route`, dropping the oldest beyond [`QUEUE`].
    pub(crate) fn push(&mut self, route: Route, queued: Queued) {
        let queue = self.queues.entry(route).or_default();
        if queue.items.len() >= QUEUE {
            queue.items.pop_front();
            queue.dropped = queue.dropped.saturating_add(1).min(limits::DROPPED_MAX);
        }
        queue.items.push_back(queued);
    }

    /// The routes with events waiting for `consumer`.
    pub(crate) fn routes(&self, consumer: InstallationId) -> Vec<Route> {
        self.queues
            .iter()
            .filter(|(route, queue)| route.consumer == consumer && !queue.items.is_empty())
            .map(|(route, _)| route.clone())
            .collect()
    }

    /// The next event on `route`, with how many were dropped before it.
    pub(crate) fn take(&mut self, route: &Route) -> Option<(Queued, u64)> {
        let queue = self.queues.get_mut(route)?;
        let queued = queue.items.pop_front()?;
        let dropped = std::mem::take(&mut queue.dropped);
        Some((queued, dropped))
    }

    /// Ends `route`'s subscription: its waiting events are discarded.
    pub(crate) fn end(&mut self, route: &Route) {
        self.queues.remove(route);
    }

    /// Every route, for a check of every subscription.
    pub(crate) fn all(&self) -> Vec<Route> {
        self.queues.keys().cloned().collect()
    }

    /// Discards everything for or from `installation`.
    pub(crate) fn forget(&mut self, installation: InstallationId) {
        self.queues.retain(|route, _| {
            route.consumer != installation && route.provider.id() != installation
        });
    }
}
