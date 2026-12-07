//! [`PluginHost`]: the broker and a runtime, driven together. It is the only code that moves
//! frames between them: it holds the binding between each instance the broker created and
//! the runtime's handle for it, starts a runtime instance for each instance the broker
//! started, delivers each frame the broker has for an instance to that instance's handle and
//! dispatches the frames the turn returned as that instance's, in order, before anything else,
//! and stops the handle of each instance the broker ended. The runtime never names an
//! instance, so it cannot speak for another one; the code that embeds the host reaches the
//! broker's frames only through this driver, and can replace neither the broker nor the
//! runtime under the handles it holds ([`Control`] is the host's API without that).
//!
//! A runtime that panics in `start`, `deliver` or `stop` is a trap for the instance it was
//! running: that handle is discarded, the instance ends (a failure), and the host goes on.
//!
//! The work of one [`PluginHost::pump`] is bounded: at most [`ROUNDS`] rounds, each giving
//! every instance at most [`PER_ROUND`] deliveries in turn.

use std::collections::BTreeMap;
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};

use geppio_fs::Disk;
use geppio_plugin_api::Manifest;

use crate::authority::{Policy, Trust};
use crate::broker::{Broker, DataChoice, Give, InstanceId, Saved};
use crate::error::HostError;
use crate::grant::Subject;
use crate::identity::{Installation, InstallationId};
use crate::runtime::{Breach, Frames, PluginRuntime, Turn, TurnEnd};
use crate::time::Time;

/// The rounds of one pump at most.
pub const ROUNDS: usize = 64;
/// The deliveries one instance gets per round at most.
pub const PER_ROUND: usize = 16;

/// The broker and a runtime (see the module documentation).
pub struct PluginHost<R: PluginRuntime, D: Disk> {
    broker: Broker<D>,
    runtime: R,
    bound: BTreeMap<InstanceId, R::Instance>,
}

impl<R: PluginRuntime, D: Disk> std::fmt::Debug for PluginHost<R, D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost")
            .field("running", &self.bound.len())
            .finish_non_exhaustive()
    }
}

/// Drops `handle`, a panic in its drop included.
fn discard<T>(handle: T) {
    let _ = catch_unwind(AssertUnwindSafe(move || drop(handle)));
}

impl<R: PluginRuntime, D: Disk> PluginHost<R, D> {
    /// The broker driven with `runtime`.
    pub fn new(broker: Broker<D>, runtime: R) -> PluginHost<R, D> {
        PluginHost {
            broker,
            runtime,
            bound: BTreeMap::new(),
        }
    }

    /// The broker, for the host's screens.
    pub fn broker(&self) -> &Broker<D> {
        &self.broker
    }

    /// The host's API on the broker (installing, granting, the person's controls); a change
    /// that ends an instance stops its runtime handle at the next [`PluginHost::pump`].
    pub fn control(&mut self) -> Control<'_, D> {
        Control {
            broker: &mut self.broker,
        }
    }

    /// The broker itself, for the crate's tests.
    #[cfg(test)]
    pub(crate) fn broker_mut(&mut self) -> &mut Broker<D> {
        &mut self.broker
    }

    /// The runtime. It is set up before it is handed to the host, and never replaced under
    /// the handles the host holds.
    pub fn runtime(&self) -> &R {
        &self.runtime
    }

    /// Starts every plugin whose manifest asks to start with the host, and runs them.
    pub fn start_up(&mut self, now: Time) {
        self.broker.start_up(now);
        self.pump(now);
    }

    /// The host's tick ([`Broker::tick`]), then a pump.
    pub fn tick(&mut self, now: Time) -> Saved {
        let saved = self.broker.tick(now);
        self.pump(now);
        saved
    }

    /// Delivers what waits for the instances until nothing does, or the bound of the module
    /// documentation is reached.
    pub fn pump(&mut self, now: Time) {
        for _ in 0..ROUNDS {
            self.reap();
            let mut progressed = false;
            for id in self.broker.live() {
                if !self.bind(id, now) {
                    // A start that failed ended the instance: its callers have answers.
                    progressed = true;
                    continue;
                }
                for _ in 0..PER_ROUND {
                    let Some(frame) = self.broker.next_frame(id, now) else {
                        break;
                    };
                    progressed = true;
                    if !self.deliver(id, &frame, now) {
                        break;
                    }
                }
            }
            if !progressed {
                break;
            }
        }
        self.reap();
    }

    /// Delivers `frame` to `id`'s handle and hands its turn to the broker; whether the
    /// instance goes on. A panic of the runtime is a trap.
    fn deliver(&mut self, id: InstanceId, frame: &[u8], now: Time) -> bool {
        let Some(handle) = self.bound.get_mut(&id) else {
            return false;
        };
        let runtime = &mut self.runtime;
        let (turn, panicked) =
            match catch_unwind(AssertUnwindSafe(|| runtime.deliver(handle, frame))) {
                Ok(turn) => (turn, false),
                Err(_) => (
                    Turn::new(Frames::new(), TurnEnd::Breach(Breach::Trap)),
                    true,
                ),
            };
        if self.broker.turn(id, turn, now) {
            return true;
        }
        if let Some(handle) = self.bound.remove(&id) {
            if panicked {
                discard(handle);
            } else {
                self.stop(handle);
            }
        }
        false
    }

    /// Starts a runtime instance for `id` when it has none; whether it has one.
    fn bind(&mut self, id: InstanceId, now: Time) -> bool {
        if self.bound.contains_key(&id) {
            return true;
        }
        let Some(launch) = self.broker.launch(id) else {
            return false;
        };
        let runtime = &mut self.runtime;
        let started =
            catch_unwind(AssertUnwindSafe(|| runtime.start(launch))).unwrap_or(Err(Breach::Trap));
        match started {
            Ok(handle) => {
                self.bound.insert(id, handle);
                true
            }
            Err(breach) => {
                self.broker.start_failed(id, breach, now);
                false
            }
        }
    }

    /// Stops `handle`; a panic of the runtime discards it.
    fn stop(&mut self, handle: R::Instance) {
        let runtime = &mut self.runtime;
        let _ = catch_unwind(AssertUnwindSafe(|| runtime.stop(handle)));
    }

    /// Stops the runtime handle of every instance the broker ended.
    fn reap(&mut self) {
        let gone: Vec<InstanceId> = self
            .bound
            .keys()
            .filter(|id| !self.broker.is_live(**id))
            .copied()
            .collect();
        for id in gone {
            if let Some(handle) = self.bound.remove(&id) {
                self.stop(handle);
            }
        }
    }
}

