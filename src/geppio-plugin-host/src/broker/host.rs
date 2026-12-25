//! The host's API on the broker: installing, updating and uninstalling plugins, the person's
//! choices on grants and advanced modes, the hosting app's policy and workspace trust (the
//! person's controls over running plugins are `lifecycle.rs`'s, the tick `tick.rs`'s). No frame
//! reaches any of it: `Broker::dispatch` only spends grants.
//!
//! Every change is followed at once by a check of the calls and subscriptions in flight (what
//! no longer counts ends with `revoked`), then by a save of the grants file. The saves the
//! person asked for that take authority away (revoking, declining, turning advanced mode off,
//! uninstalling, an update that ended grants) wait for the disk, at most the setup's bound,
//! so they are on disk before the call returns or the caller learns they are not
//! ([`Saved::NotSaved`], also reported through the file's
//! [`Problems`](crate::grants_file::Problems)); the others are queued on the writer.

use std::sync::Arc;

use geppio_fs::Disk;
use geppio_plugin_api::{Capability, EndpointKey, Manifest, Scope, limits};

use super::{Broker, EndCause};
use crate::authority::{Policy, Trust};
use crate::error::HostError;
use crate::grant::{Ask, Lifetime, Subject, Update};
use crate::identity::{Installation, InstallationId};
use crate::time::Now;

/// What became of a change on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    /// Written: the file holds it.
    Written,
    /// Queued on the writer; a failure comes back through the file's problems.
    Queued,
    /// Nothing to write: what the file holds did not change.
    Unchanged,
    /// No grants file: kept for this run only.
    Memory,
    /// Not on disk: in effect for this run only.
    NotSaved(HostError),
}

/// What becomes of a plugin's own data when it is uninstalled. Its grants and advanced mode
/// never come back, whatever the choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataChoice {
    /// Kept (the default): the same plugin (publisher and id) installed again with the same
    /// installation id finds it; no other plugin ever does.
    Keep,
    /// Removed, as the person asked.
    Remove,
}

/// What the person grants, through a host-drawn screen.
#[derive(Clone, Debug)]
pub enum Give {
    /// A capability the plugin declares, of tier 1 to 3.
    Capability {
        /// The capability.
        capability: Capability,
        /// The scope the person chose within the declared one; `None` for the declared one.
        scope: Option<Scope>,
        /// How long.
        lifetime: Lifetime,
    },
    /// An edge to `key` of the installed plugin `provider`.
    Edge {
        /// The provider's installation.
        provider: InstallationId,
        /// The endpoint.
        key: EndpointKey,
        /// How long.
        lifetime: Lifetime,
    },
}

impl<D: Disk> Broker<D> {
    /// Installs a plugin with its code (its entry file's bytes, at most
    /// [`limits::BUNDLE_BYTES`]); the grants it holds
    /// or provides that its manifest no longer matches wait for the person
    /// ([`GrantStore::reconcile`](crate::GrantStore::reconcile)). Refused when its installation
    /// id was given to another plugin.
    pub fn install(
        &mut self,
        installation: Installation,
        manifest: Manifest,
        code: Vec<u8>,
        now: Now,
    ) -> Result<Saved, HostError> {
        if code.len() > limits::BUNDLE_BYTES {
            return Err(HostError::TooLarge);
        }
        if self
            .known
            .get(&installation.id())
            .is_some_and(|known| known != installation.plugin())
        {
            return Err(HostError::Installed);
        }
        self.registry
            .install(installation.clone(), manifest, Arc::from(code))?;
        self.known
            .insert(installation.id(), installation.plugin().clone());
        self.surfaces.renewed(installation.id());
        let ended = match self.registry.get(installation.id()) {
            Some(plugin) => self
                .grants
                .reconcile(&plugin.installation, &plugin.manifest, now.wall),
            None => Vec::new(),
        };
        self.recheck(now, &ended);
        Ok(self.save(false, now))
    }

    /// Updates the installed plugin `installation` to `after` (the same installation id; the
    /// publisher may differ) with `manifest` ([`GrantStore::update`](crate::GrantStore::update)).
    /// Its running instance ends, its queued events and timers are dropped, what it drew and set
    /// is cleared, and its text tables have to be given again; when the plugin's
    /// identity changed (another publisher), its log is forgotten too, and its own data, kept
    /// under the earlier identity, is left as it is (no installation finds it any more).
    pub fn update(
        &mut self,
        installation: InstallationId,
        after: Installation,
        manifest: Manifest,
        code: Vec<u8>,
        now: Now,
    ) -> Result<Saved, HostError> {
        if code.len() > limits::BUNDLE_BYTES {
            return Err(HostError::TooLarge);
        }
        let plugin = self.registry.get(installation).ok_or(HostError::Unknown)?;
        if after.plugin() != plugin.installation.plugin()
            && self.registry.by_ref(after.plugin()).is_some()
        {
            return Err(HostError::Installed);
        }
        let update = Update {
            before: &plugin.installation,
            after: &after,
            old: &plugin.manifest,
            new: &manifest,
        };
        let ended = self.grants.update(&update, now.wall)?;
        let before = plugin.installation.clone();
        if let Some(running) = plugin.instance {
            self.end(running, EndCause::Replaced, now);
        }
        self.events.forget(installation);
        self.timers.forget(&before);
        self.surfaces.clear(installation);
        self.surfaces.renewed(installation);
        // Its data stays where it is kept: another plugin never finds it, and only an uninstall
        // the person asked to remove it removes it.
        if before.plugin() != after.plugin() {
            self.logs.forget(&before);
            self.known.insert(installation, after.plugin().clone());
        }
        let edition = self.registry.next_edition();
        if let Some(plugin) = self.registry.get_mut(installation) {
            plugin.edition = edition;
            plugin.installation = after;
            plugin.manifest = manifest;
            plugin.code = Arc::from(code);
            plugin.texts = None;
            plugin.instance = None;
        }
        self.recheck(now, &ended);
        Ok(self.save(!ended.is_empty(), now))
    }

