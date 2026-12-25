//! The host's tick ([`Broker::tick`]), driven by the caller's clock: calls past their
//! deadline, grants unused past their span, instances that did not start in time, idle
//! instances, timers due (after the idle ones were suspended, so a timer starts a new
//! instance), the emits since the last tick, what the plugins' data store keeps waiting, and a
//! save of the grants when they changed or, with a growing delay, when a queued save failed in
//! a way that may pass.

use geppio_fs::Disk;
use geppio_plugin_api::Capability;
use geppio_plugin_api::protocol::StartReason;

use super::Broker;
use super::EndCause;
use super::host::Saved;
use super::instance::InstanceId;
use super::registry::Run;
use crate::grant::{Ended, Subject};
use crate::time::{Now, SECOND};

/// How long an instance with no pending work lives before it is suspended, unless it may stay
/// alive.
pub const IDLE_MS: u64 = 30 * SECOND;

/// The share of bytes that may wait for one installation, in its instance's outbox (frames,
/// call inputs and replies, encoded) and its event queues together: a call that would pass it
/// is answered `unavailable`, an event is dropped and counted, and while more waits than this
/// the instance's own new requests are refused `budgetExceeded`/`messageSize` (never a failure).
/// What waits in the outbox counts [`ITEM_BYTES`](super::ITEM_BYTES) each beside its text. One
/// caller toward one provider ([`CALLER_BYTES`](super::CALLER_BYTES)) and one provider's events
/// ([`PROVIDER_BYTES`](super::PROVIDER_BYTES)) each take at most a quarter of it.
///
/// What was asked within the share is still answered past it: at most 13.3 MB can wait, the
/// share, the last answer it allowed and those of the calls in flight, each of the largest, and
/// refusals up to [`OWED_ANSWERS`]; a test adds it up.
pub const QUEUED_BYTES: usize = 4 * 1_048_576;

/// The most answers to its own requests that may wait for an instance, refusals included: a
/// request that leaves more of them waiting ends it, a failure ([`EndCause::Owed`]). It takes
/// one frame for each turn and may ask [`MAX_TURN_FRAMES`](crate::runtime::MAX_TURN_FRAMES)
/// times in it, so without an end what it is owed could grow for as long as it runs. The number
/// is one turn's worth, four times what the shipped prelude lets a plugin wait for at once
/// (`UNANSWERED` in the engine module's `prelude.js`, which says what may come beside it).
///
/// What else waits for an instance is no answer and never ends it, and what causes it bounds
/// it: one `init`, the calls it may have at once ([`PROVIDER_CALLS`](super::PROVIDER_CALLS)), a
/// `cancel` for each of those it took, and one event for each name of a timer, which only its
/// own requests set, refused while more than its share waits.
pub const OWED_ANSWERS: usize = crate::runtime::MAX_TURN_FRAMES;

impl<D: Disk> Broker<D> {
    /// The host's tick at `now` (see the module documentation).
    pub fn tick(&mut self, now: Now) -> Saved {
        self.timeouts(now);
        let ended = self.grants.expire(now.wall);
        if !ended.is_empty() {
            self.recheck(now, &ended);
        }
        self.unstarted(now);
        self.suspend_idle(now);
        self.fire_timers(now);
        self.fan_out(now);
        self.storage.flush(now.monotonic);
        self.save(false, now)
    }

    /// The bytes waiting for `installation` (see [`QUEUED_BYTES`]).
    pub(super) fn queued_bytes(&self, installation: crate::identity::InstallationId) -> usize {
        let outbox = self
            .registry
            .get(installation)
            .and_then(|plugin| plugin.instance)
            .and_then(|id| self.instances.get(&id))
            .map_or(0, |instance| instance.outbox.bytes());
        outbox.saturating_add(self.events.bytes(installation))
    }

