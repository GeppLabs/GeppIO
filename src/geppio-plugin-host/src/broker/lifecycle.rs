//! Instances live and end (the plugin API's design, §3.6 and §6.9):
//!
//! - **Activation:** an instance starts when something needs it (a call or an event for a
//!   provider or consumer that runs no instance, a timer it set) and, for a plugin whose
//!   manifest says `startup`, when the host starts ([`Broker::start_up`]). Only a plugin that
//!   is [`Run::Enabled`] starts, and only for a call or an event its authority and chain
//!   allow. Its `init` carries its effective budgets and whether it may stay alive while
//!   idle, authorized as it starts (a grant for once serves one instance).
//! - **Failures:** an instance that sends a frame the prelude never would, fails to start or
//!   does not start in time ([`START_MS`](super::START_MS), later while it waits for the
//!   answer to a call of its own), breaks a budget only the runtime holds (memory, the
//!   computation of one delivery, a trap), floods its turn or asks for much more than it takes
//!   ([`EndCause::Owed`]) ends, and that is one of its plugin's failures. A refused request
//!   (`pendingRequests`, `pendingCalls`, `messageSize`, `storage`, `timers`, `uiValues`,
//!   `uiTrees`) only refuses that request and is recorded in the activity log: it does not
//!   count, so no plugin can get another suspended by driving it into refusals. Three failures
//!   within ten minutes suspend the plugin ([`Run::Suspended`]) until the person resumes it, as
//!   Pause does: its queued events are dropped and its timers cleared. How an instance ended
//!   keeps what it was handling ([`Handling`](super::Handling)).
//! - **Idle:** an instance with no pending work for 30 s is suspended quietly unless it may
//!   stay alive (`background.persistent`); its own timers are not pending work, and a call
//!   whose caller stopped waiting is only until its deadline. The next event (a timer
//!   included) starts a new one, with its data and timers intact. An instance whose raised
//!   budgets or persistence are taken away ends the same way.
//! - **Surfaces:** an instance with a surface in view is not idle. What a plugin drew and set stays
//!   while it sleeps, and what the person did that an instance ended without taking waits for the
//!   next; a new instance is told of both before anything else, and the tick starts one while a
//!   surface is in view, a while after a failure ([`RESTART_WAITS_MS`]) or a slow end
//!   ([`SLOW_WAIT_MAX_MS`]). The third failure, Stop, Pause and Disable clear all of it, and after
//!   Stop only the person starts the plugin because of its surfaces.
//! - **The person's controls:** Stop ends the running instance and clears its timers; Pause
//!   and Disable also keep the plugin from starting until it is resumed or enabled.

use geppio_fs::Disk;
use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::manifest::Activation;
use geppio_plugin_api::protocol::{Consumed, DenyReason, Init, ReplyError, StartReason, ToGuest};
use geppio_plugin_api::scope::ScopeView;
use geppio_plugin_api::{Budgets, Capability, Channel};

use super::instance::{Instance, InstanceId};
use super::registry::{Plugin, Run};
use super::{Broker, ENDS_KEPT, EndCause, InstanceEnd};
use crate::authority::{Conditions, Need, Permit, Question, authorize, decide};
use crate::error::HostError;
use crate::identity::InstallationId;
use crate::time::{MINUTE, Monotonic, Now, SECOND};

/// How many failures suspend a plugin, within [`FAILURE_SPAN`].
pub const FAILURES: usize = 3;
/// The span within which [`FAILURES`] failures suspend a plugin: ten minutes.
pub const FAILURE_SPAN: u64 = 10 * MINUTE;
/// How long the tick waits, after the first failure that counts and after the second, before it
/// starts a plugin again because a surface of it is in view: a trouble of some seconds (the disk,
/// another plugin) is over by then, and does not suspend it. An act of the person starts it at once.
pub const RESTART_WAITS_MS: [u64; FAILURES - 1] = [SECOND, 10 * SECOND];
/// The longest the tick waits after an end that was the machine's ([`EndCause::Slow`]), which is no
/// failure, before it starts the plugin again for a surface in view or for a timer: as after the
/// second failure at first, and twice as long after each one that follows, for each start of a
/// plugin makes a busy machine busier. A run that ended otherwise, or that lasted as long as this,
/// makes the next wait the first one again, and so do an act of the person and their word that lets
/// it run.
pub const SLOW_WAIT_MAX_MS: u64 = 10 * MINUTE;

