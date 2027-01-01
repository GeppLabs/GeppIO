//! [`GrantStore`]: every grant and advanced mode of every installation, with each
//! installation's activity log. Its changing methods are the host's API for the person's
//! choices (give, revoke, confirm, decline, advanced mode on or off) and for the host's own
//! events (expiry, the end of a run, an update, an uninstall, a load); no protocol message
//! reaches them. A plugin's use of a grant only spends it, through
//! [`authorize`](crate::authority::authorize).
//!
//! Each method that makes a grant stop counting returns it as [`Ended`], so the broker can end
//! what it allowed in flight; each change is recorded in the holder's activity log.

use std::collections::BTreeSet;

use geppio_plugin_api::scope::ScopeKind;
use geppio_plugin_api::{
    Capability, Declaration, EndpointKey, LocalText, Manifest, Program, ProgramName, Scope, Tier,
};

use super::{EndReason, Ended, Found, Grant, GrantId, Lifetime, Source, Subject, Thing};
use crate::activity::{About, Activity, ActivityLog, Change, ChangeEntry, Verdict};
use crate::authority::Policy;
use crate::error::HostError;
use crate::identity::{Installation, InstallationId};
use crate::time::Time;

/// The most stored grants (until revoked), every installation together: what the grants
/// file holds within its limit.
pub const MAX_GRANTS: usize = 1_024;
/// The most programs allowed at once, every installation together.
pub const MAX_PROGRAMS: usize = 64;
/// The most folders allowed at once, every installation together.
pub const MAX_FOLDERS: usize = 64;
/// The most installations whose advanced mode is on at once.
pub const MAX_ADVANCED: usize = 256;

/// What the person grants, through a host-drawn screen.
#[derive(Clone, Debug)]
pub enum Ask<'a> {
    /// A capability the plugin declares, of tier 1 to 3; not one whose scope is allowed one by one.
    Capability {
        /// The capability.
        capability: Capability,
        /// The scope the person chose, within the declared one; `None` for the declared one.
        /// Only for a capability with a scope.
        scope: Option<Scope>,
        /// How long.
        lifetime: Lifetime,
    },
    /// An edge: the plugin consumes `key` of `provider`, which exposes it.
    Edge {
        /// The provider's installation.
        provider: &'a Installation,
        /// The provider's manifest.
        provider_manifest: &'a Manifest,
        /// The endpoint.
        key: EndpointKey,
        /// How long.
        lifetime: Lifetime,
    },
    /// One program the plugin asks for, until revoked.
    Program {
        /// Its name.
        name: ProgramName,
        /// What was found for it, as the person saw it.
        found: Found,
    },
}

/// Every grant and advanced mode, and the activity logs (see the module documentation). It
/// cannot be copied, so no second store can answer with grants the first one ended:
///
/// ```compile_fail
/// let store = geppio_plugin_host::GrantStore::new();
/// let copy = store.clone();
/// ```
#[derive(Debug)]
pub struct GrantStore {
    pub(super) grants: Vec<Grant>,
    pub(super) advanced: BTreeSet<Installation>,
    activity: Activity,
    policy: Policy,
    next: u64,
    revision: u64,
    /// Whether a grant for once was spent since [`GrantStore::take_spent`].
    spent: bool,
}

/// What the person chose, checked against the manifests.
struct Chosen {
    subject: Subject,
    scope: Option<Scope>,
    thing: Option<Box<Thing>>,
    current: Current,
}

/// What the manifests hold now for a grant's subject: what the person sees of it.
pub(super) struct Current {
    pub(super) purpose: LocalText,
    pub(super) exposure: Option<LocalText>,
    pub(super) protected: bool,
}

impl Default for GrantStore {
    fn default() -> GrantStore {
        GrantStore::new()
    }
}

impl GrantStore {
    /// The revision of every store as it was made or read, before anything changed it: what the
    /// grants file holds of it.
    pub(crate) const AS_READ: u64 = 0;

    /// An empty store: no grant, every advanced mode off. Nothing is forbidden in it until the
    /// broker takes it, which sets the hosting app's policy ([`GrantStore::set_policy`]).
    pub fn new() -> GrantStore {
        GrantStore {
            grants: Vec::new(),
            advanced: BTreeSet::new(),
            activity: Activity::default(),
            policy: Policy::open(),
            next: 0,
            revision: GrantStore::AS_READ,
            spent: false,
        }
    }