    /// Ends every instance that has not sent `started` by its deadline
    /// ([`START_MS`](super::START_MS) from the last frame it took, later while it waits for an
    /// answer of its own). One for which a frame waits is never late: the host owes it that
    /// frame (its installation used its time share, the pump was serving others, or none came
    /// yet).
    fn unstarted(&mut self, now: Now) {
        let late: Vec<InstanceId> = self
            .instances
            .iter()
            .filter(|(_, instance)| {
                !instance.channel.started()
                    && !instance.owed()
                    && now.monotonic >= instance.start_by
            })
            .map(|(id, _)| *id)
            .collect();
        for id in late {
            self.end(id, EndCause::StartTimeout, now);
        }
    }

    /// Whether more waits for `instance`'s installation than [`QUEUED_BYTES`]: its new
    /// requests are refused until it took some.
    pub(super) fn over_queued(&self, instance: InstanceId) -> bool {
        self.instances
            .get(&instance)
            .is_some_and(|current| self.queued_bytes(current.installation.id()) > QUEUED_BYTES)
    }

    /// Whether more is owed to `instance` than may wait ([`OWED_ANSWERS`]).
    pub(super) fn over_owed(&self, instance: InstanceId) -> bool {
        self.instances
            .get(&instance)
            .is_some_and(|current| current.outbox.answers() > OWED_ANSWERS)
    }

    /// Fires every timer due at `now` of an enabled plugin, authorized as it fires (a plugin
    /// the policy refuses timers gets none), starting its instance when it runs none.
    fn fire_timers(&mut self, now: Now) {
        for installation in self.registry.ids() {
            let Some(plugin) = self.registry.get(installation) else {
                continue;
            };
            if plugin.run != Run::Enabled {
                continue;
            }
            let owner = plugin.installation.clone();
            for name in self.timers.due(&owner, now.monotonic) {
                let fires = self
                    .permit_for(installation, Capability::Timer, now)
                    .is_ok();
                let instance = if fires {
                    self.activate(installation, StartReason::Demand, now)
                } else {
                    None
                };
                if let Some(current) = instance.and_then(|id| self.instances.get_mut(&id)) {
                    current.queue_timer(name.clone());
                }
                self.timers.fired(&owner, &name, now.monotonic);
            }
        }
    }

    /// Suspends every instance with no pending work for [`IDLE_MS`] that may not stay alive.
    fn suspend_idle(&mut self, now: Now) {
        let idle: Vec<InstanceId> = self
            .instances
            .iter()
            .filter(|(_, instance)| {
                !instance.persistent
                    && !instance.busy(now.monotonic)
                    && !self.events.waiting(instance.installation.id())
                    && now.monotonic.since(instance.active) >= IDLE_MS
            })
            .map(|(id, _)| *id)
            .collect();
        for id in idle {
            self.end(id, EndCause::Idle, now);
        }
    }

    /// After a change that ended `ended`: an instance whose raised budgets or persistence
    /// rested on what ended, on advanced mode or on what the policy now refuses, ends, as an
    /// idle one would (its next instance starts with what it may have then).
    pub(super) fn recheck_budgets(&mut self, now: Now, ended: &[Ended]) {
        let defaults = geppio_plugin_api::budget::DEFAULTS;
        let mut narrowed = Vec::new();
        for (id, instance) in &self.instances {
            let holder = &instance.installation;
            let lost = |capability: Capability| {
                !self.policy.allows(capability)
                    || !self.grants.advanced(holder)
                    || ended.iter().any(|end| {
                        end.holder == *holder && end.subject == Subject::Capability(capability)
                    })
            };
            let persistent = instance.persistent && lost(Capability::BackgroundPersistent);
            let memory = instance.budgets.memory_mib() > defaults.memory_mib()
                && lost(Capability::BudgetMemory);
            let time =
                instance.budgets.event_ms() > defaults.event_ms() && lost(Capability::BudgetTime);
            if persistent || memory || time {
                narrowed.push(*id);
            }
        }
        for id in narrowed {
            self.end(id, EndCause::Narrowed, now);
        }
    }
}
