//! Starting and ending instances (what the lifecycle needs now; starting on demand,
//! suspension, Pause and Disable come with the runtime).

use geppio_fs::Disk;
use geppio_plugin_api::Channel;
use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{Consumed, Init, ReplyError, StartReason, ToGuest};

use super::instance::{Instance, InstanceId};
use super::{Broker, ENDS_KEPT, EndCause, InstanceEnd};
use crate::error::HostError;
use crate::identity::InstallationId;
use crate::time::Time;

impl<D: Disk> Broker<D> {
    /// Creates an instance of the installed plugin `installation`, or answers its running one.
    /// Its first frame, `init`, waits in its outbox. Instance ids are never given twice.
    pub fn start(
        &mut self,
        installation: InstallationId,
        reason: StartReason,
        now: Time,
    ) -> Result<InstanceId, HostError> {
        let plugin = self.registry.get(installation).ok_or(HostError::Unknown)?;
        if let Some(running) = plugin.instance {
            return Ok(running);
        }
        let manifest = &plugin.manifest;
        let init = Init {
            api: manifest.level(),
            plugin: plugin.installation.plugin().clone(),
            reason,
            locale: self.locale,
            persistent: false,
            budgets: DEFAULTS,
            exposes: manifest
                .exposures()
                .iter()
                .map(|e| e.key().clone())
                .collect(),
            consumes: manifest
                .consumptions()
                .iter()
                .map(|c| Consumed {
                    provider: c.provider().clone(),
                    key: c.key().clone(),
                })
                .collect(),
        };
        let next = self
            .next_instance
            .checked_add(1)
            .ok_or(HostError::Exhausted)?;
        self.next_instance = next;
        let id = InstanceId(next);
        let channel = Channel::new(manifest.level());
        let instance = Instance::new(
            plugin.installation.clone(),
            channel,
            ToGuest::Init(init),
            now,
        );
        self.instances.insert(id, instance);
        if let Some(plugin) = self.registry.get_mut(installation) {
            plugin.instance = Some(id);
        }
        Ok(id)
    }

    /// Stops `instance` at once: its callers are answered `unavailable`, its own calls are
    /// cancelled at their providers.
    pub fn stop(&mut self, instance: InstanceId) -> Result<(), HostError> {
        if !self.instances.contains_key(&instance) {
            return Err(HostError::Unknown);
        }
        self.end(instance, EndCause::Stopped);
        Ok(())
    }

    /// Ends `instance` for `cause` (see [`Broker::stop`]).
    pub(super) fn end(&mut self, id: InstanceId, cause: EndCause) {
        let Some(instance) = self.instances.remove(&id) else {
            return;
        };
        let installation = instance.installation.id();
        if let Some(plugin) = self.registry.get_mut(installation)
            && plugin.instance == Some(id)
        {
            plugin.instance = None;
        }
        for outbound in instance.requests.values() {
            self.withdraw(outbound.provider, outbound.ticket);
        }
        let callers = instance.serving.values().chain(
            instance
                .undelivered
                .values()
                .map(|waiting| &waiting.inbound),
        );
        for inbound in callers {
            let unavailable = Err(ReplyError::Unavailable);
            self.answer(inbound.caller, inbound.request, inbound.ticket, unavailable);
        }
        let ends = self.ends.entry(installation).or_default();
        if ends.len() >= ENDS_KEPT {
            ends.pop_front();
        }
        ends.push_back(InstanceEnd {
            instance: id,
            installation,
            cause,
        });
    }
}
