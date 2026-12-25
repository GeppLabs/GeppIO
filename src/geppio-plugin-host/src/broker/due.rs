//! When the host next has something to do ([`Broker::next_due`]): the thread that drives it
//! sleeps until then, or until a message or a failed write wakes it, so a host at rest costs
//! no wake-up at all.
//!
//! It reads and never changes. It covers everything the tick ([`Broker::tick`]) or a pump would
//! act on, line by line of `tick.rs`: whoever adds something there that waits for a time adds
//! its due time here, or a sleeping host is late for it. `tests/due_runs.rs` holds both halves: a
//! host driven only at its due times does what one ticked all the time does, and nothing is due
//! without something to do.
//!
//! What waits for the interface is not here: whoever embeds the host takes it after each pump
//! ([`Broker::interface_changes`]).

use geppio_fs::Disk;

use super::Broker;
use super::instance::InstanceId;
use super::registry::Run;
use crate::grant::{Grant, unused_span};
use crate::grants_file::GrantsFile;
use crate::time::{MINUTE, Monotonic, Now};

/// How long after one look at the grants' expiry a host with a running instance looks again,
/// in ms: expiry counts on the time of day, which the person may set, so no moment of the
/// monotonic clock stands for it. Grants last 30 and 90 days unused. What a plugin asks is
/// decided as it asks, so one that expired allows nothing asked from then on; but staying alive
/// while idle and a raised budget are decided as an instance starts, and one that runs keeps them
/// until the look, an hour later at most.
pub const EXPIRY_CHECK_MS: u64 = 60 * MINUTE;

/// When the host has something to do again if nothing reaches it before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Due {
    /// Now: a tick and a pump would act.
    Now,
    /// At this moment, not before.
    At(Monotonic),
    /// Only once something reaches it.
    Never,
}

impl Due {
    /// `at`, or now when it came already, or never without one.
    fn at(at: Option<Monotonic>, now: Now) -> Due {
        match at {
            None => Due::Never,
            Some(at) if at <= now.monotonic => Due::Now,
            Some(at) => Due::At(at),
        }
    }
}

impl<D: Disk> Broker<D> {
    /// When this broker has something to do, read at `now`, if nothing reaches it before (see
    /// the module documentation).
    pub(crate) fn next_due(&self, now: Now) -> Due {
        if self.events.has_emits() || self.grants.has_spent() {
            return Due::Now;
        }
        self.instances_due(now)
            .min(self.surfaces_due(now))
            .min(self.timers_due(now))
            .min(self.save_due(now))
            .min(Due::at(self.storage.next_due(now.monotonic), now))
    }

    /// The first thing a running instance waits for: a turn, the deadline of a call it made,
    /// its start deadline or its suspension; and, while one runs and a grant can expire, the
    /// look at that.
    fn instances_due(&self, now: Now) -> Due {
        let mut due = Due::Never;
        for (id, instance) in &self.instances {
            if self.has_work(*id) {
                due = due.min(self.turn_due(*id, now));
            }
            let calls = instance.requests.values().map(|call| call.deadline);
            due = due.min(Due::at(calls.min(), now));
            if !instance.channel.started() && !instance.owed() {
                due = due.min(Due::at(Some(instance.start_by), now));
            }
            due = due.min(Due::at(self.sleeps_at(instance), now));
        }
        let expires = |grant: &Grant| unused_span(grant.subject().tier()).is_some();
        if !self.instances.is_empty() && self.grants.grants().any(expires) {
            due = due.min(Due::At(now.monotonic.after(EXPIRY_CHECK_MS)));
        }
        due
    }

    /// When `instance`, which has work, may take a turn: now, or once enough of its
    /// installation's time share left the window.
    fn turn_due(&self, instance: InstanceId, now: Now) -> Due {
        if !self.throttled(instance, now) {
            return Due::Now;
        }
        let frees_at = self.instances.get(&instance).and_then(|current| {
            let plugin = self.registry.get(current.installation.id())?;
            let share_us = current.budgets.share_ms().saturating_mul(1_000);
            plugin.share.frees_at(share_us, now.monotonic)
        });
        Due::at(frees_at, now)
    }

    /// What the plugins' surfaces wait for: the end of an act of the person that a plugin
    /// answered, and the start of a plugin whose instance ended while one of them wants it.
    fn surfaces_due(&self, now: Now) -> Due {
        let held = self.surfaces.ids().into_iter();
        let wakes = held.filter_map(|installation| self.wakes_at(installation));
        Due::at(self.surfaces.next_due(), now).min(Due::at(wakes.min(), now))
    }

    /// The first timer of an enabled plugin.
    fn timers_due(&self, now: Now) -> Due {
        let timers = self
            .registry
            .all()
            .filter(|plugin| plugin.run == Run::Enabled)
            .filter_map(|plugin| self.timers.first(&plugin.installation));
        Due::at(timers.min(), now)
    }

    /// A save of the grants: now when they changed since the last one, and at its delay when a
    /// queued one failed in a way that may pass.
    fn save_due(&self, now: Now) -> Due {
        if self.unsaved() {
            return Due::Now;
        }
        if !self.file.as_ref().is_some_and(GrantsFile::needs_retry) {
            return Due::Never;
        }
        // Without a delay yet, the tick sees the failure and sets it.
        let next = self.backoff.next_at().unwrap_or(now.monotonic);
        Due::at(Some(next), now)
    }
}