/// The host's API on the broker of a [`PluginHost`]: every change [`Broker`] offers, and what
/// it shows through `Deref`, but never the broker itself, so it cannot be replaced under the
/// runtime's handles.
#[derive(Debug)]
pub struct Control<'a, D: Disk> {
    broker: &'a mut Broker<D>,
}

impl<D: Disk> Deref for Control<'_, D> {
    type Target = Broker<D>;

    fn deref(&self) -> &Broker<D> {
        self.broker
    }
}

impl<D: Disk> Control<'_, D> {
    /// [`Broker::install`].
    pub fn install(
        &mut self,
        installation: Installation,
        manifest: Manifest,
        code: Vec<u8>,
        now: Time,
    ) -> Result<Saved, HostError> {
        self.broker.install(installation, manifest, code, now)
    }

    /// [`Broker::update`].
    pub fn update(
        &mut self,
        installation: InstallationId,
        after: Installation,
        manifest: Manifest,
        code: Vec<u8>,
        now: Time,
    ) -> Result<Saved, HostError> {
        self.broker.update(installation, after, manifest, code, now)
    }

    /// [`Broker::uninstall`].
    pub fn uninstall(
        &mut self,
        installation: InstallationId,
        data: DataChoice,
        now: Time,
    ) -> Result<Saved, HostError> {
        self.broker.uninstall(installation, data, now)
    }

    /// [`Broker::give`].
    pub fn give(
        &mut self,
        holder: InstallationId,
        give: Give,
        now: Time,
    ) -> Result<Saved, HostError> {
        self.broker.give(holder, give, now)
    }

    /// [`Broker::revoke`].
    pub fn revoke(
        &mut self,
        holder: InstallationId,
        subject: &Subject,
        now: Time,
    ) -> Result<Saved, HostError> {
        self.broker.revoke(holder, subject, now)
    }

    /// [`Broker::confirm`].
    pub fn confirm(
        &mut self,
        holder: InstallationId,
        subject: &Subject,
        now: Time,
    ) -> Result<Saved, HostError> {
        self.broker.confirm(holder, subject, now)
    }

    /// [`Broker::decline`].
    pub fn decline(
        &mut self,
        holder: InstallationId,
        subject: &Subject,
        now: Time,
    ) -> Result<Saved, HostError> {
        self.broker.decline(holder, subject, now)
    }

    /// [`Broker::set_advanced`].
    pub fn set_advanced(
        &mut self,
        holder: InstallationId,
        on: bool,
        now: Time,
    ) -> Result<Saved, HostError> {
        self.broker.set_advanced(holder, on, now)
    }

    /// [`Broker::set_policy`].
    pub fn set_policy(&mut self, policy: Policy, now: Time) {
        self.broker.set_policy(policy, now);
    }

    /// [`Broker::set_trust`].
    pub fn set_trust(&mut self, trust: Trust, now: Time) {
        self.broker.set_trust(trust, now);
    }

    /// [`Broker::stop`].
    pub fn stop(&mut self, installation: InstallationId, now: Time) -> Result<(), HostError> {
        self.broker.stop(installation, now)
    }

    /// [`Broker::pause`].
    pub fn pause(&mut self, installation: InstallationId, now: Time) -> Result<(), HostError> {
        self.broker.pause(installation, now)
    }

    /// [`Broker::disable`].
    pub fn disable(&mut self, installation: InstallationId, now: Time) -> Result<(), HostError> {
        self.broker.disable(installation, now)
    }

    /// [`Broker::resume`].
    pub fn resume(&mut self, installation: InstallationId) -> Result<(), HostError> {
        self.broker.resume(installation)
    }

    /// [`Broker::data_problems`].
    pub fn data_problems(&mut self) -> Vec<crate::StoreError> {
        self.broker.data_problems()
    }
}