    /// A store holding what the grants file held.
    pub(crate) fn restore(advanced: BTreeSet<Installation>, grants: Vec<Grant>) -> GrantStore {
        let mut store = GrantStore {
            advanced,
            ..GrantStore::new()
        };
        for mut grant in grants {
            grant.id = store.next_id();
            store.grants.push(grant);
        }
        store
    }

    fn next_id(&mut self) -> GrantId {
        self.next = self.next.saturating_add(1);
        GrantId(self.next)
    }

    /// A number that changes whenever what the grants file holds changes: the caller writes
    /// the file when it moved.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// Whether `installation`'s advanced mode is on.
    pub fn advanced(&self, installation: &Installation) -> bool {
        self.advanced.contains(installation)
    }

    /// The installations whose advanced mode is on.
    pub fn advanced_modes(&self) -> impl Iterator<Item = &Installation> {
        self.advanced.iter()
    }

    /// Every grant, in the order given.
    pub fn grants(&self) -> impl Iterator<Item = &Grant> {
        self.grants.iter()
    }

    /// `holder`'s grants.
    pub fn grants_of<'a>(&'a self, holder: &'a Installation) -> impl Iterator<Item = &'a Grant> {
        self.grants
            .iter()
            .filter(move |grant| grant.holder == *holder)
    }

    /// `holder`'s grant for `subject`, waiting or not, expired or not.
    pub fn find(&self, holder: &Installation, subject: &Subject) -> Option<&Grant> {
        self.grants
            .iter()
            .find(|grant| grant.holder == *holder && grant.subject == *subject)
    }

    /// `holder`'s grant for the edge to `key` of `provider`, waiting or not, expired or not.
    pub fn find_edge(
        &self,
        holder: &Installation,
        provider: &Installation,
        key: &EndpointKey,
    ) -> Option<&Grant> {
        self.grants.iter().find(|grant| {
            grant.holder == *holder
                && matches!(&grant.subject, Subject::Edge(edge)
                    if edge.provider == *provider && edge.key == *key)
        })
    }

    fn position(&self, holder: &Installation, subject: &Subject) -> Option<usize> {
        self.grants
            .iter()
            .position(|grant| grant.holder == *holder && grant.subject == *subject)
    }

    /// `installation`'s activity log, if anything was recorded for it.
    pub fn activity(&self, installation: InstallationId) -> Option<&ActivityLog> {
        self.activity.log(installation)
    }

    /// Records a host change about `about` in `installation`'s activity log.
    pub(crate) fn record_change(
        &mut self,
        installation: InstallationId,
        about: About,
        change: Change,
        at: Time,
    ) {
        self.activity
            .change(installation, ChangeEntry { at, about, change });
    }

    /// Records the broker's decision about a request in `installation`'s activity log.
    pub(crate) fn record_decision(
        &mut self,
        installation: InstallationId,
        about: About,
        verdict: Verdict,
        at: Time,
    ) {
        self.activity.decision(installation, at, about, verdict);
    }

    /// The hosting app's policy, which [`GrantStore::give`] and
    /// [`GrantStore::set_advanced`] keep to: nothing it forbids is given or turned on. Not for
    /// other crates: that of a new store is open, and an open one is to be asked for by name.
    pub(crate) fn policy(&self) -> &Policy {
        &self.policy
    }

    /// Sets the hosting app's policy. Grants already given that it now forbids stay stored
    /// and count for nothing while it forbids them (the decision checks the policy too), until a
    /// load of the file under such a policy drops them ([`GrantStore::retain_allowed`]).
    pub fn set_policy(&mut self, policy: Policy) {
        self.policy = policy;
    }

    pub(super) fn forget_activity(&mut self, installation: InstallationId) {
        self.activity.forget(installation);
    }

