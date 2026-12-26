//! A plugin's named timers: at most `budget::DEFAULTS.timers()` (16) per installation; one
//! more is refused `budgetExceeded`/`timers`, and setting a name already set replaces it, except
//! that a plugin which starts and sets one with the numbers it has leaves it as it is.
//! The broker fires them at its tick, by the monotonic clock (a change of the time of day moves
//! none): a timer is authorized when it fires, and fires again no sooner than the minimum
//! interval (`DEFAULTS.timer_min_ms()`). One whose event nobody took, since a slow machine ended the
//! instance, is due again ([`Timers::again`]).

use std::collections::BTreeMap;

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::ReplyError;
use geppio_plugin_api::{Budget, Capability, Json, Name};

use super::caller_of;
use crate::authority::Permit;
use crate::identity::Installation;
use crate::time::Monotonic;

/// When a timer fires: `after_ms` from when it is set, then, if it repeats, every `every_ms`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wait {
    pub(crate) after_ms: u64,
    pub(crate) every_ms: Option<u64>,
}

/// One timer: when it is due next, and what it was set with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Timer {
    pub(crate) due: Monotonic,
    pub(crate) wait: Wait,
}

/// Every installation's timers.
#[derive(Debug, Default)]
pub(crate) struct Timers {
    tables: BTreeMap<Installation, BTreeMap<Name, Timer>>,
}

impl Timers {
    /// Whether `installation` may set a timer named `name`: one it has, or one more within
    /// its budget.
    pub(crate) fn fits(&self, installation: &Installation, name: &Name) -> Result<(), ReplyError> {
        let table = self.tables.get(installation);
        let count = table.map_or(0, BTreeMap::len) as u64;
        if table.is_some_and(|t| t.contains_key(name)) || count < DEFAULTS.timers() {
            Ok(())
        } else {
            Err(ReplyError::BudgetExceeded(Budget::Timers))
        }
    }

    /// Sets the timer `name`: from `now` it fires as `wait` says. While its plugin is `starting`,
    /// one that was set with the same numbers stays as it is, due when it was due: a module sets
    /// its timers each time it starts, and one that others start more often than its timer fires
    /// would never see it fire.
    pub(crate) fn set(
        &mut self,
        permit: Permit,
        name: Name,
        wait: Wait,
        starting: bool,
        now: Monotonic,
    ) -> Result<Json, ReplyError> {
        let installation = caller_of(&permit, Capability::Timer)?;
        self.fits(&installation, &name)?;
        let table = self.tables.entry(installation).or_default();
        let goes_on = starting && table.get(&name).is_some_and(|timer| timer.wait == wait);
        if !goes_on {
            let due = now.after(wait.after_ms);
            table.insert(name, Timer { due, wait });
        }
        Ok(Json::null())
    }

    /// Clears the timer `name`, also when absent.
    pub(crate) fn clear(&mut self, permit: Permit, name: &Name) -> Result<Json, ReplyError> {
        let installation = caller_of(&permit, Capability::Timer)?;
        if let Some(table) = self.tables.get_mut(&installation) {
            table.remove(name);
        }
        Ok(Json::null())
    }

    /// Clears every timer of `installation`.
    pub(crate) fn forget(&mut self, installation: &Installation) {
        self.tables.remove(installation);
    }

    /// `installation`'s timers due at `now`: the name of each, and what it was set with.
    pub(crate) fn due(&self, installation: &Installation, now: Monotonic) -> Vec<(Name, Wait)> {
        self.tables
            .get(installation)
            .into_iter()
            .flatten()
            .filter(|(_, timer)| timer.due <= now)
            .map(|(name, timer)| (name.clone(), timer.wait))
            .collect()
    }

    /// When the first of `installation`'s timers is due.
    pub(crate) fn first(&self, installation: &Installation) -> Option<Monotonic> {
        let table = self.tables.get(installation)?;
        table.values().map(|timer| timer.due).min()
    }

    /// The timer `name` fired at `now`: one that repeats is due again after its period, never
    /// sooner than the minimum interval from now; any other is gone.
    pub(crate) fn fired(&mut self, installation: &Installation, name: &Name, now: Monotonic) {
        let Some(table) = self.tables.get_mut(installation) else {
            return;
        };
        let Some(timer) = table.get_mut(name) else {
            return;
        };
        match timer.wait.every_ms {
            Some(every) => {
                let soonest = now.after(DEFAULTS.timer_min_ms());
                timer.due = timer.due.after(every).max(soonest);
            }
            None => {
                table.remove(name);
            }
        }
    }

    /// The event that the timer `name`, set with `wait`, fired left the instance untaken, and the
    /// timer is due again from `now` on: also one that fired its only time, while its plugin has no
    /// more timers than it may. One that repeated and is not there was cleared as the instance
    /// started, which leaves that event: it comes this once.
    pub(crate) fn again(
        &mut self,
        installation: &Installation,
        name: Name,
        wait: Wait,
        now: Monotonic,
    ) {
        if self.fits(installation, &name).is_ok() {
            let table = self.tables.entry(installation.clone()).or_default();
            let once = Wait {
                every_ms: None,
                ..wait
            };
            let timer = table.entry(name);
            timer
                .or_insert(Timer {
                    due: now,
                    wait: once,
                })
                .due = now;
        }
    }

    /// `installation`'s timers.
    #[cfg(test)]
    pub(crate) fn of(&self, installation: &Installation) -> impl Iterator<Item = (&Name, &Timer)> {
        self.tables.get(installation).into_iter().flatten()
    }
}
