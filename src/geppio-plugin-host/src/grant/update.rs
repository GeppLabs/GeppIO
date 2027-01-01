//! What an update, a changed manifest found at load, and an uninstall do to grants.
//!
//! An update keeps a grant only for an item that is kept, item by item
//! ([`manifest::diff`](geppio_plugin_api::manifest::diff)), and only when the publisher is the
//! same:
//!
//! - an item removed, widened or added ends its grants (an added item cannot have had one; a
//!   grant found for it never came from the person), and so does any grant for an item the
//!   new manifest does not declare;
//! - an item whose purpose changed (a capability, a consumption, or an exposure) keeps its
//!   grants waiting for the person's confirmation: they count as not given until then, and
//!   every other grant of the plugin goes on. For an exposure, the grants that wait are those
//!   of its consumers for that endpoint of this installation, since each consumer's grant
//!   remembers the provider's purpose the person saw;
//! - a program is an item of its own. One whose purpose or variables changed waits as above; one
//!   more in the list takes nothing from the others, since it is to be asked for by itself;
//! - an item whose key changed (a version bump) is another item: removed and added;
//! - advanced mode is turned off when the update adds or widens a capability or a
//!   consumption, which ends every advanced grant;
//! - another publisher keeps nothing: every grant the installation holds or is the provider
//!   of ends, and its advanced mode is turned off.
//!
//! A manifest found changed at load, without the update ([`GrantStore::reconcile`]), keeps
//! every grant waiting whose remembered purposes or protection it no longer matches, or whose
//! item it no longer declares, so an item that comes back needs the person again.
//!
//! An uninstall ends every grant the installation holds or provides and its advanced mode;
//! nothing of them comes back with a later installation (see `identity.rs`).

use geppio_plugin_api::Manifest;
use geppio_plugin_api::manifest::{self, Item};

use super::store::about;
use super::{EndReason, Ended, Grant, GrantStore, Subject};
use crate::activity::Change;
use crate::error::HostError;
use crate::identity::Installation;
use crate::time::Time;

/// An update of one installation: its plugin before and after (the publisher may differ),
/// with both manifests.
#[derive(Clone, Copy, Debug)]
pub struct Update<'a> {
    /// The installation before.
    pub before: &'a Installation,
    /// The installation after: the same installation id.
    pub after: &'a Installation,
    /// The manifest before.
    pub old: &'a Manifest,
    /// The manifest after.
    pub new: &'a Manifest,
}

/// Whether `grant` is for `item` of `installation`: the installation's own capability or
/// consumption, or another plugin's edge to the installation's exposure.
fn concerns(grant: &Grant, installation: &Installation, item: &Item) -> bool {
    match (item, &grant.subject) {
        (Item::Capability(c), Subject::Capability(g)) => grant.holder == *installation && c == g,
        (Item::Consumption(provider, key), Subject::Edge(edge)) => {
            grant.holder == *installation && edge.provider.plugin() == provider && edge.key == *key
        }
        (Item::Program(name), Subject::Program(held)) => {
            grant.holder == *installation && name == held
        }
        (Item::Exposure(key), Subject::Edge(edge)) => {
            edge.provider == *installation && edge.key == *key
        }
        _ => false,
    }
}

/// Whether `grant`'s provider is `installation`.
fn provided_by(grant: &Grant, installation: &Installation) -> bool {
    matches!(&grant.subject, Subject::Edge(edge) if edge.provider == *installation)
}

impl GrantStore {
    /// Applies an update (see the module documentation).
    pub fn update(&mut self, update: &Update<'_>, now: Time) -> Result<Vec<Ended>, HostError> {
        let Update {
            before,
            after,
            old,
            new,
        } = *update;
        if before.id() != after.id() {
            return Err(HostError::OtherInstallation);
        }
        if old.id() != &before.plugin().id || new.id() != &after.plugin().id {
            return Err(HostError::OtherPlugin);
        }
        if before.plugin() != after.plugin() {
            let mut ended = self.remove_where(
                |grant| grant.holder == *before || provided_by(grant, before),
                EndReason::Update,
                now,
            );
            ended.extend(self.advanced_off(before, EndReason::Update, now));
            return Ok(ended);
        }
        let diff = manifest::diff(old, new);
        let mut ended = Vec::new();
        for item in diff.removed.iter().chain(&diff.widened).chain(&diff.added) {
            ended.extend(self.remove_where(
                |grant| concerns(grant, before, item),
                EndReason::Update,
                now,
            ));
        }
        ended.extend(self.remove_where(
            |grant| !declared(grant, before, new),
            EndReason::Update,
            now,
        ));
        for item in &diff.purpose_changed {
            ended.extend(self.wait(|grant| concerns(grant, before, item), now));
        }
        let widens = diff
            .widened
            .iter()
            .chain(&diff.added)
            .any(|item| matches!(item, Item::Capability(_) | Item::Consumption(..)));
        if widens {
            ended.extend(self.advanced_off(before, EndReason::Update, now));
        }
        Ok(ended)
    }

