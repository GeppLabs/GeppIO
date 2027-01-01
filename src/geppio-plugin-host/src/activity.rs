//! The activity log: per plugin installation, what the host changed for it and what it
//! decided about its requests, in two bounded rings kept apart, so a plugin that fills its
//! own ring of decisions (with refused calls, say) can never push its grant history out.
//!
//! - **Changes** ([`Change`]): a grant given, ended, waiting or confirmed, the advanced mode
//!   turned on or off; recorded by the grant store, one entry each.
//! - **Decisions** ([`Verdict`]): every request the broker dispatched, allowed or not, with
//!   why; identical decisions in a row are one entry with a count and the times of the first
//!   and the last.
//!
//! Each entry holds times, what it was about (a capability, an edge to another plugin's
//! endpoint, its own event, a program or a folder, its advanced mode, or a request refused before
//! its need was known) and what happened. Never contents: no value, no key of its data, no text a
//! plugin wrote; the names it holds (capabilities, plugin ids, endpoints, programs) follow the
//! contract's ASCII grammars.
//!
//! The log lives in memory for the host's run; it is not stored.

use std::collections::{BTreeMap, VecDeque};

use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_api::{Budget, Capability, EndpointKey, Name, PluginRef, ProgramName};

use crate::grant::{EndReason, Lifetime};
use crate::identity::InstallationId;
use crate::time::Time;

/// The most entries each ring of one installation's log keeps; an older one is dropped and
/// counted.
pub const CAPACITY: usize = 256;

/// What an entry is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    /// A capability.
    Capability(Capability),
    /// The edge to another plugin's endpoint: a call, an event received, the grant of that
    /// directed pair.
    Edge {
        /// The provider, by publisher and id.
        provider: PluginRef,
        /// The endpoint.
        key: EndpointKey,
    },
    /// One of its own events, emitted.
    Emit(EndpointKey),
    /// A program it asks for.
    Program(ProgramName),
    /// A folder it asks for.
    Folder(Name),
    /// Its advanced mode.
    AdvancedMode,
    /// A request refused before what it needs was known: its method or params invalid, or more
    /// waiting for its plugin than its share.
    Request,
}

/// A change the host made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The person gave a grant, for that long.
    Given(Lifetime),
    /// A grant ended, and why.
    Ended(EndReason),
    /// A grant waits for the person's confirmation and counts as not given until then.
    Waiting,
    /// The person confirmed a grant that waited.
    Confirmed,
    /// Advanced mode was turned on.
    On,
    /// Advanced mode was turned off.
    Off,
}

/// What the broker decided about a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Allowed.
    Allowed,
    /// Denied by effective authority, and why.
    Denied(DenyReason),
    /// Refused by a budget.
    Refused(Budget),
    /// Not a request the plugin's level understands.
    Invalid,
    /// The target was not available.
    Unavailable,
}

/// One change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeEntry {
    /// When.
    pub at: Time,
    /// About what.
    pub about: About,
    /// What changed.
    pub change: Change,
}

/// One decision, or several identical ones in a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionEntry {
    /// The first of them.
    pub first: Time,
    /// The last of them.
    pub last: Time,
    /// About what.
    pub about: About,
    /// What was decided.
    pub verdict: Verdict,
    /// How many, at least 1.
    pub count: u64,
}

/// A ring of at most [`CAPACITY`] entries, the oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ring<T> {
    entries: VecDeque<T>,
    dropped: u64,
}

impl<T> Default for Ring<T> {
    fn default() -> Ring<T> {
        Ring {
            entries: VecDeque::new(),
            dropped: 0,
        }
    }
}

impl<T> Ring<T> {
    fn push(&mut self, entry: T) {
        if self.entries.len() >= CAPACITY {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.entries.push_back(entry);
    }
}

/// One installation's log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityLog {
    changes: Ring<ChangeEntry>,
    decisions: Ring<DecisionEntry>,
}

impl ActivityLog {
    /// The changes kept, the oldest first.
    pub fn changes(&self) -> impl Iterator<Item = &ChangeEntry> {
        self.changes.entries.iter()
    }

    /// The decisions kept, the oldest first.
    pub fn decisions(&self) -> impl Iterator<Item = &DecisionEntry> {
        self.decisions.entries.iter()
    }

