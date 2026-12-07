//! What the runtime's driver ([`PluginHost`](crate::PluginHost)) asks of the broker: the
//! instances to run, what each starts from, and each turn's outcome. Crate-private: a runtime
//! never reaches it.

use geppio_fs::Disk;

use super::instance::InstanceId;
use super::{Broker, Dispatched, EndCause};
use crate::runtime::{Breach, Launch, Turn, TurnEnd};
use crate::time::Time;

impl<D: Disk> Broker<D> {
    /// The instances that exist now.
    pub(crate) fn live(&self) -> Vec<InstanceId> {
        self.instances.keys().copied().collect()
    }

    /// Whether `instance` exists.
    pub(crate) fn is_live(&self, instance: InstanceId) -> bool {
        self.instances.contains_key(&instance)
    }

    /// What `instance` starts from in a runtime.
    pub(crate) fn launch(&self, instance: InstanceId) -> Option<Launch<'_>> {
        let current = self.instances.get(&instance)?;
        let plugin = self.registry.get(current.installation.id())?;
        Some(Launch {
            manifest: &plugin.manifest,
            code: &plugin.code,
            budgets: current.budgets,
        })
    }

    /// The runtime could not start `instance`, or failed while running it: it ends, a failure.
    pub(crate) fn start_failed(&mut self, instance: InstanceId, breach: Breach, now: Time) {
        self.end(instance, EndCause::Breach(breach), now);
    }

    /// One turn of `instance` at `now`: a flood ends it, a failure, with none of its frames
    /// read; otherwise its frames are dispatched in order, as that instance's (the log lines
    /// the turn dropped counted in its log), then its end: the computation counted toward the
    /// time share, or a breach ending it. A refused request is never a failure. Whether the
    /// instance still exists.
    pub(crate) fn turn(&mut self, instance: InstanceId, turn: Turn, now: Time) -> bool {
        let (frames, end) = turn.into_parts();
        if frames.flooded() {
            self.end(instance, EndCause::Flood, now);
            return false;
        }
        let Some(current) = self.instances.get(&instance) else {
            return false;
        };
        if frames.dropped_logs() > 0 {
            let owner = current.installation.clone();
            self.logs.dropped_more(&owner, frames.dropped_logs());
        }
        for bytes in frames.iter() {
            if !matches!(self.dispatch(instance, bytes, now), Ok(Dispatched::Read)) {
                return false;
            }
        }
        match end {
            TurnEnd::Settled { used_ms } => {
                let Some(current) = self.instances.get_mut(&instance) else {
                    return false;
                };
                current.account(used_ms, now);
                true
            }
            TurnEnd::Breach(breach) => {
                self.end(instance, EndCause::Breach(breach), now);
                false
            }
        }
    }
}
