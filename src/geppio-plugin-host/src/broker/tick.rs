//! The host's tick ([`Broker::tick`]), driven by the caller's clock: what the plugins may see of
//! the projects, when it changed, calls past their
//! deadline, grants unused past their span, what the interface did not open in time and the surfaces
//! that only a grant for once allowed, instances that did not start in time, idle instances, timers
//! due (after the idle ones were suspended, so a timer starts a new instance; those of a plugin that
//! rests after a slow machine ended it stay due), plugins with a
//! surface in view and no instance, the emits since the last tick, what the plugins' data store
//! keeps waiting, and a save of the grants when they changed or, with a growing delay, when a
//! queued save failed in a way that may pass.

use geppio_fs::Disk;
use geppio_plugin_api::Capability;
use geppio_plugin_api::protocol::StartReason;

use super::Broker;
use super::EndCause;
use super::host::Saved;
use super::instance::{Instance, InstanceId};
use super::registry::Run;
use crate::grant::{Ended, Subject};
use crate::identity::InstallationId;
use crate::time::{Monotonic, Now, SECOND};

/// How long an instance with no pending work lives before it is suspended, unless it may stay
/// alive.
pub const IDLE_MS: u64 = 30 * SECOND;

/// The share of bytes of one installation, for what waits in its instance's outbox and in its
/// event queues, and for the inputs of the calls it took and has not answered. What another
/// plugin sent counts what it weighs in the instance
/// ([`Json::weight`](geppio_plugin_api::Json::weight)), and what the host sends of its own, the
/// answers to the instance's requests with it, its text; what waits in the outbox counts
/// [`ITEM_BYTES`](super::ITEM_BYTES) each beside. A call that would pass the share is answered
/// `unavailable` and an event is dropped and counted. While more than this waits, the instance's
/// own new requests are refused `budgetExceeded`/`messageSize` (never a failure); the inputs its
/// handlers hold are not in the way of what the handlers ask. What the person did in its surfaces
/// waits in a share of its own ([`ACTS_BYTES`](super::ACTS_BYTES)). One caller toward one provider
/// ([`CALLER_BYTES`](super::CALLER_BYTES)) and one provider's events
/// ([`PROVIDER_BYTES`](super::PROVIDER_BYTES)) each take at most a quarter of it.
///
/// What was asked within the share is still answered past it: at most 13.6 MB can wait, the
/// share, the last answer it allowed and those of the calls in flight, each of the largest,
/// refusals up to [`OWED_ANSWERS`], and what the person did; a test adds it up.
pub const QUEUED_BYTES: usize = 4 * 1_048_576;

/// The most answers to its own requests that may wait for an instance, refusals included: a
/// request that leaves more of them waiting ends it, a failure ([`EndCause::Owed`]). It takes
/// one frame for each turn and may ask [`MAX_TURN_FRAMES`](crate::runtime::MAX_TURN_FRAMES)
/// times in it, so without an end what it is owed could grow for as long as it runs. The number
/// is one turn's worth, many times what the shipped prelude lets a plugin wait for at once
/// (`ASKED` and `CALLED` in the engine module's `prelude.js`).
///
/// What else waits for an instance is no answer and never ends it, and what causes it bounds
/// it: one `init`, the calls it may have at once ([`PROVIDER_CALLS`](super::PROVIDER_CALLS)), a
/// `cancel` for each of those it took, one event for each name of a timer, which only its
/// own requests set, refused while more than its share waits, and one word that its projects
/// changed.
pub const OWED_ANSWERS: usize = crate::runtime::MAX_TURN_FRAMES;

impl<D: Disk> Broker<D> {
    /// The host's tick at `now` (see the module documentation).
    pub fn tick(&mut self, now: Now) -> Saved {
        self.see_projects(now);
        self.timeouts(now);
        let ended = self.grants.expire(now.wall);
        if !ended.is_empty() {
            self.recheck(now, &ended);
        }
        self.surfaces.expire(now.monotonic);
        // Any other change of what a plugin may have looked at them as it was made.
        if self.grants.take_spent() {
            self.recheck_surfaces(now);
        }
        self.unstarted(now);
        self.suspend_idle(now);
        self.fire_timers(now);
        self.wake_wanted(now);
        self.fan_out(now);
        self.storage.flush(now.monotonic);
        self.save(false, now)
    }

