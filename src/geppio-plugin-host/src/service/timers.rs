//! A plugin's named timers: at most `budget::DEFAULTS.timers()` (16) per installation; one
//! more is refused `budgetExceeded`/`timers`, and setting a name already set replaces it.
//! The broker fires them at its tick, by the monotonic clock (a change of the time of day moves
//! none): a timer is authorized when it fires, and fires again no sooner than the minimum
//! interval (`DEFAULTS.timer_min_ms()`).

use std::collections::BTreeMap;

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::ReplyError;
use geppio_plugin_api::{Budget, Capability, Json, Name};

use super::caller_of;
use crate::authority::Permit;
use crate::identity::Installation;
use crate::time::Monotonic;

/// One timer: when it is due next, and its period if it repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Timer {
    pub(crate) due: Monotonic,
    pub(crate) every: Option<u64>,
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

    /// Sets the timer `name`, due `after_ms` from `now` and then every `every_ms`.
    pub(crate) fn set(
        &mut self,
        permit: Permit,
        name: Name,
        after_ms: u64,
        every_ms: Option<u64>,
        now: Monotonic,
    ) -> Result<Json, ReplyError> {
        let installation = caller_of(&permit, Capability::Timer)?;
        self.fits(&installation, &name)?;
        let timer = Timer {
            due: now.after(after_ms),
            every: every_ms,
        };
        self.tables
            .entry(installation)
            .or_default()
            .insert(name, timer);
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

    /// The names of `installation`'s timers due at `now`.
    pub(crate) fn due(&self, installation: &Installation, now: Monotonic) -> Vec<Name> {
        self.tables
            .get(installation)
            .into_iter()
            .flatten()
            .filter(|(_, timer)| timer.due <= now)
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The timer `name` fired at `now`: one that repeats is due again after its period, never
    /// sooner than the minimum interval from now; any other is gone.
    pub(crate) fn fired(&mut self, installation: &Installation, name: &Name, now: Monotonic) {
        let Some(table) = self.tables.get_mut(installation) else {
            return;
        };
        match table.get(name).copied() {
            Some(Timer {
                due,
                every: Some(every),
            }) => {
                let next = due.after(every).max(now.after(DEFAULTS.timer_min_ms()));
                table.insert(
                    name.clone(),
                    Timer {
                        due: next,
                        every: Some(every),
                    },
                );
            }
            Some(_) => {
                table.remove(name);
            }
            None => {}
        }
    }

    /// `installation`'s timers.
    #[cfg(test)]
    pub(crate) fn of(&self, installation: &Installation) -> impl Iterator<Item = (&Name, &Timer)> {
        self.tables.get(installation).into_iter().flatten()
    }
}