/// How long the tick waits after the last of `ends` slow ends in a row.
fn slow_wait(ends: u32) -> u64 {
    let [_, first] = RESTART_WAITS_MS;
    let times = 2_u64.saturating_pow(ends.saturating_sub(1));
    first.saturating_mul(times).min(SLOW_WAIT_MAX_MS)
}

impl Plugin {
    /// From when on it may start again because of its surfaces, as it ended lately: `None` when
    /// nothing asks for a wait. After failures and slow ends it is the later of the two.
    pub(super) fn rests_until(&self) -> Option<Monotonic> {
        let wait = RESTART_WAITS_MS
            .iter()
            .take(self.failures.len())
            .next_back();
        let failed = self.failures.back().zip(wait);
        let failed = failed.map(|(last, wait)| last.after(*wait));
        failed.max(self.rests_slow_until())
    }

    /// From when on it may start again by itself, as a slow machine ended it lately: its timers wait
    /// for this too. After a failure they do not, for the third one suspends it.
    pub(super) fn rests_slow_until(&self) -> Option<Monotonic> {
        self.slow.map(|last| last.after(slow_wait(self.slow_ends)))
    }

    /// The same for its timers: none waits while an instance of it runs.
    pub(super) fn timers_rest_until(&self) -> Option<Monotonic> {
        self.rests_slow_until().filter(|_| self.instance.is_none())
    }

    /// An instance of it that lived for `lasted` ms ended at `now`, because the machine was `slow`
    /// or not.
    fn ended(&mut self, slow: bool, lasted: u64, now: Monotonic) {
        let earlier = if slow && lasted < SLOW_WAIT_MAX_MS {
            self.slow_ends
        } else {
            0
        };
        self.slow_ends = earlier.saturating_add(u32::from(slow));
        if slow {
            self.slow = Some(now);
        }
    }
}

impl<D: Disk> Broker<D> {
    /// Starts an instance of `installation` when it may run, or answers its running one;
    /// `None` when it may not run (or every instance id was given).
    pub(crate) fn activate(
        &mut self,
        installation: InstallationId,
        reason: StartReason,
        now: Now,
    ) -> Option<InstanceId> {
        let plugin = self.registry.get(installation)?;
        if let Some(running) = plugin.instance {
            return Some(running);
        }
        if plugin.run != Run::Enabled {
            return None;
        }
        self.worked();
        let id = InstanceId(self.registry.numbers.instance()?);
        let (budgets, persistent) = self.starting(installation, now);
        let plugin = self.registry.get(installation)?;
        let manifest = &plugin.manifest;
        let init = Init {
            api: manifest.level(),
            plugin: plugin.installation.plugin().clone(),
            reason,
            locale: self.locale,
            persistent,
            budgets,
            exposes: manifest
                .exposures()
                .iter()
                .map(|e| e.key().clone())
                .collect(),
            consumes: manifest
                .consumptions()
                .iter()
                .map(|c| Consumed {
                    provider: c.provider().clone(),
                    key: c.key().clone(),
                })
                .collect(),
        };
        let owner = plugin.installation.clone();
        let channel = Channel::new(manifest.level());
        let mut instance = Instance::new(
            plugin.installation.clone(),
            channel,
            ToGuest::Init(init),
            budgets,
            persistent,
            now.monotonic,
        );
        instance.queue_first(self.surfaces.first(installation));
        self.instances.insert(id, instance);
        if let Some(plugin) = self.registry.get_mut(installation) {
            plugin.instance = Some(id);
        }
        self.storage.load(&owner, now.monotonic);
        Some(id)
    }

    /// Starts every enabled plugin whose manifest asks to start with the host.
    pub fn start_up(&mut self, now: Now) {
        for id in self.registry.ids() {
            let startup = self
                .registry
                .get(id)
                .is_some_and(|p| p.manifest.activation() == Activation::Startup);
            if startup {
                self.activate(id, StartReason::Startup, now);
            }
        }
    }

