//! The activity log: per plugin installation, a bounded ring of what the host changed for it
//! and decided about it. Each entry holds a time, what it was about (a capability, an edge to
//! another plugin's endpoint, its own event, its advanced mode) and what happened (a grant
//! given, ended, waiting or confirmed, the mode turned on or off, recorded by the grant store
//! now; a request allowed, or denied with the reason, recorded by the broker's dispatch, which
//! is still being built). Never contents: no value, no key of its data, no text a plugin wrote; the names it
//! holds (capabilities, plugin ids, endpoint names) follow the contract's ASCII grammars.
//!
//! The log lives in memory for the host's run; it is not stored.

use std::collections::{BTreeMap, VecDeque};

use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_api::{Capability, EndpointKey, PluginRef};

use crate::grant::{EndReason, Lifetime};
use crate::identity::InstallationId;
use crate::time::Time;

/// The most entries one installation's log keeps; an older one is dropped and counted.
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
    /// Its advanced mode.
    AdvancedMode,
}

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A request was allowed.
    Allowed,
    /// A request was denied, and why.
    Denied(DenyReason),
    /// The person gave a grant, for that long.
    Given(Lifetime),
    /// A grant ended, and why.
    Ended(EndReason),
    /// An update changed the purpose the person saw: the grant waits for a confirmation and
    /// counts as not given until then.
    Waiting,
    /// The person confirmed a grant that waited.
    Confirmed,
    /// Advanced mode was turned on.
    On,
    /// Advanced mode was turned off.
    Off,
}

/// One entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// When.
    pub at: Time,
    /// About what.
    pub about: About,
    /// What happened.
    pub event: Event,
}

/// One installation's log: at most [`CAPACITY`] entries, the oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityLog {
    entries: VecDeque<Entry>,
    dropped: u64,
}

impl ActivityLog {
    /// The entries kept, the oldest first.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    /// How many entries were dropped to keep the ring within [`CAPACITY`].
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    fn push(&mut self, entry: Entry) {
        if self.entries.len() >= CAPACITY {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.entries.push_back(entry);
    }
}

/// The logs of every installation, by installation id.
#[derive(Clone, Debug, Default)]
pub struct Activity {
    logs: BTreeMap<InstallationId, ActivityLog>,
}

impl Activity {
    /// Adds an entry to `installation`'s log.
    pub(crate) fn record(&mut self, installation: InstallationId, entry: Entry) {
        self.logs.entry(installation).or_default().push(entry);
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

    fn entry(n: u64) -> Entry {
        Entry {
            at: Time::from_millis(n),
            about: About::Capability(Capability::Storage),
            event: Event::Allowed,
        }
    }

    #[test]
    fn the_ring_keeps_the_newest_entries_and_counts_the_dropped() {
        let id = InstallationId::from_bytes([1; 16]);
        let mut activity = Activity::default();
        for n in 0..CAPACITY as u64 {
            activity.record(id, entry(n));
        }
        let log = activity.log(id).unwrap();
        assert_eq!(log.entries().count(), CAPACITY);
        assert_eq!(log.dropped(), 0);
        activity.record(id, entry(CAPACITY as u64));
        activity.record(id, entry(CAPACITY as u64 + 1));
        let log = activity.log(id).unwrap();
        assert_eq!(log.entries().count(), CAPACITY, "at the limit and past it");
        assert_eq!(log.dropped(), 2);
        assert_eq!(log.entries().next().unwrap().at, Time::from_millis(2));
        let last = log.entries().last().unwrap();
        assert_eq!(last.at, Time::from_millis(CAPACITY as u64 + 1));
        let other = InstallationId::from_bytes([2; 16]);
        assert!(activity.log(other).is_none(), "one log per installation");
        activity.forget(id);
        assert!(activity.log(id).is_none());
    }
}
