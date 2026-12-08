//! Own events emitted to their consumers (see `events.rs`): an emit is checked against the
//! provider's own declaration only, answered `null` whoever receives it, and handed at the
//! next event tick to each installed consumer that may receive it then. Delivering one to a
//! consumer is authorized when its instance takes it, as any effect is, so a consumer's grant
//! for once lets one event through; a consumer that may no longer receive loses its queue.
//! Under a policy that refuses edges, an emit succeeds and reaches nobody.

use std::sync::Arc;

use geppio_fs::Disk;
use geppio_plugin_api::protocol::{ReplyError, StartReason};
use geppio_plugin_api::{EndpointKey, Json};

use super::Broker;
use super::chain;
use super::events::{Emitted, Queued, Route};
use super::instance::InstanceId;
use super::registry::Run;
use super::tick::QUEUED_BYTES;
use crate::activity::About;
use crate::authority::{Need, Provider, Question, authorize, decide};
use crate::identity::Installation;
use crate::time::Now;

impl<D: Disk> Broker<D> {
    /// `endpoints.emit` from `instance`: checked against its own declaration, answered `null`
    /// at once, its payload encoded once and kept for the event tick ([`Broker::fan_out`]).
    /// Nothing here depends on how many plugins will receive it.
    pub(super) fn emit(
        &mut self,
        instance: InstanceId,
        key: EndpointKey,
        payload: Json,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let need = Need::Emit { key: key.clone() };
        let permit = self.gate(instance, need, About::Emit(key.clone()), now, |_| Ok(()))?;
        let provider = permit.caller().clone();
        let mut carried = self
            .instances
            .get(&instance)
            .map(chain::of)
            .unwrap_or_default();
        carried.insert(provider.clone());
        let queued = Queued {
            payload: Arc::from(payload.encode()),
            chain: carried,
        };
        self.events.emitted(Emitted {
            provider,
            key,
            queued,
        });
        Ok(Json::null())
    }

    /// The event tick: each emit since the last one goes to every installed, enabled plugin
    /// that consumes its endpoint and may receive it now, sharing its one payload (dropped
    /// and counted for a consumer without room, [`QUEUED_BYTES`]); a consumer that runs no
    /// instance starts one.
    pub(super) fn fan_out(&mut self, now: Now) {
        for emitted in self.events.take_emits() {
            let consumers: Vec<Installation> = self
                .registry
                .all()
                .filter(|plugin| {
                    plugin.installation != emitted.provider && plugin.run == Run::Enabled
                })
                .filter(|plugin| {
                    plugin
                        .manifest
                        .consumption(emitted.provider.plugin(), &emitted.key)
                        .is_some()
                })
                .map(|plugin| plugin.installation.clone())
                .collect();
            for consumer in consumers {
                self.worked();
                if !self.receives(&consumer, &emitted.provider, &emitted.key, now) {
                    continue;
                }
                let route = Route {
                    consumer: consumer.id(),
                    provider: emitted.provider.clone(),
                    key: emitted.key.clone(),
                };
                let room = QUEUED_BYTES.saturating_sub(self.queued_bytes(consumer.id()));
                self.worked();
                self.events.push(route, emitted.queued.clone(), room);
                if self.events.waiting(consumer.id()) {
                    self.activate(consumer.id(), StartReason::Demand, now);
                }
            }
        }
    }

    /// The question whether `consumer` may receive `key` of `provider`, both installed as
    /// they are named, answered by `answer`; `false` when either is not.
    fn edge_question<T>(
        &self,
        consumer: &Installation,
        provider: &Installation,
        key: &EndpointKey,
        answer: impl FnOnce(&Question<'_>) -> T,
    ) -> Option<T> {
        let plugin = self
            .registry
            .get(consumer.id())
            .filter(|p| p.installation == *consumer)?;
        let target = self
            .registry
            .get(provider.id())
            .filter(|t| t.installation == *provider)?;
        let need = Need::Edge {
            provider: provider.plugin().clone(),
            key: key.clone(),
        };
        let question = Question {
            caller: consumer,
            manifest: &plugin.manifest,
            need: &need,
            provider: Some(Provider {
                installation: &target.installation,
                manifest: &target.manifest,
            }),
        };
        Some(answer(&question))
    }

    /// Whether `consumer` may receive `key` of `provider` now (decided; nothing spent).
    pub(super) fn receives(
        &self,
        consumer: &Installation,
        provider: &Installation,
        key: &EndpointKey,
        now: Now,
    ) -> bool {
        self.worked();
        let conditions = self.conditions(now);
        self.edge_question(consumer, provider, key, |question| {
            decide(&self.grants, question, &conditions)
                .allowed()
                .is_some()
        })
        .unwrap_or(false)
    }

    /// Authorizes the delivery of one event of `key` of `provider` to `consumer`, spending
    /// the grant it rests on.
    pub(super) fn deliver_to(
        &mut self,
        consumer: &Installation,
        provider: &Installation,
        key: &EndpointKey,
        now: Now,
    ) -> bool {
        self.worked();
        let Some(plugin) = self
            .registry
            .get(consumer.id())
            .filter(|p| p.installation == *consumer)
        else {
            return false;
        };
        let Some(target) = self
            .registry
            .get(provider.id())
            .filter(|t| t.installation == *provider)
        else {
            return false;
        };
        let need = Need::Edge {
            provider: provider.plugin().clone(),
            key: key.clone(),
        };
        let question = Question {
            caller: consumer,
            manifest: &plugin.manifest,
            need: &need,
            provider: Some(Provider {
                installation: &target.installation,
                manifest: &target.manifest,
            }),
        };
        let conditions = crate::authority::Conditions {
            trust: self.trust,
            policy: &self.policy,
            now: now.wall,
        };
        authorize(&mut self.grants, &question, &conditions).is_ok()
    }

    /// Ends every subscription whose consumer may no longer receive its events.
    pub(super) fn recheck_subscriptions(&mut self, now: Now) {
        for route in self.events.all() {
            let keep = self
                .registry
                .get(route.consumer)
                .map(|plugin| plugin.installation.clone())
                .is_some_and(|consumer| self.receives(&consumer, &route.provider, &route.key, now));
            if !keep {
                self.events.end(&route);
            }
        }
    }
}