    /// How many changes were dropped to keep their ring within [`CAPACITY`].
    pub fn dropped_changes(&self) -> u64 {
        self.changes.dropped
    }

    /// How many decision entries were dropped to keep their ring within [`CAPACITY`].
    pub fn dropped_decisions(&self) -> u64 {
        self.decisions.dropped
    }

    fn decide(&mut self, at: Time, about: About, verdict: Verdict) {
        if let Some(last) = self.decisions.entries.back_mut()
            && last.about == about
            && last.verdict == verdict
        {
            last.last = at;
            last.count = last.count.saturating_add(1);
            return;
        }
        self.decisions.push(DecisionEntry {
            first: at,
            last: at,
            about,
            verdict,
            count: 1,
        });
    }
}

/// The logs of every installation, by installation id.
#[derive(Clone, Debug, Default)]
pub struct Activity {
    logs: BTreeMap<InstallationId, ActivityLog>,
}

impl Activity {
    /// Adds a change to `installation`'s log.
    pub(crate) fn change(&mut self, installation: InstallationId, entry: ChangeEntry) {
        self.logs
            .entry(installation)
            .or_default()
            .changes
            .push(entry);
    }

    /// Adds a decision to `installation`'s log, coalesced with the last one when identical.
    pub(crate) fn decision(
        &mut self,
        installation: InstallationId,
        at: Time,
        about: About,
        verdict: Verdict,
    ) {
        self.logs
            .entry(installation)
            .or_default()
            .decide(at, about, verdict);
    }

    /// `installation`'s log, if anything was recorded for it.
    pub fn log(&self, installation: InstallationId) -> Option<&ActivityLog> {
        self.logs.get(&installation)
    }

    /// Forgets `installation`'s log (the plugin was uninstalled).
    pub(crate) fn forget(&mut self, installation: InstallationId) {
        self.logs.remove(&installation);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(n: u64) -> ChangeEntry {
        ChangeEntry {
            at: Time::from_millis(n),
            about: About::Capability(Capability::BudgetMemory),
            change: Change::On,
        }
    }

    #[test]
    fn each_ring_keeps_its_newest_entries_and_counts_the_dropped() {
        let id = InstallationId::from_bytes([1; 16]);
        let mut activity = Activity::default();
        for n in 0..CAPACITY as u64 + 2 {
            activity.change(id, change(n));
        }
        let log = activity.log(id).unwrap();
        assert_eq!(log.changes().count(), CAPACITY, "past the limit");
        assert_eq!(log.dropped_changes(), 2);
        assert_eq!(log.changes().next().unwrap().at, Time::from_millis(2));
        let other = InstallationId::from_bytes([2; 16]);
        assert!(activity.log(other).is_none(), "one log per installation");
        activity.forget(id);
        assert!(activity.log(id).is_none());
    }

    #[test]
    fn identical_decisions_are_one_entry_and_never_push_changes_out() {
        let id = InstallationId::from_bytes([1; 16]);
        let mut activity = Activity::default();
        activity.change(id, change(0));
        let storage = About::Capability(Capability::Storage);
        for n in 1..=10_000u64 {
            activity.decision(id, Time::from_millis(n), storage.clone(), Verdict::Allowed);
        }
        let log = activity.log(id).unwrap();
        let entries: Vec<_> = log.decisions().cloned().collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].count, 10_000);
        assert_eq!(
            (entries[0].first, entries[0].last),
            (Time::from_millis(1), Time::from_millis(10_000))
        );
        // Alternating decisions fill the decisions' ring; the change stays.
        for n in 0..(2 * CAPACITY as u64) {
            let verdict = if n % 2 == 0 {
                Verdict::Allowed
            } else {
                Verdict::Refused(Budget::PendingCalls)
            };
            activity.decision(id, Time::from_millis(n), About::Request, verdict);
        }
        let log = activity.log(id).unwrap();
        assert_eq!(log.decisions().count(), CAPACITY);
        assert!(log.dropped_decisions() > 0);
        assert_eq!(log.changes().count(), 1, "the grant history is kept apart");
        assert_eq!(log.dropped_changes(), 0);
    }
}