    /// Marks as waiting every grant of `installation`, or to it as a provider, that `manifest`
    /// no longer matches: its item is not declared, its remembered purposes are not the ones
    /// the manifest holds now, or (for an edge) the person approved it protected and the
    /// endpoint no longer is. The manifest changed while the host did not see an update.
    pub fn reconcile(
        &mut self,
        installation: &Installation,
        manifest: &Manifest,
        now: Time,
    ) -> Vec<Ended> {
        if manifest.id() != &installation.plugin().id {
            return Vec::new();
        }
        self.wait(|grant| outdated(grant, installation, manifest), now)
    }

    /// Marks the grants `pick` picks as waiting; those that did not wait already are returned
    /// and recorded.
    fn wait(&mut self, pick: impl Fn(&Grant) -> bool, now: Time) -> Vec<Ended> {
        let mut ended = Vec::new();
        let mut stored = false;
        for grant in self.grants.iter_mut() {
            if grant.waiting || !pick(grant) {
                continue;
            }
            grant.waiting = true;
            stored |= grant.lifetime.stored();
            ended.push(Ended {
                holder: grant.holder.clone(),
                subject: grant.subject.clone(),
                why: EndReason::Waiting,
            });
        }
        if stored {
            self.changed();
        }
        for each in &ended {
            self.record_change(each.holder.id(), about(&each.subject), Change::Waiting, now);
        }
        ended
    }

    /// Ends every grant `installation` holds or is the provider of, and forgets its advanced
    /// mode and its activity log: it was uninstalled.
    pub fn uninstall(&mut self, installation: &Installation, now: Time) -> Vec<Ended> {
        let ended = self.remove_where(
            |grant| grant.holder == *installation || provided_by(grant, installation),
            EndReason::Uninstalled,
            now,
        );
        if self.advanced.remove(installation) {
            self.changed();
        }
        self.forget_activity(installation.id());
        ended
    }
}

/// Whether `manifest`, `installation`'s, no longer matches what the person approved of
/// `grant` (see [`GrantStore::reconcile`]); `false` for a grant that does not concern it.
fn outdated(grant: &Grant, installation: &Installation, manifest: &Manifest) -> bool {
    match &grant.subject {
        Subject::Capability(capability) if grant.holder == *installation => manifest
            .declaration(*capability)
            .is_none_or(|declaration| *declaration.purpose() != grant.purpose),
        Subject::Program(name) if grant.holder == *installation => {
            manifest.program(name) != grant.program().map(|(asked, _)| asked)
        }
        // No manifest can ask for one yet.
        Subject::Folder(_) => grant.holder == *installation,
        Subject::Edge(edge) if grant.holder == *installation => manifest
            .consumption(edge.provider.plugin(), &edge.key)
            .is_none_or(|consumption| *consumption.purpose() != grant.purpose),
        Subject::Edge(edge) if edge.provider == *installation => {
            manifest.exposure(&edge.key).is_none_or(|exposure| {
                grant.exposure.as_ref() != Some(exposure.purpose())
                    || (grant.protected && !exposure.protected())
            })
        }
        _ => false,
    }
}

/// Whether `grant`'s item is still declared by `new`, the manifest of `installation`: its own
/// capability or consumption, or its exposure that another plugin consumes. Grants that do not
/// concern `installation` are kept.
fn declared(grant: &Grant, installation: &Installation, new: &Manifest) -> bool {
    match &grant.subject {
        Subject::Capability(capability) if grant.holder == *installation => {
            new.declaration(*capability).is_some()
        }
        Subject::Program(name) if grant.holder == *installation => new.program(name).is_some(),
        Subject::Folder(_) => grant.holder != *installation,
        Subject::Edge(edge) if grant.holder == *installation => {
            new.consumption(edge.provider.plugin(), &edge.key).is_some()
        }
        Subject::Edge(edge) if edge.provider == *installation => new.exposure(&edge.key).is_some(),
        _ => true,
    }
}
