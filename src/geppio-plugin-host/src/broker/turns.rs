//! What the runtime's driver ([`PluginHost`](crate::PluginHost)) asks of the broker: the
//! instances to run, what each starts from, and the outcome of each start and turn with the
//! host's own measure of it. Crate-private: a runtime never reaches it.
//!
//! **The time a turn costs** is the larger of what the runtime reported and what the host
//! measured on the monotonic clock around it, in µs, never rounded up per turn (so many short
//! turns, which other plugins can cause, cost what they took); a start (compiling, setting up
//! the engine and the prelude) costs what the host measured. What the host takes to make the frame,
//! and then to read the turn's frames and act on them, costs its plugin too, whether or not the
//! turn ended it; it is no part of the delivery's own budget. All are charged to the installation's
//! time share
//! ([`SHARE_SECONDS`](super::SHARE_SECONDS)), so a new instance starts with what the ended ones
//! computed, and past the share its deliveries and its next start wait.
//!
//! **A time breach is a failure only when the plugin computed.** The deadline of a delivery is
//! real time, so a busy machine or a sleep can pass it while the plugin's code waited for the
//! processor. The host reads the thread's own processor time around each start and turn: a
//! time breach whose thread computed at least [`COMPUTED_PERCENT`] of the budget, or whose
//! processor time could not be read, is a breach (a failure); one whose thread computed less
//! ends the instance as slowness ([`EndCause::Slow`], not a failure). Either way the
//! instance is gone in the runtime and what it was handling is answered as for any end.
//!
//! So a plugin that computes less than half its budget in a delivery is never failed by the
//! machine, and one that loops computes its whole budget whatever the load, provided three
//! things hold: the thread's processor time can be read (on Windows; until another system's
//! port reads it, every time breach there counts as a failure), the plugins' thread keeps its
//! normal priority, and the runtime computes on the thread the host measures (the engine runs
//! code on the calling thread). Repeated slowness is not capped, and needs no cap: a plugin has
//! one instance at a time, each slow end costs it a whole budget of its time share and its next
//! start is charged too, so slowness can cost the host no more than the share allows.

use geppio_fs::Disk;

use super::instance::InstanceId;
use super::{Broker, Dispatched, EndCause};
use crate::identity::InstallationId;
use crate::runtime::{Breach, Launch, Turn, TurnEnd};
use crate::time::Now;

/// How much of its time budget a delivery's thread must have computed, in processor time, for
/// a time breach to count as a failure: half.
pub const COMPUTED_PERCENT: u64 = 50;

/// The host's measure of one start or turn: how long it took on the monotonic clock, and how
/// much processor time its thread used meanwhile, when the clock could tell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Measure {
    pub(crate) elapsed_us: u64,
    pub(crate) processor_us: Option<u64>,
}

impl Measure {
    /// What it costs the time share, in µs: what it took, at least `reported_us`.
    fn charge(self, reported_us: u64) -> u64 {
        reported_us.max(self.elapsed_us)
    }

    /// Whether a time breach it ended with is slowness: its thread computed less than
    /// [`COMPUTED_PERCENT`] of `budget_ms`.
    fn slow(self, budget_ms: u64) -> bool {
        let needed = budget_ms
            .saturating_mul(1_000)
            .saturating_mul(COMPUTED_PERCENT)
            / 100;
        self.processor_us.is_some_and(|used| used < needed)
    }
}

impl<D: Disk> Broker<D> {
    /// The instances that exist now.
    pub(crate) fn live(&self) -> Vec<InstanceId> {
        self.instances.keys().copied().collect()
    }

