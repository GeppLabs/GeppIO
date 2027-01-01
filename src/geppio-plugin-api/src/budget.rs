//! Budgets: what every instance runs within. A manifest declares only the raises, as scopes of
//! tier 3 capabilities; the host fixes everything else. Defaults are minimum guarantees: a
//! host may raise a default, never lower it within the major. Effective value =
//! max(default, granted), never above the cap.
//!
//! The limits of reading itself (a manifest's size and nesting, a frame's nesting and count of
//! values) are not budgets ([`limits`]); a manifest's size and nesting belong to the major
//! version.

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use crate::error::GrammarProblem;
use crate::limits;

/// A budget whose breach refuses one request (`budgetExceeded`), the ones a plugin can be told
/// about. The memory cap and the computation per turn end the instance instead, and the time
/// share and the pace of the requests only delay deliveries: they are limits of [`Budgets`], never
/// named in a reply. Not `#[non_exhaustive]`: the broker decides on every budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Budget {
    /// A frame or a plugin value too large.
    MessageSize,
    /// Own data: keys, bytes, the size of one value.
    Storage,
    /// Timers set at once.
    Timers,
    /// Requests not yet answered.
    PendingRequests,
    /// Calls to other plugins not yet answered.
    PendingCalls,
    /// What `ui.values` and `ui.append` hold for a plugin: the fields that have a value, and their
    /// bytes with the names of their sources and fields; and the whole texts that the pieces of one
    /// delivery make. One request too large is [`Budget::MessageSize`].
    UiValues,
    /// The latest trees of all of a plugin's surfaces, each as the request that brought it.
    UiTrees,
}

impl Budget {
    /// Every budget, in the order the declaration file lists them.
    pub const ALL: &[Budget] = &[
        Budget::MessageSize,
        Budget::Storage,
        Budget::Timers,
        Budget::PendingRequests,
        Budget::PendingCalls,
        Budget::UiValues,
        Budget::UiTrees,
    ];

    /// Its name in a reply.
    pub fn name(self) -> &'static str {
        match self {
            Budget::MessageSize => "messageSize",
            Budget::Storage => "storage",
            Budget::Timers => "timers",
            Budget::PendingRequests => "pendingRequests",
            Budget::PendingCalls => "pendingCalls",
            Budget::UiValues => "uiValues",
            Budget::UiTrees => "uiTrees",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        match self {
            Budget::UiValues | Budget::UiTrees => 1,
            _ => 0,
        }
    }

    /// The budget named `name`.
    pub fn parse(name: &str) -> Option<Budget> {
        Budget::ALL
            .iter()
            .copied()
            .find(|budget| budget.name() == name)
    }
}

/// The effective values of an instance's budgets, as `init` and `geppio.instance.budgets`
/// carry them: each from its default ([`DEFAULTS`]) to its cap ([`CAPS`]). Only
/// [`Budgets::new`] and [`DEFAULTS`] give one, so no value below a default or above a cap can
/// reach a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Budgets {
    memory_mib: u64,
    event_ms: u64,
    share_ms: u64,
    calls_per_second: u64,
    call_burst: u64,
    message_bytes: u64,
    value_bytes: u64,
    storage_bytes: u64,
    storage_keys: u64,
    timers: u64,
    timer_min_ms: u64,
    pending_requests: u64,
    pending_calls: u64,
    call_timeout_ms: u64,
}

/// The defaults: what every instance holds without a grant.
pub const DEFAULTS: Budgets = Budgets {
    memory_mib: 32,
    event_ms: 2_000,
    share_ms: 15_000,
    calls_per_second: 60,
    call_burst: 120,
    message_bytes: limits::FRAME_BYTES as u64,
    value_bytes: limits::VALUE_BYTES as u64,
    storage_bytes: limits::STORAGE_BYTES as u64,
    storage_keys: limits::STORAGE_KEYS as u64,
    timers: 16,
    timer_min_ms: *limits::TIMER_MS.start(),
    pending_requests: 64,
    pending_calls: 32,
    call_timeout_ms: *limits::CALL_TIMEOUT_MS.end(),
};

/// The most a grant can raise each budget to: memory by `budget.memory`, the
/// computation per turn by `budget.time`; every other budget is fixed (`budget.storage` is
/// reserved, the message size is not raisable).
pub const CAPS: Budgets = Budgets {
    memory_mib: *limits::MEMORY_MIB.end(),
    event_ms: *limits::EVENT_MS.end(),
    ..DEFAULTS
};

impl Budgets {
    /// The defaults with the raises a grant gives: `memory_mib` (`budget.memory`) and
    /// `event_ms` (`budget.time`). [`GrammarProblem::Range`] for a value below its default or
    /// above its cap.
    pub fn new(memory_mib: u64, event_ms: u64) -> Result<Budgets, GrammarProblem> {
        let budgets = Budgets {
            memory_mib,
            event_ms,
            ..DEFAULTS
        };
        if !budgets.bounded() {
            return Err(GrammarProblem::Range);
        }
        Ok(budgets)
    }

    /// Whether every member lies from its default to its cap.
    fn bounded(&self) -> bool {
        self.members()
            .zip(DEFAULTS.members())
            .zip(CAPS.members())
            .all(|(((_, value), (_, low)), (_, high))| (low..=high).contains(&value))
    }

    /// `memoryMiB`: the memory cap.
    pub fn memory_mib(&self) -> u64 {
        self.memory_mib
    }