    /// Uninstalls `installation`: its instance ends, every grant it holds or provides ends,
    /// with its advanced mode ([`GrantStore::uninstall`](crate::GrantStore::uninstall)); its
    /// log, timers, events and the list of its ended instances are dropped, and its own data is
    /// kept or removed as `data` says.
    pub fn uninstall(
        &mut self,
        installation: InstallationId,
        data: DataChoice,
        now: Now,
    ) -> Result<Saved, HostError> {
        let instance = self
            .registry
            .get(installation)
            .ok_or(HostError::Unknown)?
            .instance;
        if let Some(running) = instance {
            self.end(running, EndCause::Replaced, now);
        }
        let plugin = self
            .registry
            .remove(installation)
            .ok_or(HostError::Unknown)?;
        let ended = self.grants.uninstall(&plugin.installation, now.wall);
        self.events.forget(installation);
        self.surfaces.forget(installation);
        self.timers.forget(&plugin.installation);
        if data == DataChoice::Remove {
            self.storage.forget(&plugin.installation);
        }
        self.logs.forget(&plugin.installation);
        self.ends.remove(&installation);
        self.recheck(now, &ended);
        Ok(self.save(true, now))
    }

    /// Gives `holder` the grant the person chose; refused, with nothing changed, for anything
    /// [`GrantStore::give`](crate::GrantStore::give) refuses, the hosting app's policy
    /// included.
    pub fn give(
        &mut self,
        holder: InstallationId,
        give: Give,
        now: Now,
    ) -> Result<Saved, HostError> {
        let plugin = self.registry.get(holder).ok_or(HostError::Unknown)?;
        let ask = match give {
            Give::Capability {
                capability,
                scope,
                lifetime,
            } => Ask::Capability {
                capability,
                scope,
                lifetime,
            },
            Give::Edge {
                provider,
                key,
                lifetime,
            } => {
                let target = self.registry.get(provider).ok_or(HostError::Unknown)?;
                Ask::Edge {
                    provider: &target.installation,
                    provider_manifest: &target.manifest,
                    key,
                    lifetime,
                }
            }
        };
        let (_, ended) = self
            .grants
            .give(&plugin.installation, &plugin.manifest, ask, now.wall)?;
        self.recheck(now, &ended);
        Ok(self.save(false, now))
    }

    /// Revokes `holder`'s grant for `subject`: what it allowed in flight ends with `revoked`.
    pub fn revoke(
        &mut self,
        holder: InstallationId,
        subject: &Subject,
        now: Now,
    ) -> Result<Saved, HostError> {
        let installation = self.installation(holder)?;
        let ended = self.grants.revoke(&installation, subject, now.wall)?;
        self.recheck(now, &ended);
        Ok(self.save(true, now))
    }

    /// Confirms `holder`'s grant for `subject` that waits, with what the manifests hold now.
    pub fn confirm(
        &mut self,
        holder: InstallationId,
        subject: &Subject,
        now: Now,
    ) -> Result<Saved, HostError> {
        let plugin = self.registry.get(holder).ok_or(HostError::Unknown)?;
        let provider = match subject {
            Subject::Edge(edge) => Some(
                &self
                    .registry
                    .get(edge.provider.id())
                    .ok_or(HostError::Unknown)?
                    .manifest,
            ),
            Subject::Capability(_) => None,
        };
        self.grants.confirm(
            &plugin.installation,
            &plugin.manifest,
            subject,
            provider,
            now.wall,
        )?;
        self.recheck(now, &[]);
        Ok(self.save(false, now))
    }

    /// Declines `holder`'s grant for `subject` that waits: it ends.
    pub fn decline(
        &mut self,
        holder: InstallationId,
        subject: &Subject,
        now: Now,
    ) -> Result<Saved, HostError> {
        let installation = self.installation(holder)?;
        let ended = self.grants.decline(&installation, subject, now.wall)?;
        self.recheck(now, &ended);
        Ok(self.save(true, now))
    }

    /// Turns `installation`'s advanced mode on (refused under a policy that forbids it) or
    /// off (every advanced grant ends).
    pub fn set_advanced(
        &mut self,
        installation: InstallationId,
        on: bool,
        now: Now,
    ) -> Result<Saved, HostError> {
        let installation = self.installation(installation)?;
        let ended = self.grants.set_advanced(&installation, on, now.wall)?;
        self.recheck(now, &ended);
        Ok(self.save(!on, now))
    }

    /// Sets the hosting app's policy: what it now forbids stops counting at once.
    pub fn set_policy(&mut self, policy: Policy, now: Now) {
        self.grants.set_policy(policy.clone());
        self.policy = policy;
        self.recheck(now, &[]);
    }

    /// Sets whether the workspace is trusted: what needs trust stops counting at once when it
    /// is not.
    pub fn set_trust(&mut self, trust: Trust, now: Now) {
        self.trust = trust;
        self.recheck(now, &[]);
    }

    fn installation(&self, id: InstallationId) -> Result<Installation, HostError> {
        self.registry
            .get(id)
            .map(|plugin| plugin.installation.clone())
            .ok_or(HostError::Unknown)
    }
}