    /// The installation `instance` was created for.
    pub(crate) fn installation_of(&self, instance: InstanceId) -> Option<InstallationId> {
        self.instances
            .get(&instance)
            .map(|current| current.installation.id())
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

    /// Whether `instance`'s deliveries wait at `now`: its installation's turns and starts in
    /// the time share's window computed its share or more.
    pub(crate) fn throttled(&self, instance: InstanceId, now: Now) -> bool {
        let Some(current) = self.instances.get(&instance) else {
            return false;
        };
        let share_us = current.budgets.share_ms().saturating_mul(1_000);
        self.registry
            .get(current.installation.id())
            .is_some_and(|plugin| plugin.share.used(now.monotonic) >= share_us)
    }

    /// The computation `installation`'s instances used in the time share's window that ends at
    /// `now`, in µs: for the host's screens.
    pub fn computed_us(&self, installation: InstallationId, now: Now) -> u64 {
        self.registry
            .get(installation)
            .map_or(0, |plugin| plugin.share.used(now.monotonic))
    }

    /// Charges `used_us` to `instance`'s installation's time share at `now`.
    fn charge(&mut self, instance: InstanceId, used_us: u64, now: Now) {
        if let Some(installation) = self.installation_of(instance) {
            self.charge_installation(installation, used_us, now);
        }
    }

    /// Charges `used_us` to `installation`'s time share at `now`.
    pub(crate) fn charge_installation(
        &mut self,
        installation: InstallationId,
        used_us: u64,
        now: Now,
    ) {
        if let Some(plugin) = self.registry.get_mut(installation) {
            plugin.share.charge(used_us, now.monotonic);
        }
    }

    /// The runtime started `instance`, as the host measured.
    pub(crate) fn started(&mut self, instance: InstanceId, measure: Measure, now: Now) {
        self.charge(instance, measure.charge(0), now);
    }

    /// The runtime could not start `instance`, or failed while running it: it ends, a failure
    /// (slowness for a time breach its thread did not compute: see the module documentation).
    pub(crate) fn start_failed(
        &mut self,
        instance: InstanceId,
        breach: Breach,
        measure: Measure,
        now: Now,
    ) {
        self.charge(instance, measure.charge(0), now);
        let cause = self.breach_cause(instance, breach, measure);
        self.end(instance, cause, now);
    }

    /// How a breach of `instance` measured so ends it.
    fn breach_cause(&self, instance: InstanceId, breach: Breach, measure: Measure) -> EndCause {
        let budget_ms = self
            .instances
            .get(&instance)
            .map_or(0, |current| current.budgets.event_ms());
        if breach == Breach::Time && measure.slow(budget_ms) {
            EndCause::Slow
        } else {
            EndCause::Breach(breach)
        }
    }

    /// One turn of `instance` at `now`, as the host measured it: a flood ends it, a failure,
    /// with none of its frames read; otherwise its frames are dispatched in order, as that
    /// instance's (the log lines the turn dropped counted in its log), then its end: its cost
    /// charged to the time share, and a breach ending it. A refused request is no failure; one
    /// that leaves more owed to the instance than may wait ends it, and the rest of the turn is
    /// not read. Whether the instance still exists.
    pub(crate) fn turn(
        &mut self,
        instance: InstanceId,
        turn: Turn,
        measure: Measure,
        now: Now,
    ) -> bool {
        let (frames, end) = turn.into_parts();
        let reported = match end {
            TurnEnd::Settled { used_us } => used_us,
            TurnEnd::Breach(_) => 0,
        };
        self.charge(instance, measure.charge(reported), now);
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
            TurnEnd::Settled { .. } => self.instances.contains_key(&instance),
            TurnEnd::Breach(breach) => {
                let cause = self.breach_cause(instance, breach, measure);
                self.end(instance, cause, now);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_costs_the_larger_measure_never_rounded_up() {
        let measure = Measure {
            elapsed_us: 301,
            processor_us: None,
        };
        assert_eq!(measure.charge(0), 301, "what it took");
        assert_eq!(measure.charge(5_000), 5_000, "the runtime's, when larger");
        assert_eq!(Measure::default().charge(0), 0);
    }

    #[test]
    fn a_time_breach_is_slowness_only_when_its_thread_computed_less_than_half() {
        let computed = |us| Measure {
            elapsed_us: 2_100_000,
            processor_us: Some(us),
        };
        assert!(computed(999_999).slow(2_000));
        assert!(!computed(1_000_000).slow(2_000));
        assert!(!computed(2_000_000).slow(2_000));
        let unknown = Measure {
            elapsed_us: 2_100_000,
            processor_us: None,
        };
        assert!(!unknown.slow(2_000), "unread processor time is no excuse");
    }
}
