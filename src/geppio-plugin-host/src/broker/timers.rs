//! A plugin's requests about its timers, `timer.set` and `timer.clear`: what they change of the
//! timers it has ([`Timers`](crate::service::Timers)), and of the event one of them fired that
//! still waits for it.
//!
//! A plugin sleeps, and a timer that fires starts it: its module runs from the top and asks for
//! its timers as it does at every start, before it takes the event that started it. So what an
//! instance asks before it sent `started` says which timers the plugin wants, and undoes nothing
//! the clock brought: the event that waits stays, and a timer set as it was goes on. A module
//! that no longer wants a timer has no handler for its event either.

use geppio_fs::Disk;
use geppio_plugin_api::protocol::ReplyError;
use geppio_plugin_api::{Capability, Json, Name};

use super::Broker;
use super::dispatch::need_of;
use super::instance::InstanceId;
use crate::identity::Installation;
use crate::service::Wait;
use crate::time::Now;

impl<D: Disk> Broker<D> {
    /// `timer.set` of `instance`, which runs for `caller`. The event the timer fired, if it
    /// waits, stays, also after the start: setting a timer says when it fires next.
    pub(super) fn timer_set(
        &mut self,
        instance: InstanceId,
        caller: &Installation,
        name: Name,
        wait: Wait,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let (need, about) = need_of(Capability::Timer);
        let permit = self.gate(instance, need, about, now, |broker| {
            broker.timers.fits(caller, &name)
        })?;
        let starting = !self.has_started(instance);
        self.timers.set(permit, name, wait, starting, now.monotonic)
    }

    /// `timer.clear` of `instance`: once it started, the event the timer fired leaves too.
    pub(super) fn timer_clear(
        &mut self,
        instance: InstanceId,
        name: &Name,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let (need, about) = need_of(Capability::Timer);
        let permit = self.gate(instance, need, about, now, |_| Ok(()))?;
        if self.has_started(instance)
            && let Some(current) = self.instances.get_mut(&instance)
        {
            current.drop_timer(name);
        }
        self.timers.clear(permit, name)
    }

    /// Whether `instance` sent `started`.
    fn has_started(&self, instance: InstanceId) -> bool {
        self.instances
            .get(&instance)
            .is_some_and(|current| current.channel.started())
    }
}
