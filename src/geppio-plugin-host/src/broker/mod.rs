//! The broker: the one door between plugin instances and the host (`docs/architecture/plugins.md`).
//!
//! A runtime moves bytes. What an instance sends reaches the host only through
//! [`Broker::dispatch`], which reads it with that instance's own channel (the contract's strict
//! reader, so only a frame the channel accepted, a `GuestFrame`, is ever acted on), resolves
//! the caller from the instance the broker created (never from the frame), and for a request
//! checks, in the order the design fixes: the rate budget; the channel's own refusals; the
//! effective authority ([`authorize`](crate::authority::authorize)); for a call, the chain;
//! the other budgets; whether the target is available. Only then does a service act, on the
//! [`Permit`](crate::authority::Permit) the authorization gave. What the host sends an
//! instance waits in its outbox until the runtime takes it ([`Broker::next_frame`]).
//!
//! The host's own API (installing, granting, revoking, advanced mode, the policy) is
//! [`host`]'s; no frame reaches it. Every change it makes is checked against the calls and
//! subscriptions in flight at once: what no longer counts ends with `revoked`.
//!
//! Time is the caller's: every method that depends on it takes the moment.

mod calls;
mod chain;
mod dispatch;
mod events;
pub mod host;
mod instance;
mod lifecycle;
mod outbox;
mod rate;
mod registry;
mod sharing;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use geppio_fs::{Disk, RealDisk};
use geppio_plugin_api::{FrameProblem, Locale, PluginRef, PluginText};

pub use chain::MAX_CHAIN;
pub use events::QUEUE;
pub use host::{Give, Saved};
pub use instance::InstanceId;

use crate::authority::{Conditions, Policy, Trust};
use crate::grant::GrantStore;
use crate::grants_file::GrantsFile;
use crate::identity::InstallationId;
use crate::service::{LogRecord, Logs, Storage, Timers};
use crate::time::Time;
use events::Events;
use instance::Instance;
use registry::Registry;

/// The most ended instances [`Broker::ends`] keeps per installation.
pub const ENDS_KEPT: usize = 16;

/// What the broker starts from.
#[derive(Debug)]
pub struct Setup<D: Disk = RealDisk> {
    /// The grants, as the grants file was loaded (or an empty store).
    pub grants: GrantStore,
    /// The grants file, to save changes to; `None` keeps them for the run only.
    pub file: Option<GrantsFile<D>>,
    /// The hosting app's policy.
    pub policy: Policy,
    /// Whether the open workspace is trusted.
    pub trust: Trust,
    /// The interface's language, told to each instance.
    pub locale: Locale,
    /// How long a save the person asked for waits for the disk.
    pub save_bound: Duration,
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
    /// It sent a frame the shipped prelude never would: nothing in it took effect.
    Frame(FrameProblem),
    /// Its module failed to start, with the plugin's text (shown only escaped).
    StartFailed(PluginText),
    /// The host stopped it.
    Stopped,
    /// Its plugin was updated or uninstalled.
    Replaced,
    /// It received every call id a channel can give.
    Exhausted,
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
}

/// The broker (see the module documentation).
#[derive(Debug)]
pub struct Broker<D: Disk = RealDisk> {
    registry: Registry,
    /// Every installation id this broker was given, with the plugin it was given for.
    known: BTreeMap<InstallationId, PluginRef>,
    instances: BTreeMap<InstanceId, Instance>,
    next_instance: u64,
    next_ticket: u64,
    grants: GrantStore,
    file: Option<GrantsFile<D>>,
    saved: u64,
    policy: Policy,
    trust: Trust,
    locale: Locale,
    save_bound: Duration,
    events: Events,
    storage: Storage,
    timers: Timers,
    logs: Logs,
    ends: BTreeMap<InstallationId, VecDeque<InstanceEnd>>,
}

impl<D: Disk> Broker<D> {
    /// A broker with no plugin installed.
    pub fn new(setup: Setup<D>) -> Broker<D> {
        let mut grants = setup.grants;
        grants.set_policy(setup.policy.clone());
        let saved = grants.revision();
        Broker {
            registry: Registry::default(),
            known: BTreeMap::new(),
            instances: BTreeMap::new(),
            next_instance: 0,
            next_ticket: 0,
            grants,
            file: setup.file,
            saved,
            policy: setup.policy,
            trust: setup.trust,
            locale: setup.locale,
            save_bound: setup.save_bound,
            events: Events::default(),
            storage: Storage::default(),
            timers: Timers::default(),
            logs: Logs::default(),
            ends: BTreeMap::new(),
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

    /// `installation`'s instances that ended lately, the oldest first (at most [`ENDS_KEPT`]
    /// per installation, so one plugin's ends never push out another's).
    pub fn ends(&self, installation: InstallationId) -> impl Iterator<Item = &InstanceEnd> {
        self.ends.get(&installation).into_iter().flatten()
    }

    /// `installation`'s running instance.
    pub fn instance_of(&self, installation: InstallationId) -> Option<InstanceId> {
        self.registry
            .get(installation)
            .and_then(|plugin| plugin.instance)
    }

    fn conditions(&self, now: Time) -> Conditions<'_> {
        Conditions {
            trust: self.trust,
            policy: &self.policy,
            now,
        }
    }

    /// Writes the grants when they changed since the last save: waited for when `waited`.
    fn save(&mut self, waited: bool) -> Saved {
        if self.grants.revision() == self.saved {
            return Saved::Unchanged;
        }
        let Some(file) = &self.file else {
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
                self.saved = self.grants.revision();
                saved
            }
            Err(error) => Saved::NotSaved(error),
        }
    }
}
