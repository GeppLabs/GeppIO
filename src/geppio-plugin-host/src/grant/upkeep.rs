//! The store's upkeep: advanced modes, expiry and the clock, the end of a run, and what a load
//! leaves out: the installations it finds no longer installed, and what the policy forbids.
//!
//! **Times and a clock that moves.** A grant's `given` and `used` come from the caller's
//! clock. A time later than now (a clock set back since, or a forged file) is brought back to
//! now when the store is loaded and at every [`GrantStore::expire`], so no time in the future
//! keeps a grant alive: after a clock was set back, expiry fails open by at most the size of
//! the step back. A clock that jumped forward makes grants unused for their span, counted on
//! the new clock, expire at the next [`GrantStore::expire`]; those are gone, even if the clock
//! comes back.

use geppio_plugin_api::Tier;

use super::{EndReason, Ended, GrantStore, MAX_ADVANCED, Subject};
use crate::activity::{About, Change};
use crate::authority::Policy;
use crate::error::HostError;
use crate::identity::Installation;
use crate::time::Time;

impl GrantStore {
    /// Turns `installation`'s advanced mode on or off. On grants nothing by itself, and is
    /// refused while the hosting app's policy forbids advanced capabilities
    /// ([`HostError::Policy`]); off ends every advanced (tier 3) grant it holds.
    pub fn set_advanced(
        &mut self,
        installation: &Installation,
        on: bool,
        now: Time,
    ) -> Result<Vec<Ended>, HostError> {
        if on {
            if !self.policy().allows_advanced() {
                return Err(HostError::Policy);
            }
            if self.advanced(installation) {
                return Ok(Vec::new());
            }
            if self.advanced.len() >= MAX_ADVANCED {
                return Err(HostError::TooMany);
            }
            self.advanced.insert(installation.clone());
            self.changed();
            self.record_change(installation.id(), About::AdvancedMode, Change::On, now);
            return Ok(Vec::new());
        }
        Ok(self.advanced_off(installation, EndReason::AdvancedOff, now))
    }

    /// Turns the mode off and ends the advanced grants, each for `why`.
    pub(super) fn advanced_off(
        &mut self,
        installation: &Installation,
        why: EndReason,
        now: Time,
    ) -> Vec<Ended> {
        let ended = self.remove_where(
            |grant| grant.holder == *installation && grant.subject.tier() == Tier::Advanced,
            why,
            now,
        );
        if self.advanced.remove(installation) {
            self.changed();
            self.record_change(installation.id(), About::AdvancedMode, Change::Off, now);
        }
        ended
    }

    /// Brings every time later than `now` back to `now` (see the module documentation).
    pub(crate) fn clamp_times(&mut self, now: Time) {
        let mut stored = false;
        for grant in &mut self.grants {
            if grant.given > now || grant.used > now {
                grant.given = grant.given.min(now);
                grant.used = grant.used.min(now);
                grant.noted = grant.used;
                stored |= grant.lifetime.stored();
            }
        }
        if stored {
            self.changed();
        }
    }

    /// Ends every grant unused for longer than its tier allows at `now`, after bringing every
    /// time in the future back to `now`.
    pub fn expire(&mut self, now: Time) -> Vec<Ended> {
        self.clamp_times(now);
        // The host asks at each tick, and nearly always there is none.
        if !self.grants.iter().any(|grant| grant.expired(now)) {
            return Vec::new();
        }
        self.remove_where(|grant| grant.expired(now), EndReason::Expired, now)
    }

    /// Ends every grant given for the session or once: the host's run ends.
    pub fn end_session(&mut self, now: Time) -> Vec<Ended> {
        self.remove_where(
            |grant| !grant.lifetime.stored(),
            EndReason::SessionEnded,
            now,
        )
    }

    /// Keeps only what concerns `installed`, the plugins installed before the start: a grant
    /// whose holder or provider is not one of them ends, an advanced mode of one that is not
    /// is forgotten, and so is its activity. A plugin installed again therefore starts with no
    /// grant and its mode off, whatever id its installation has.
    pub fn retain_installed(&mut self, installed: &[Installation], now: Time) -> Vec<Ended> {
        let here = |installation: &Installation| installed.contains(installation);
        let gone: Vec<Installation> = self
            .grants
            .iter()
            .flat_map(|grant| {
                let provider = match &grant.subject {
                    Subject::Edge(edge) => Some(&edge.provider),
                    Subject::Capability(_) | Subject::Program(_) | Subject::Folder(_) => None,
                };
                core::iter::once(&grant.holder).chain(provider)
            })
            .chain(self.advanced.iter())
            .filter(|installation| !here(installation))
            .cloned()
            .collect();
        let ended = self.remove_where(
            |grant| {
                !here(&grant.holder)
                    || matches!(&grant.subject, Subject::Edge(edge) if !here(&edge.provider))
            },
            EndReason::Uninstalled,
            now,
        );
        let before = self.advanced.len();
        self.advanced.retain(|installation| here(installation));
        if self.advanced.len() != before {
            self.changed();
        }
        for installation in gone {
            // The log is kept by installation id: never forget one an installed plugin has.
            if !installed.iter().any(|kept| kept.id() == installation.id()) {
                self.forget_activity(installation.id());
            }
        }
        ended
    }

    /// Keeps only what `policy` lets plugins have: every grant it forbids ends, and where it
    /// forbids advanced capabilities every advanced mode is off. For a store as it was read: what
    /// the file holds that the application of the moment lets nobody give is not there when a
    /// later one does.
    pub fn retain_allowed(&mut self, policy: &Policy, now: Time) -> Vec<Ended> {
        let ended = self.remove_where(
            |grant| !policy.allows_subject(&grant.subject),
            EndReason::Policy,
            now,
        );
        if !policy.allows_advanced() {
            for installation in std::mem::take(&mut self.advanced) {
                self.changed();
                self.record_change(installation.id(), About::AdvancedMode, Change::Off, now);
            }
        }
        ended
    }
}