    /// Gives the grant the person chose to `holder`, whose manifest is `manifest`; it replaces
    /// a grant `holder` had for the same subject. Refused before any change when the item is
    /// not declared (an edge: on both sides), is built in, has a scope outside the declared
    /// one, is advanced while the mode is off, is something the hosting app's policy forbids
    /// ([`HostError::Policy`]), would not fit the grants file, or is the whole of a capability
    /// whose scope is allowed one by one ([`HostError::OneByOne`]). What ended is a grant it
    /// replaced that allowed something this one does not ([`EndReason::Replaced`]).
    pub fn give(
        &mut self,
        holder: &Installation,
        manifest: &Manifest,
        ask: Ask<'_>,
        now: Time,
    ) -> Result<(GrantId, Vec<Ended>), HostError> {
        if manifest.id() != &holder.plugin().id {
            return Err(HostError::OtherPlugin);
        }
        let lifetime = match &ask {
            Ask::Capability { lifetime, .. } | Ask::Edge { lifetime, .. } => *lifetime,
            Ask::Program { .. } => Lifetime::UntilRevoked,
        };
        let Chosen {
            subject,
            scope,
            thing,
            current,
        } = self.seen(holder, manifest, ask)?;
        if !self.policy.allows_subject(&subject) {
            return Err(HostError::Policy);
        }
        let replaced = self.position(holder, &subject);
        let replaces_stored = replaced
            .and_then(|index| self.grants.get(index))
            .is_some_and(|grant| grant.lifetime.stored());
        let (place, room) = subject.place();
        let beside = |g: &&Grant| g.lifetime.stored() && g.subject.place().0 == place;
        let stored = self.grants.iter().filter(beside).count();
        if lifetime.stored() && !replaces_stored && stored >= room {
            return Err(HostError::TooMany);
        }
        let mut ended = Vec::new();
        if let Some(index) = replaced {
            let old = self.grants.remove(index);
            let narrowed = match (&old.scope, &scope) {
                (Some(old), Some(new)) => !old.within(new),
                _ => false,
            };
            if narrowed || old.thing != thing {
                ended.push(Ended {
                    holder: old.holder,
                    subject: old.subject,
                    why: EndReason::Replaced,
                });
            }
        }
        let id = self.next_id();
        let about = about(&subject);
        self.grants.push(Grant {
            id,
            holder: holder.clone(),
            subject,
            scope,
            thing,
            purpose: current.purpose,
            exposure: current.exposure,
            protected: current.protected,
            lifetime,
            source: Source::Person,
            given: now,
            used: now,
            noted: now,
            waiting: false,
        });
        if lifetime.stored() || replaces_stored {
            self.changed();
        }
        self.record_change(holder.id(), about, Change::Given(lifetime), now);
        Ok((id, ended))
    }

    /// What the person sees of `ask`, checked against the manifests: its subject, scope,
    /// purposes and, for an edge, whether the endpoint is protected.
    fn seen(
        &self,
        holder: &Installation,
        manifest: &Manifest,
        ask: Ask<'_>,
    ) -> Result<Chosen, HostError> {
        match ask {
            Ask::Capability {
                capability, scope, ..
            } => {
                if capability.implicit() {
                    return Err(HostError::Implicit);
                }
                if capability.one_by_one() {
                    return Err(HostError::OneByOne);
                }
                let declaration = manifest
                    .declaration(capability)
                    .ok_or(HostError::NotDeclared)?;
                let scope = match (capability.scope_kind(), scope, declaration.scope()) {
                    (ScopeKind::None, None, _) => None,
                    (ScopeKind::None, Some(_), _) => return Err(HostError::ScopeNotAllowed),
                    (_, None, Some(declared)) => Some(declared.clone()),
                    (_, Some(asked), Some(declared)) if asked.within(declared) => Some(asked),
                    (_, Some(_), Some(_)) => return Err(HostError::ScopeOutside),
                    (_, _, None) => return Err(HostError::NotDeclared),
                };
                if capability.tier() == Tier::Advanced && !self.advanced(holder) {
                    return Err(HostError::AdvancedOff);
                }
                let subject = Subject::Capability(capability);
                Ok(Chosen {
                    current: current(manifest, &subject, None)?,
                    subject,
                    scope,
                    thing: None,
                })
            }
            Ask::Edge {
                provider,
                provider_manifest,
                key,
                ..
            } => {
                if provider.id() == holder.id() || provider.plugin().id == holder.plugin().id {
                    return Err(HostError::SelfEdge);
                }
                let subject = Subject::Edge(super::Edge {
                    provider: provider.clone(),
                    key,
                });
                Ok(Chosen {
                    current: current(manifest, &subject, Some(provider_manifest))?,
                    subject,
                    scope: None,
                    thing: None,
                })
            }
            Ask::Program { name, found } => {
                let asked = asks_for(holder, manifest, &name).ok_or(HostError::NotDeclared)?;
                if !self.advanced(holder) {
                    return Err(HostError::AdvancedOff);
                }
                let subject = Subject::Program(name);
                Ok(Chosen {
                    current: current(manifest, &subject, None)?,
                    subject,
                    scope: None,
                    thing: Some(Box::new(Thing::Program(asked.clone(), found))),
                })
            }
        }
    }