    /// The effective budgets and persistence of an instance of `installation` starting now:
    /// each raise and `background.persistent` authorized (spent) as a request of it would be.
    fn starting(&mut self, installation: InstallationId, now: Now) -> (Budgets, bool) {
        let raise = |permit: Result<Permit, DenyReason>| match permit {
            Ok(permit) => match permit.allowed().scope().map(|scope| scope.view()) {
                Some(ScopeView::Memory(n) | ScopeView::Time(n)) => Some(u64::from(n)),
                _ => None,
            },
            Err(_) => None,
        };
        let memory = raise(self.permit_for(installation, Capability::BudgetMemory, now));
        let time = raise(self.permit_for(installation, Capability::BudgetTime, now));
        let persistent = self
            .permit_for(installation, Capability::BackgroundPersistent, now)
            .is_ok();
        let budgets = Budgets::new(
            memory.unwrap_or(DEFAULTS.memory_mib()),
            time.unwrap_or(DEFAULTS.event_ms()),
        )
        .unwrap_or(DEFAULTS);
        (budgets, persistent)
    }

    /// The effective budgets an instance of `installation` would have now, and whether it may
    /// stay alive while idle, decided (nothing spent): for the host's screens.
    pub fn effective_budgets(&self, installation: InstallationId, now: Now) -> (Budgets, bool) {
        let memory = self
            .may_use(installation, Capability::BudgetMemory, now)
            .flatten();
        let time = self
            .may_use(installation, Capability::BudgetTime, now)
            .flatten();
        let persistent = self
            .may_use(installation, Capability::BackgroundPersistent, now)
            .is_some();
        let budgets = Budgets::new(
            memory.unwrap_or(DEFAULTS.memory_mib()),
            time.unwrap_or(DEFAULTS.event_ms()),
        )
        .unwrap_or(DEFAULTS);
        (budgets, persistent)
    }

    /// Whether `installation` may use `capability` now (decided, nothing spent): `Some` with
    /// the budget its scope raises to, when it has one.
    pub(super) fn may_use(
        &self,
        installation: InstallationId,
        capability: Capability,
        now: Now,
    ) -> Option<Option<u64>> {
        self.worked();
        let plugin = self.registry.get(installation)?;
        let need = Need::Capability {
            capability,
            scope: None,
        };
        let question = Question {
            caller: &plugin.installation,
            manifest: &plugin.manifest,
            need: &need,
            provider: None,
            project: None,
        };
        let decision = decide(&self.grants, &question, &self.conditions(now));
        let allowed = decision.allowed()?;
        Some(match allowed.scope().map(|scope| scope.view()) {
            Some(ScopeView::Memory(n) | ScopeView::Time(n)) => Some(u64::from(n)),
            _ => None,
        })
    }

    /// A permit for `capability` of `installation` now, authorized as a request of it would be.
    pub(super) fn permit_for(
        &mut self,
        installation: InstallationId,
        capability: Capability,
        now: Now,
    ) -> Result<Permit, DenyReason> {
        self.worked();
        let plugin = self
            .registry
            .get(installation)
            .ok_or(DenyReason::NotDeclared)?;
        let need = Need::Capability {
            capability,
            scope: None,
        };
        let question = Question {
            caller: &plugin.installation,
            manifest: &plugin.manifest,
            need: &need,
            provider: None,
            project: None,
        };
        let conditions = Conditions {
            policy: &self.policy,
            now: now.wall,
        };
        authorize(&mut self.grants, &question, &conditions)
    }

