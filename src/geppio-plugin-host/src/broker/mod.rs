//! The broker: the one door between plugin instances and the host (`docs/architecture/plugins.md`).
//!
//! A runtime moves bytes. What an instance sends reaches the host only through
//! `Broker::dispatch` (private to the crate), which reads it with that instance's own channel (the contract's strict
//! reader, so only a frame the channel accepted, a `GuestFrame`, is ever acted on), resolves
//! the caller from the instance the broker created (never from the frame), and for a request
//! checks, in the order the design fixes: the channel's own refusals; what waits for it; the
//! effective authority ([`authorize`](crate::authority::authorize)); for a call, the chain;
//! the other budgets; whether the target is available; and last what a tree holds, which is
//! not read before. Only then does a service act, on the
//! [`Permit`](crate::authority::Permit) the authorization gave. What the host sends an
//! instance waits in its outbox, encoded, until the runtime's driver takes it. No request is
//! refused for coming too soon: a plugin that asks faster than its pace waits (`rate.rs`). One
//! that waited in the plugin is judged by the delivery it was made in (`made_in.rs`).
//!
//! Frames move only through the runtime's driver ([`PluginHost`](crate::PluginHost)), which
//! holds the binding between each instance and its runtime handle: the broker's frame-level
//! methods are private to the crate, so neither a runtime nor the code that embeds the host
//! can hand the broker a frame as another instance's, or out of its turn. Instances start,
//! wait and end as `lifecycle.rs` says; the host's tick ([`Broker::tick`]) fires timers, hands
//! emits to their consumers and suspends idle instances. What a plugin draws and what the person
//! does there passes through `interface.rs`.
//!
//! The host's own API (installing, granting, revoking, advanced mode, the policy) is
//! [`host`]'s; no frame reaches it. Every change it makes is checked against the calls and
//! subscriptions in flight at once: what no longer counts ends with `revoked`.
//!
//! Time is the caller's: every method that depends on it takes the moment, read from both
//! clocks ([`Now`]): the monotonic one for everything scheduled, the wall clock for grants and
//! the times shown to the person.

mod acts;
mod calls;
mod chain;
mod dispatch;
mod due;
mod encoded;
mod events;
mod held;
pub mod host;
mod instance;
mod interface;
mod lifecycle;
mod made_in;
mod mark;
mod outbox;
mod projects;
pub(crate) mod rate;
mod registry;
mod sharing;
mod surfaces;
mod tick;
mod timers;
mod turns;
mod values;
mod waiting;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use geppio_fs::Disk;
use geppio_plugin_api::{FrameProblem, Locale, PluginRef, PluginText};

pub use acts::Act;
pub use calls::{CALLER_BYTES, FEW_CALLS, KEPT_CALLS, PROVIDER_CALLS};
pub use chain::MAX_CHAIN;
pub use due::{Due, EXPIRY_CHECK_MS};
pub use events::{PENDING_EMITS, PROVIDER_BYTES, QUEUE};
pub use held::InterfaceChange;
pub use host::{DataChoice, Give, Saved};
pub use instance::{Handling, InstanceId, REPLY_TAKE_MS, SHARE_SECONDS, START_MS};
pub use lifecycle::{FAILURE_SPAN, FAILURES, RESTART_WAITS_MS, SLOW_WAIT_MAX_MS};
pub use made_in::HELD_BUSY;
pub use mark::{PluginMark, Standing};
pub use rate::{LOG_BURST, LOG_PER_SECOND};
pub use registry::{Edition, Numbers, Run};
pub use surfaces::Placement;
pub use tick::{IDLE_MS, OWED_ANSWERS, QUEUED_BYTES};
pub use turns::COMPUTED_PERCENT;
pub(crate) use turns::{Measure, Next};
pub use waiting::{ACTS_BYTES, ITEM_BYTES};

use crate::authority::{Conditions, Policy};
use crate::grant::GrantStore;
use crate::grants_file::GrantsFile;
use crate::identity::{Installation, InstallationId};
use crate::projects::{ProjectViews, Views};
use crate::service::{DataStore, LogRecord, Logs, Storage, StoreProblem, Timers};
use crate::time::{Monotonic, Now};
use events::Events;
use instance::Instance;
use registry::Registry;
use surfaces::Surfaces;