    /// Ends `holder`'s grant for `subject`, waiting or not.
    pub fn revoke(
        &mut self,
        holder: &Installation,
        subject: &Subject,
        now: Time,
    ) -> Result<Vec<Ended>, HostError> {
        if self.position(holder, subject).is_none() {
            return Err(HostError::NoGrant);
        }
        Ok(self.remove_where(
            |grant| grant.holder == *holder && grant.subject == *subject,
            EndReason::Revoked,
            now,
        ))
    }

    /// Ends `holder`'s grant for `subject`, which the grants file did not take.
    pub(crate) fn not_saved(
        &mut self,
        holder: &Installation,
        subject: &Subject,
        now: Time,
    ) -> Vec<Ended> {
        self.remove_where(
            |grant| grant.holder == *holder && grant.subject == *subject,
            EndReason::NotSaved,
            now,
        )
    }

    /// Restores a grant that waits for a confirmation, with what the manifests hold now (the
    /// purposes and, for an edge, whether the endpoint is protected): `manifest` is
    /// `holder`'s, `provider_manifest` the provider's for an edge. Refused while the item is
    /// not declared (an edge: on both sides), and for a program or a folder, which only a new
    /// question allows again ([`HostError::OneByOne`]).
    pub fn confirm(
        &mut self,
        holder: &Installation,
        manifest: &Manifest,
        subject: &Subject,
        provider_manifest: Option<&Manifest>,
        now: Time,
    ) -> Result<(), HostError> {
        if manifest.id() != &holder.plugin().id {
            return Err(HostError::OtherPlugin);
        }
        let index = self.position(holder, subject).ok_or(HostError::NoGrant)?;
        if !self.grants.get(index).is_some_and(|grant| grant.waiting) {
            return Err(HostError::NotWaiting);
        }
        if matches!(subject, Subject::Program(_) | Subject::Folder(_)) {
            return Err(HostError::OneByOne);
        }
        let current = current(manifest, subject, provider_manifest)?;
        let Some(grant) = self.grants.get_mut(index) else {
            return Err(HostError::NoGrant);
        };
        grant.purpose = current.purpose;
        grant.exposure = current.exposure;
        grant.protected = current.protected;
        grant.waiting = false;
        let stored = grant.lifetime.stored();
        if stored {
            self.changed();
        }
        self.record_change(holder.id(), about(subject), Change::Confirmed, now);
        Ok(())
    }

    /// Ends a grant that waits for a confirmation: the person declined the change.
    pub fn decline(
        &mut self,
        holder: &Installation,
        subject: &Subject,
        now: Time,
    ) -> Result<Vec<Ended>, HostError> {
        let grant = self.find(holder, subject).ok_or(HostError::NoGrant)?;
        if !grant.waiting {
            return Err(HostError::NotWaiting);
        }
        Ok(self.remove_where(
            |grant| grant.holder == *holder && grant.subject == *subject,
            EndReason::Declined,
            now,
        ))
    }

    /// Records a use of the grant `id` at `now`: a grant for once is gone; any other's last
    /// use is `now` (a change to write once it moved a day from what was last counted).
    /// Refused, with nothing changed, for a grant that does not exist, waits or has expired:
    /// a use never revives a grant. Only [`authorize`](crate::authority::authorize) spends.
    pub(crate) fn spend(&mut self, id: GrantId, now: Time) -> Result<(), HostError> {
        let index = self
            .grants
            .iter()
            .position(|grant| grant.id == id)
            .ok_or(HostError::NoGrant)?;
        let Some(grant) = self.grants.get_mut(index) else {
            return Err(HostError::NoGrant);
        };
        if grant.waiting {
            return Err(HostError::Waiting);
        }
        if grant.expired(now) {
            return Err(HostError::Expired);
        }
        if grant.lifetime == Lifetime::Once {
            self.grants.remove(index);
            self.spent = true;
            return Ok(());
        }
        grant.used = now;
        let moved = now.since(grant.noted).max(grant.noted.since(now));
        if grant.lifetime.stored() && moved >= crate::time::DAY {
            grant.noted = now;
            self.changed();
        }
        Ok(())
    }