    /// `eventMs`: the computation per delivery before the instance is interrupted, or per turn of
    /// one with very much to answer.
    pub fn event_ms(&self) -> u64 {
        self.event_ms
    }

    /// `shareMs`: the computation per 60 s window before deliveries wait.
    pub fn share_ms(&self) -> u64 {
        self.share_ms
    }

    /// `callsPerSecond`: how many of the requests past [`Budgets::call_burst`] are made up for in
    /// a second. Until they are, the plugin is handed nothing.
    pub fn calls_per_second(&self) -> u64 {
        self.calls_per_second
    }

    /// `callBurst`: how many requests it may make at once and wait for nothing.
    pub fn call_burst(&self) -> u64 {
        self.call_burst
    }

    /// `messageBytes`: the largest frame.
    pub fn message_bytes(&self) -> u64 {
        self.message_bytes
    }

    /// `valueBytes`: the largest plugin value.
    pub fn value_bytes(&self) -> u64 {
        self.value_bytes
    }

    /// `storageBytes`: own data, keys plus encoded values.
    pub fn storage_bytes(&self) -> u64 {
        self.storage_bytes
    }

    /// `storageKeys`: own data keys.
    pub fn storage_keys(&self) -> u64 {
        self.storage_keys
    }

    /// `timers`: timers set at once.
    pub fn timers(&self) -> u64 {
        self.timers
    }

    /// `timerMinMs`: the shortest timer.
    pub fn timer_min_ms(&self) -> u64 {
        self.timer_min_ms
    }

    /// `pendingRequests`: requests not yet answered.
    pub fn pending_requests(&self) -> u64 {
        self.pending_requests
    }

    /// `pendingCalls`: calls to other plugins not yet answered.
    pub fn pending_calls(&self) -> u64 {
        self.pending_calls
    }

    /// `callTimeoutMs`: a call's deadline.
    pub fn call_timeout_ms(&self) -> u64 {
        self.call_timeout_ms
    }

    /// The members, in the order they are written, with their values.
    pub fn members(&self) -> impl Iterator<Item = (&'static str, u64)> {
        [
            ("memoryMiB", self.memory_mib),
            ("eventMs", self.event_ms),
            ("shareMs", self.share_ms),
            ("callsPerSecond", self.calls_per_second),
            ("callBurst", self.call_burst),
            ("messageBytes", self.message_bytes),
            ("valueBytes", self.value_bytes),
            ("storageBytes", self.storage_bytes),
            ("storageKeys", self.storage_keys),
            ("timers", self.timers),
            ("timerMinMs", self.timer_min_ms),
            ("pendingRequests", self.pending_requests),
            ("pendingCalls", self.pending_calls),
            ("callTimeoutMs", self.call_timeout_ms),
        ]
        .into_iter()
    }

    /// The budgets of `members` (each name once, in any order, each from its default to its
    /// cap), or `None`.
    pub(crate) fn from_members(members: &[(&str, u64)]) -> Option<Budgets> {
        let get = |name: &str| {
            let mut found = members.iter().filter(|(n, _)| *n == name);
            let value = found.next()?.1;
            found.next().is_none().then_some(value)
        };
        let budgets = Budgets {
            memory_mib: get("memoryMiB")?,
            event_ms: get("eventMs")?,
            share_ms: get("shareMs")?,
            calls_per_second: get("callsPerSecond")?,
            call_burst: get("callBurst")?,
            message_bytes: get("messageBytes")?,
            value_bytes: get("valueBytes")?,
            storage_bytes: get("storageBytes")?,
            storage_keys: get("storageKeys")?,
            timers: get("timers")?,
            timer_min_ms: get("timerMinMs")?,
            pending_requests: get("pendingRequests")?,
            pending_calls: get("pendingCalls")?,
            call_timeout_ms: get("callTimeoutMs")?,
        };
        (members.len() == budgets.members().count() && budgets.bounded()).then_some(budgets)
    }
}

impl Serialize for Budgets {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut object = serializer.serialize_struct("Budgets", self.members().count())?;
        for (name, value) in self.members() {
            object.serialize_field(name, &value)?;
        }
        object.end()
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn budgets_lie_from_their_defaults_to_their_caps() {
        assert_eq!(Budgets::new(32, 2_000), Ok(DEFAULTS));
        assert_eq!(Budgets::new(128, 10_000), Ok(CAPS));
        let raised = Budgets::new(64, 5_000).unwrap();
        assert_eq!((raised.memory_mib(), raised.event_ms()), (64, 5_000));
        assert_eq!(raised.storage_bytes(), DEFAULTS.storage_bytes());
        for (memory, event) in [(31, 2_000), (129, 2_000), (32, 1_999), (32, 10_001), (0, 0)] {
            assert_eq!(
                Budgets::new(memory, event),
                Err(GrammarProblem::Range),
                "{memory} {event}"
            );
        }
        // Read from members: each once, each in its bounds.
        let members: Vec<(&str, u64)> = DEFAULTS.members().collect();
        assert_eq!(Budgets::from_members(&members), Some(DEFAULTS));
        let mut low = members.clone();
        low[0].1 = 31;
        assert_eq!(Budgets::from_members(&low), None);
        let mut fixed = members.clone();
        fixed[5].1 += 1;
        assert_eq!(Budgets::from_members(&fixed), None);
        let mut twice = members.clone();
        twice.push(members[0]);
        assert_eq!(Budgets::from_members(&twice), None);
        assert_eq!(Budgets::from_members(&members[1..]), None);
    }
}