/// The most ended instances [`Broker::ends`] keeps per installation.
pub const ENDS_KEPT: usize = 16;

/// The first delay before a failed queued save (the grants, a plugin's own data) is written
/// again, in ms.
pub const RETRY_FIRST_MS: u64 = 1_000;
/// The longest delay between two attempts, in ms.
pub const RETRY_MAX_MS: u64 = 60_000;

/// When a failed queued save is written again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Backoff {
    /// The next attempt, once the failure was seen.
    next: Option<Monotonic>,
    /// The delay after the next attempt.
    delay: u64,
}

impl Default for Backoff {
    fn default() -> Backoff {
        Backoff {
            next: None,
            delay: RETRY_FIRST_MS,
        }
    }
}

impl Backoff {
    /// Whether an attempt is due at `now`; the first call only sets the first attempt, and
    /// each attempt sets the next one, twice as far.
    pub(crate) fn due(&mut self, now: Monotonic) -> bool {
        match self.next {
            None => {
                self.next = Some(now.after(self.delay));
                false
            }
            Some(at) if now < at => false,
            Some(_) => {
                self.delay = self.delay.saturating_mul(2).min(RETRY_MAX_MS);
                self.next = Some(now.after(self.delay));
                true
            }
        }
    }

    /// When the next attempt is due, once the failure was seen.
    pub(crate) fn next_at(&self) -> Option<Monotonic> {
        self.next
    }
}

/// What the broker starts from.
#[derive(Debug)]
pub struct Setup<D: Disk> {
    /// The grants, as the grants file was loaded (or an empty store).
    pub grants: GrantStore,
    /// The grants file, to save changes to; `None` keeps them for the run only.
    pub file: Option<GrantsFile<D>>,
    /// The hosting app's policy.
    pub policy: Policy,
    /// Where the application leaves what each plugin may see of the projects; it goes on changing
    /// it while the host runs.
    pub projects: ProjectViews,
    /// The interface's language, told to each instance.
    pub locale: Locale,
    /// How long a save the person asked for waits for the disk; zero, as the host leaves: it is
    /// queued, and no program is allowed.
    pub save_bound: Duration,
    /// Where plugins' own data is kept ([`MemoryStore`](crate::MemoryStore) for the run only).
    pub data: Box<dyn DataStore>,
    /// Where the numbers of its editions and instances come from: the ones of the host before it,
    /// in a process that had one.
    pub numbers: Arc<Numbers>,
    /// The plugins that were installed before: each keeps its installation id, so no other is
    /// installed under it, and one that is not installed here (its files cannot be read) can still
    /// be uninstalled.
    pub known: Vec<Installation>,
}

/// What a frame did to its instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatched {
    /// Read and acted on; the instance goes on.
    Read,
    /// The instance ended ([`Broker::ends`] says why).
    Ended,
}

/// Why an instance ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndCause {
    /// It sent a frame the shipped prelude never would: nothing in it took effect. A failure.
    Frame(FrameProblem),
    /// Its module failed to start, with the plugin's text (shown only escaped). A failure.
    StartFailed(PluginText),
    /// It did not start within [`START_MS`]. A failure.
    StartTimeout,
    /// It broke a budget only the runtime holds, or trapped. A failure.
    Breach(crate::runtime::Breach),
    /// A delivery (or its start) ran past its time budget while its thread computed less than
    /// [`COMPUTED_PERCENT`] of that budget: the machine was busy or asleep, not the plugin.
    /// What it was handling ends as for any end, and the next event starts a new instance.
    /// Not a failure.
    Slow,
    /// One turn passed its bound
    /// ([`MAX_TURN_FRAMES`](crate::runtime::MAX_TURN_FRAMES), [`TURN_BYTES`](crate::runtime::TURN_BYTES)):
    /// none of its frames was read. A failure.
    Flood,
    /// It asked for much more than it took: a request of its own left more answers waiting for
    /// it than may ([`OWED_ANSWERS`]). That request and all before it took effect. A failure.
    Owed,
    /// The host stopped it (Stop): its timers are cleared.
    Stopped,
    /// The person paused its plugin.
    Paused,
    /// The person disabled its plugin.
    Disabled,
    /// Its plugin's failures suspended it.
    Suspended,
    /// It had no pending work for [`IDLE_MS`] and may not stay alive.
    Idle,
    /// A raised budget it ran with was taken away.
    Narrowed,
    /// Its plugin was updated or uninstalled.
    Replaced,
    /// It received every call id a channel can give.
    Exhausted,
}