    /// Whether a grant for once was spent since the last call: what it alone allowed is over.
    pub(crate) fn take_spent(&mut self) -> bool {
        std::mem::take(&mut self.spent)
    }

    /// The same, without taking it.
    pub(crate) fn has_spent(&self) -> bool {
        self.spent
    }

    /// Removes every grant `remove` picks, records why in each holder's log and returns them.
    pub(super) fn remove_where(
        &mut self,
        remove: impl Fn(&Grant) -> bool,
        why: EndReason,
        now: Time,
    ) -> Vec<Ended> {
        let (gone, kept): (Vec<Grant>, Vec<Grant>) = std::mem::take(&mut self.grants)
            .into_iter()
            .partition(|grant| remove(grant));
        self.grants = kept;
        if gone.iter().any(|grant| grant.lifetime.stored()) {
            self.changed();
        }
        let mut ended = Vec::with_capacity(gone.len());
        for grant in gone {
            self.record_change(
                grant.holder.id(),
                about(&grant.subject),
                Change::Ended(why),
                now,
            );
            ended.push(Ended {
                holder: grant.holder,
                subject: grant.subject,
                why,
            });
        }
        ended
    }
}

/// What an activity entry about `subject` names.
pub(super) fn about(subject: &Subject) -> About {
    match subject {
        Subject::Capability(capability) => About::Capability(*capability),
        Subject::Edge(edge) => About::Edge {
            provider: edge.provider.plugin().clone(),
            key: edge.key.clone(),
        },
        Subject::Program(name) => About::Program(name.clone()),
        Subject::Folder(name) => About::Folder(name.clone()),
    }
}

/// The program `name` that `holder`, whose manifest is `manifest`, may ask for: only a plugin of
/// GeppIO's own table asks for any, whatever a manifest says.
pub(crate) fn asks_for<'a>(
    holder: &Installation,
    manifest: &'a Manifest,
    name: &ProgramName,
) -> Option<&'a Program> {
    let official = holder.plugin().publisher.is_official();
    manifest.program(name).filter(|_| official)
}

/// What the manifests hold now for `subject`: the capability's or the program's purpose, or for an
/// edge the consumer's and the provider's purposes and whether the endpoint is protected. Refused
/// when the item is not declared (an edge: on both sides) or a manifest is another plugin's.
pub(super) fn current(
    manifest: &Manifest,
    subject: &Subject,
    provider_manifest: Option<&Manifest>,
) -> Result<Current, HostError> {
    let own = |purpose: Option<&LocalText>| {
        purpose
            .map(|purpose| Current {
                purpose: purpose.clone(),
                exposure: None,
                protected: false,
            })
            .ok_or(HostError::NotDeclared)
    };
    match subject {
        Subject::Capability(capability) => {
            own(manifest.declaration(*capability).map(Declaration::purpose))
        }
        Subject::Program(name) => own(manifest.program(name).map(Program::purpose)),
        // No manifest can ask for one yet.
        Subject::Folder(_) => Err(HostError::NotDeclared),
        Subject::Edge(edge) => {
            let provider_manifest = provider_manifest.ok_or(HostError::NotDeclared)?;
            if provider_manifest.id() != &edge.provider.plugin().id {
                return Err(HostError::OtherPlugin);
            }
            let consumption = manifest
                .consumption(edge.provider.plugin(), &edge.key)
                .ok_or(HostError::NotDeclared)?;
            let exposure = provider_manifest
                .exposure(&edge.key)
                .ok_or(HostError::NotDeclared)?;
            Ok(Current {
                purpose: consumption.purpose().clone(),
                exposure: Some(exposure.purpose().clone()),
                protected: exposure.protected(),
            })
        }
    }
}
