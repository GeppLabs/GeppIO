//! The host's API on the broker: installing, updating and uninstalling plugins, the person's
//! choices on grants and advanced modes, and the hosting app's policy (the
//! person's controls over running plugins are `lifecycle.rs`'s, the tick `tick.rs`'s; which
//! projects a plugin may see comes by a place of its own, [`ProjectViews`]). No frame
//! reaches any of it: `Broker::dispatch` only spends grants.
//!
//! [`ProjectViews`]: crate::projects::ProjectViews
//!
//! Every change is followed at once by a check of the calls and subscriptions in flight (what
//! no longer counts ends with `revoked`), then by a save of the grants file. The saves the
//! person asked for that take authority away (revoking, declining, turning advanced mode off,
//! uninstalling, an update that ended grants) wait for the disk, at most the setup's bound,
//! so they are on disk before the call returns or the caller learns they are not
//! ([`Saved::NotSaved`], also reported through the file's
//! [`Problems`](crate::grants_file::Problems)). So does allowing a program, which counts only once
//! the file has it: when it could not be written it is taken back, and the caller gets the error.
//! The others are queued on the writer.

use std::sync::Arc;

use geppio_fs::{Disk, FsError};
use geppio_plugin_api::{Capability, EndpointKey, Manifest, ProgramName, Scope, limits};

use super::{Broker, EndCause};
use crate::authority::Policy;
use crate::error::HostError;
use crate::grant::{Ask, Found, Lifetime, Subject, Update};
use crate::identity::{Installation, InstallationId};
use crate::time::Now;

/// What became of a change on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    /// Written: the file holds it.
    Written,
    /// Queued on the writer; a failure comes back through the file's problems.
    Queued,
    /// Nothing to write. In answer to a plugin installed anew, updated or uninstalled, or to its
    /// advanced mode turned off: the file holds the grants as they are now.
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
    /// One program the plugin asks for, until revoked.
    Program {
        /// Its name.
        name: ProgramName,
        /// What was found for it, as the person saw it.
        found: Found,
    },
}

impl<D: Disk> Broker<D> {
    /// Installs a plugin with its code (its entry file's bytes, at most [`limits::BUNDLE_BYTES`],
    /// shared with whoever holds them); the grants it holds
    /// or provides that its manifest no longer matches wait for the person
    /// ([`GrantStore::reconcile`](crate::GrantStore::reconcile)). Refused when its installation
    /// id was given to another plugin.
    pub fn install(
        &mut self,
        installation: Installation,
        manifest: Manifest,
        code: impl Into<Arc<[u8]>>,
        now: Now,
    ) -> Result<Saved, HostError> {
        self.add(installation, manifest, code.into(), now)?;
        Ok(self.save(false, now))
    }

    fn add(
        &mut self,
        installation: Installation,
        manifest: Manifest,
        code: Arc<[u8]>,
        now: Now,
    ) -> Result<(), HostError> {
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
            .install(installation.clone(), manifest, code)?;
        self.known
            .insert(installation.id(), installation.plugin().clone());
        self.absent.remove(&installation.id());
        self.surfaces.renewed(installation.id());
        let ended = match self.registry.get(installation.id()) {
            Some(plugin) => self
                .grants
                .reconcile(&plugin.installation, &plugin.manifest, now.wall),
            None => Vec::new(),
        };
        self.recheck(now, &ended);
        Ok(())
    }

    /// Once the plugins a host starts with are installed: takes out of the grants file what its
    /// load left out, waited for, and says whether it is gone, as [`Broker::install_new`] does.
    pub fn settle(&mut self, now: Now) -> Saved {
        if self.file.as_ref().is_some_and(|file| !file.was_read()) {
            return Saved::NotSaved(HostError::NotLoaded);
        }
        let saved = self.save(true, now);
        self.off_the_disk(saved)
    }