impl EndCause {
    /// Whether it counts as one of its plugin's failures.
    pub fn failure(&self) -> bool {
        matches!(
            self,
            EndCause::Frame(_)
                | EndCause::StartFailed(_)
                | EndCause::StartTimeout
                | EndCause::Breach(_)
                | EndCause::Flood
                | EndCause::Owed
        )
    }
}

/// An ended instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceEnd {
    /// The instance.
    pub instance: InstanceId,
    /// Its installation.
    pub installation: InstallationId,
    /// Why it ended.
    pub cause: EndCause,
    /// What it was handling when it ended: who brought the delivery it was on, if anyone.
    pub handling: Option<Handling>,
}

/// The broker (see the module documentation).
#[derive(Debug)]
pub struct Broker<D: Disk> {
    registry: Registry,
    /// Every installation id this broker was given, with the plugin it was given for.
    known: BTreeMap<InstallationId, PluginRef>,
    /// Those that were installed before this broker and are not in it.
    absent: BTreeMap<InstallationId, Installation>,
    instances: BTreeMap<InstanceId, Instance>,
    next_ticket: u64,
    grants: GrantStore,
    file: Option<GrantsFile<D>>,
    /// The revision of the grants last written, or handed over to be; `None` once a save that was
    /// waited for failed, which takes the place of one handed over before.
    saved: Option<u64>,
    /// The revision whose save was refused before it was handed over: only another change, or
    /// a save the person waits for, is worth a new attempt.
    refused: Option<u64>,
    policy: Policy,
    /// Where the latest views of the projects are.
    projects: ProjectViews,
    /// The views that count, as they were last looked at.
    seen: Arc<Views>,
    locale: Locale,
    save_bound: Duration,
    events: Events,
    surfaces: Surfaces,
    storage: Storage,
    timers: Timers,
    logs: Logs,
    ends: BTreeMap<InstallationId, VecDeque<InstanceEnd>>,
    backoff: Backoff,
    /// The work done per installed plugin (a plugin examined, a decision, a queue, a start),
    /// counted for the tests that hold what an emit costs its emitter.
    #[cfg(test)]
    work: std::cell::Cell<u64>,
}

impl<D: Disk> Broker<D> {
    /// A broker with no plugin installed.
    pub fn new(setup: Setup<D>) -> Broker<D> {
        let mut grants = setup.grants;
        grants.set_policy(setup.policy.clone());
        let known = setup.known.iter();
        Broker {
            registry: Registry::new(setup.numbers),
            known: known.map(|of| (of.id(), of.plugin().clone())).collect(),
            absent: setup.known.into_iter().map(|of| (of.id(), of)).collect(),
            instances: BTreeMap::new(),
            next_ticket: 0,
            grants,
            file: setup.file,
            // What the load itself left out, as the grants of a plugin no longer installed, the
            // file still holds: the first save writes it without them.
            saved: Some(GrantStore::AS_READ),
            refused: None,
            policy: setup.policy,
            seen: setup.projects.latest(),
            projects: setup.projects,
            locale: setup.locale,
            save_bound: setup.save_bound,
            events: Events::default(),
            surfaces: Surfaces::default(),
            storage: Storage::new(setup.data),
            timers: Timers::default(),
            logs: Logs::default(),
            ends: BTreeMap::new(),
            backoff: Backoff::default(),
            #[cfg(test)]
            work: std::cell::Cell::new(0),
        }
    }

    /// The grants and modes, for the host's screens.
    pub fn grants(&self) -> &GrantStore {
        &self.grants
    }

    /// The installed plugin `installation`'s own log, the oldest line first.
    pub fn log(&self, installation: InstallationId) -> impl Iterator<Item = &LogRecord> {
        let plugin = self.registry.get(installation);
        plugin
            .into_iter()
            .flat_map(|plugin| self.logs.of(&plugin.installation))
    }

    /// How many of `installation`'s log lines its drop limit dropped.
    pub fn log_dropped(&self, installation: InstallationId) -> u64 {
        self.registry
            .get(installation)
            .map_or(0, |plugin| self.logs.dropped(&plugin.installation))
    }