    /// Ends `instance` for `cause`: its callers are answered `unavailable`, its own calls are
    /// withdrawn from their providers, and what the person did that it did not take waits for the
    /// next one; a cause that is a failure counts as one. A timer whose event it did not take is due
    /// again when neither the plugin nor the person ended it.
    pub(super) fn end(&mut self, id: InstanceId, cause: EndCause, now: Now) {
        let Some(instance) = self.instances.remove(&id) else {
            return;
        };
        let installation = instance.installation.id();
        if let Some(plugin) = self.registry.get_mut(installation) {
            if plugin.instance == Some(id) {
                plugin.instance = None;
            }
            let lasted = now.monotonic.since(instance.since);
            plugin.ended(cause == EndCause::Slow, lasted, now.monotonic);
        }
        for outbound in instance.requests.values() {
            self.withdraw(outbound.provider, outbound.ticket);
        }
        let callers = instance.serving.values().chain(
            instance
                .undelivered
                .values()
                .map(|(_, waiting)| &waiting.inbound),
        );
        for inbound in callers {
            let unavailable = Err(ReplyError::Unavailable);
            self.answer(inbound.caller, inbound.request, inbound.ticket, unavailable);
        }
        let failure = cause.failure();
        let by_nobody = matches!(cause, EndCause::Slow | EndCause::Narrowed);
        let ends = self.ends.entry(installation).or_default();
        if ends.len() >= ENDS_KEPT {
            ends.pop_front();
        }
        ends.push_back(InstanceEnd {
            instance: id,
            installation,
            cause,
            handling: instance.slice.as_ref().and_then(|slice| slice.origin),
        });
        let (acts, timers) = instance.outbox.into_left();
        self.surfaces.ended(installation, acts);
        for (name, wait) in timers.into_iter().filter(|_| by_nobody) {
            let owner = &instance.installation;
            self.timers.again(owner, name, wait, now.monotonic);
        }
        if failure {
            self.failed(installation, now);
        }
    }

    /// Counts a failure of `installation` at `now`; the third within [`FAILURE_SPAN`]
    /// suspends it, ending its instance.
    pub(super) fn failed(&mut self, installation: InstallationId, now: Now) {
        let Some(plugin) = self.registry.get_mut(installation) else {
            return;
        };
        plugin.failures.push_back(now.monotonic);
        while plugin
            .failures
            .front()
            .is_some_and(|at| now.monotonic.since(*at) > FAILURE_SPAN)
        {
            plugin.failures.pop_front();
        }
        if plugin.failures.len() < FAILURES {
            return;
        }
        plugin.run = Run::Suspended;
        let (owner, running) = (plugin.installation.clone(), plugin.instance);
        self.events.drop_for(installation);
        self.timers.forget(&owner);
        if let Some(running) = running {
            self.end(running, EndCause::Suspended, now);
        }
        self.surfaces.clear(installation);
    }

    /// Whether `installation` may run, and how.
    pub fn run_state(&self, installation: InstallationId) -> Option<Run> {
        self.registry.get(installation).map(|plugin| plugin.run)
    }

    /// Stops `installation`'s running instance at once and clears its timers; the next event
    /// starts a new one.
    pub fn stop(&mut self, installation: InstallationId, now: Now) -> Result<(), HostError> {
        self.halt(installation, None, now)
    }

    /// Stops `installation` and keeps it from starting until [`Broker::resume`].
    pub fn pause(&mut self, installation: InstallationId, now: Now) -> Result<(), HostError> {
        self.halt(installation, Some(Run::Paused), now)
    }

    /// Stops `installation` and keeps it from starting until [`Broker::resume`].
    pub fn disable(&mut self, installation: InstallationId, now: Now) -> Result<(), HostError> {
        self.halt(installation, Some(Run::Disabled), now)
    }

    /// Lets `installation` run again (paused, disabled or suspended by failures), its failures
    /// forgotten.
    pub fn resume(&mut self, installation: InstallationId) -> Result<(), HostError> {
        let plugin = self
            .registry
            .get_mut(installation)
            .ok_or(HostError::Unknown)?;
        plugin.run = Run::Enabled;
        plugin.failures.clear();
        (plugin.slow, plugin.slow_ends) = (None, 0);
        self.surfaces.resume(installation);
        Ok(())
    }

    fn halt(
        &mut self,
        installation: InstallationId,
        run: Option<Run>,
        now: Now,
    ) -> Result<(), HostError> {
        let plugin = self
            .registry
            .get_mut(installation)
            .ok_or(HostError::Unknown)?;
        let cause = match run {
            Some(run) => {
                plugin.run = run;
                self.events.drop_for(installation);
                if run == Run::Disabled {
                    EndCause::Disabled
                } else {
                    EndCause::Paused
                }
            }
            None => EndCause::Stopped,
        };
        let owner = plugin.installation.clone();
        if let Some(running) = plugin.instance {
            self.end(running, cause, now);
        }
        self.timers.forget(&owner);
        self.surfaces.clear(installation);
        self.surfaces.rest(installation);
        Ok(())
    }
}