    /// What waits for `installation` counts (see [`QUEUED_BYTES`]).
    pub(super) fn queued_bytes(&self, installation: InstallationId) -> usize {
        let outbox = self
            .running(installation)
            .map_or(0, |instance| instance.outbox.bytes());
        outbox.saturating_add(self.events.bytes(installation))
    }

    /// What is left of the share of `installation` for what another plugin sends it (see
    /// [`QUEUED_BYTES`]).
    pub(super) fn room(&self, installation: InstallationId) -> usize {
        let taken = self.running(installation).map_or(0, Instance::taken_bytes);
        QUEUED_BYTES.saturating_sub(self.queued_bytes(installation).saturating_add(taken))
    }

    /// The instance `installation` runs.
    fn running(&self, installation: InstallationId) -> Option<&Instance> {
        let id = self.registry.get(installation)?.instance?;
        self.instances.get(&id)
    }

    /// The bytes of what the person did that waits for `installation`, whether or not an instance
    /// runs, for the tests (see [`ACTS_BYTES`](super::ACTS_BYTES)).
    #[cfg(test)]
    pub(super) fn acts_bytes(&self, installation: InstallationId) -> usize {
        let waits = self
            .running(installation)
            .map_or(0, |instance| instance.outbox.acts_bytes());
        let left = self.surfaces.left(installation).iter();
        waits
            + left
                .map(|act| super::waiting::cost(act.bytes()))
                .sum::<usize>()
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
    /// the policy refuses timers gets none), starting its instance when it runs none. One that the
    /// machine had no time for rests first: each start would make it busier, and a timer that
    /// repeats would start it again at once each time.
    fn fire_timers(&mut self, now: Now) {
        for installation in self.registry.ids() {
            let Some(plugin) = self.registry.get(installation) else {
                continue;
            };
            let rests = plugin
                .timers_rest_until()
                .is_some_and(|until| now.monotonic < until);
            if plugin.run != Run::Enabled || rests {
                continue;
            }
            let owner = plugin.installation.clone();
            for (name, wait) in self.timers.due(&owner, now.monotonic) {
                let fires = self
                    .permit_for(installation, Capability::Timer, now)
                    .is_ok();
                let instance = if fires {
                    self.activate(installation, StartReason::Demand, now)
                } else {
                    None
                };
                if let Some(current) = instance.and_then(|id| self.instances.get_mut(&id)) {
                    current.queue_timer(name.clone(), wait);
                }
                self.timers.fired(&owner, &name, now.monotonic);
            }
        }
    }

    /// From when on `instance` is suspended as idle, if nothing comes before: `None` while it may
    /// stay alive, a surface of its plugin is in view, or it has work other than calls whose callers
    /// stopped waiting, which keep it until their deadlines.
    pub(super) fn sleeps_at(&self, instance: &Instance) -> Option<Monotonic> {
        let of = instance.installation.id();
        let given_up = instance.orphans.values().map(|orphan| orphan.deadline);
        let last = given_up.max().unwrap_or(Monotonic::ORIGIN);
        let at = instance.active.after(IDLE_MS).max(last);
        let stays = instance.persistent
            || instance.busy(at)
            || self.events.waiting(of)
            || self.surfaces.shown(of).next().is_some();
        (!stays).then_some(at)
    }

    /// Suspends every instance with no pending work for [`IDLE_MS`] that may not stay alive.
    fn suspend_idle(&mut self, now: Now) {
        let due = |instance: &Instance| {
            self.sleeps_at(instance)
                .is_some_and(|at| at <= now.monotonic)
        };
        let idle: Vec<InstanceId> = self
            .instances
            .iter()
            .filter(|(_, instance)| due(instance))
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