    /// `installation`'s instances that ended lately, the oldest first (at most [`ENDS_KEPT`]
    /// per installation, so one plugin's ends never push out another's).
    pub fn ends(&self, installation: InstallationId) -> impl Iterator<Item = &InstanceEnd> {
        self.ends.get(&installation).into_iter().flatten()
    }

    /// The problems of the store of plugins' own data since the last call, for the
    /// application to show.
    pub fn data_problems(&mut self) -> Vec<StoreProblem> {
        self.storage.problems()
    }

    /// Hands everything not kept yet in plugins' own data over at once, as the host is
    /// dropped, before the application flushes the writer.
    pub(crate) fn flush_data(&mut self) {
        self.storage.flush_all();
    }

    /// `installation`'s running instance.
    pub fn instance_of(&self, installation: InstallationId) -> Option<InstanceId> {
        self.registry
            .get(installation)
            .and_then(|plugin| plugin.instance)
    }

    /// Counts one unit of work (tests only).
    fn worked(&self) {
        #[cfg(test)]
        self.work.set(self.work.get().saturating_add(1));
    }

    fn conditions(&self, now: Now) -> Conditions<'_> {
        Conditions {
            policy: &self.policy,
            now: now.wall,
        }
    }

    /// Whether the grants changed since the last save, and a save of them was not refused.
    fn unsaved(&self) -> bool {
        let revision = self.grants.revision();
        self.saved != Some(revision) && self.refused != Some(revision)
    }

    /// Writes the grants when they changed since the last save, waited for when `waited`;
    /// or, when nothing changed but a queued save failed in a way that may pass, once its
    /// delay is over: 1 s after the failure is seen, then twice as long each time, at most a
    /// minute. A save refused before it was handed over (the file was never read) is not
    /// tried again until the grants change; one the person waited for that failed goes again,
    /// queued, at the next tick.
    fn save(&mut self, waited: bool, now: Now) -> Saved {
        let retry = self.retries();
        if !retry {
            self.backoff = Backoff::default();
        }
        let revision = self.grants.revision();
        let changed = self.unsaved() || (waited && self.saved != Some(revision));
        if !changed && (!retry || !self.backoff.due(now.monotonic)) {
            return Saved::Unchanged;
        }
        self.write(waited)
    }

    /// What became on disk of a change that leaves a plugin with less, whose own save gave `saved`.
    /// That nothing had to be written is an answer only while the file holds the grants as they
    /// are: one that was never read, or whose last save is still out or failed, may hold what was
    /// taken away, and the next start would read it.
    fn off_the_disk(&mut self, saved: Saved) -> Saved {
        let holds = |file: &GrantsFile<D>| file.holds(&self.grants);
        if saved == Saved::Unchanged && !self.file.as_ref().is_none_or(holds) {
            return self.write(true);
        }
        saved
    }

    /// Whether a queued save of the grants failed in a way that may pass, and waits.
    fn retries(&self) -> bool {
        self.file.as_ref().is_some_and(GrantsFile::needs_retry)
    }

    /// The host is about to go: what of the grants is not on disk is queued now, whatever delay a
    /// save that failed waits for, and from here on no change waits for the disk. Nothing else of
    /// a tick is done. Whoever ends the host flushes the writer after.
    pub(crate) fn leave(&mut self) -> Saved {
        self.save_bound = Duration::ZERO;
        if self.unsaved() || self.retries() {
            self.write(false)
        } else {
            Saved::Unchanged
        }
    }

    /// Writes the grants as they are, waited for when `waited` and the setup gives a wait.
    fn write(&mut self, waited: bool) -> Saved {
        let waited = waited && !self.save_bound.is_zero();
        let revision = self.grants.revision();
        let Some(file) = &self.file else {
            self.saved = Some(revision);
            return Saved::Memory;
        };
        let outcome = if waited {
            file.save_waited(&self.grants, self.save_bound)
                .map(|()| Saved::Written)
        } else {
            file.save(&self.grants).map(|()| Saved::Queued)
        };
        match outcome {
            Ok(saved) => {
                self.saved = Some(revision);
                saved
            }
            Err(error) => {
                if waited {
                    self.saved = None;
                } else {
                    self.refused = Some(revision);
                }
                Saved::NotSaved(error)
            }
        }
    }
}