    /// Installs a plugin the person installs while the host runs, as [`Broker::install`] does the
    /// ones it starts with; and it starts with no grant and its advanced mode off, whatever the
    /// store still holds of it. The answer says whether the file holds nothing of it either: until
    /// it does ([`Saved::Written`], [`Saved::Unchanged`]), the plugin is to be new at the next
    /// start too.
    pub fn install_new(
        &mut self,
        installation: Installation,
        manifest: Manifest,
        code: impl Into<Arc<[u8]>>,
        now: Now,
    ) -> Result<Saved, HostError> {
        self.add(installation.clone(), manifest, code.into(), now)?;
        let ended = self.grants.uninstall(&installation, now.wall);
        self.recheck(now, &ended);
        let saved = self.save(true, now);
        Ok(self.off_the_disk(saved))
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
        code: impl Into<Arc<[u8]>>,
        now: Now,
    ) -> Result<Saved, HostError> {
        let code = code.into();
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
            self.projects.forget(&before);
            self.logs.forget(&before);
            self.known.insert(installation, after.plugin().clone());
        }
        let edition = self.registry.next_edition();
        if let Some(plugin) = self.registry.get_mut(installation) {
            plugin.edition = edition;
            plugin.installation = after;
            plugin.manifest = manifest;
            plugin.code = code;
            plugin.texts = None;
            plugin.instance = None;
        }
        self.recheck(now, &ended);
        let saved = self.save(!ended.is_empty(), now);
        Ok(self.off_the_disk(saved))
    }

    /// Uninstalls `installation`: its instance ends, every grant it holds or provides ends,
    /// with its advanced mode ([`GrantStore::uninstall`](crate::GrantStore::uninstall)); its
    /// log, timers, events and the list of its ended instances are dropped, it sees no project any
    /// more, nor does one that comes back in its place, and its own data is
    /// kept or removed as `data` says. One that was installed before and is not here now, since its
    /// files cannot be read, is uninstalled the same way. The removal of its data is queued after
    /// the save of the grants without it, so a process that ends in between leaves data nobody
    /// finds, and no grant. When the disk refuses that save, the file still holds its grants: the
    /// next start takes them out, since the plugin is not among those it knows.
    pub fn uninstall(
        &mut self,
        installation: InstallationId,
        data: DataChoice,
        now: Now,
    ) -> Result<Saved, HostError> {
        let instance = self.instance_of(installation);
        if let Some(running) = instance {
            self.end(running, EndCause::Replaced, now);
        }
        let here = self.registry.remove(installation);
        let owner = match here {
            Some(plugin) => plugin.installation,
            None => self
                .absent
                .remove(&installation)
                .ok_or(HostError::Unknown)?,
        };
        let ended = self.grants.uninstall(&owner, now.wall);
        self.projects.forget(&owner);
        self.events.forget(installation);
        self.surfaces.forget(installation);
        self.timers.forget(&owner);
        self.logs.forget(&owner);
        self.ends.remove(&installation);
        self.recheck(now, &ended);
        let saved = self.save(true, now);
        let saved = self.off_the_disk(saved);
        if data == DataChoice::Remove {
            if matches!(saved, Saved::NotSaved(_)) {
                // Not at the next tick: the writer works in order, and the grants go first.
                let _ = self.save(false, now);
            }
            self.storage.forget(&owner);
        }
        Ok(saved)
    }

    /// Gives `holder` the grant the person chose; refused, with nothing changed, for anything
    /// [`GrantStore::give`](crate::GrantStore::give) refuses, the hosting app's policy
    /// included. A program is given only when the grants file has it, within the setup's wait: it
    /// is taken back and the error returned otherwise, and one it had for the same name is gone.
    /// No frame is read before the answer, so nothing used it meanwhile. With a wait of zero, as
    /// the host leaves, no program is allowed, and one it had stays; without a file, it counts at
    /// once.
    pub fn give(
        &mut self,
        holder: InstallationId,
        give: Give,
        now: Now,
    ) -> Result<Saved, HostError> {
        let readers = self.readers(now);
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
            Give::Program { name, found } => Ask::Program { name, found },
        };
        let program = match &ask {
            Ask::Program { name, .. } => Some(Subject::Program(name.clone())),
            _ => None,
        };
        // It would be queued, and nothing would take it back if it failed.
        if program.is_some() && self.file.is_some() && self.save_bound.is_zero() {
            return Err(HostError::Disk(FsError::Unconfirmed));
        }
        let (_, ended) = self
            .grants
            .give(&plugin.installation, &plugin.manifest, ask, now.wall)?;
        self.recheck(now, &ended);
        self.now_read_projects(&readers, now);
        let saved = self.save(program.is_some(), now);
        if let (Some(program), Saved::NotSaved(error)) = (program, &saved) {
            // The next tick writes the file without it.
            let installation = self.installation(holder)?;
            let ended = self.grants.not_saved(&installation, &program, now.wall);
            self.recheck(now, &ended);
            return Err(error.clone());
        }
        Ok(saved)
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
        let readers = self.readers(now);
        let plugin = self.registry.get(holder).ok_or(HostError::Unknown)?;
        let provider = match subject {
            Subject::Edge(edge) => Some(
                &self
                    .registry
                    .get(edge.provider.id())
                    .ok_or(HostError::Unknown)?
                    .manifest,
            ),
            Subject::Capability(_) | Subject::Program(_) | Subject::Folder(_) => None,
        };
        self.grants.confirm(
            &plugin.installation,
            &plugin.manifest,
            subject,
            provider,
            now.wall,
        )?;
        self.recheck(now, &[]);
        self.now_read_projects(&readers, now);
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
        let saved = self.save(!on, now);
        Ok(if on { saved } else { self.off_the_disk(saved) })
    }

    /// Sets the hosting app's policy: what it now forbids stops counting at once.
    pub fn set_policy(&mut self, policy: Policy, now: Now) {
        let readers = self.readers(now);
        self.grants.set_policy(policy.clone());
        self.policy = policy;
        self.recheck(now, &[]);
        self.now_read_projects(&readers, now);
    }

    fn installation(&self, id: InstallationId) -> Result<Installation, HostError> {
        self.registry
            .get(id)
            .map(|plugin| plugin.installation.clone())
            .ok_or(HostError::Unknown)
    }
}
