//! The installed plugins the broker knows: each installation with its manifest, its code,
//! whether it may run, its recent failures and its running instance, if any. One installation
//! per plugin (publisher and id) and per installation id; a plugin finds another only through
//! an edge it declared, never by listing (no method lists plugins).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use geppio_plugin_api::{Manifest, PluginRef};

use super::instance::{InstanceId, Share};
use crate::error::HostError;
use crate::identity::{Installation, InstallationId};
use crate::time::Monotonic;

/// Whether an installed plugin may run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Run {
    /// It runs when something needs it (or at start-up, when its manifest says so).
    Enabled,
    /// The person paused it for this run of the host: nothing starts it until resumed.
    Paused,
    /// The person disabled it: nothing starts it until enabled again.
    Disabled,
    /// Three failures within ten minutes suspended it until the person resumes it.
    Suspended,
}

/// An installed plugin.
#[derive(Debug)]
pub(crate) struct Plugin {
    pub(crate) installation: Installation,
    pub(crate) manifest: Manifest,
    /// Its entry file's bytes, read once by the host.
    pub(crate) code: Arc<[u8]>,
    pub(crate) run: Run,
    /// When it failed lately, the oldest first.
    pub(crate) failures: VecDeque<Monotonic>,
    /// Its running instance.
    pub(crate) instance: Option<InstanceId>,
    /// The computation of its instances in the time share's window.
    pub(crate) share: Share,
}

/// The installed plugins, by installation id.
#[derive(Debug, Default)]
pub(crate) struct Registry {
    plugins: BTreeMap<InstallationId, Plugin>,
}

impl Registry {
    /// Adds a plugin; refused when its installation id, or its publisher and id, is taken, or
    /// the manifest is another plugin's.
    pub(crate) fn install(
        &mut self,
        installation: Installation,
        manifest: Manifest,
        code: Arc<[u8]>,
    ) -> Result<(), HostError> {
        if manifest.id() != &installation.plugin().id {
            return Err(HostError::OtherPlugin);
        }
        if self.plugins.contains_key(&installation.id())
            || self.by_ref(installation.plugin()).is_some()
        {
            return Err(HostError::Installed);
        }
        let plugin = Plugin {
            installation: installation.clone(),
            manifest,
            code,
            run: Run::Enabled,
            failures: VecDeque::new(),
            instance: None,
            share: Share::default(),
        };
        self.plugins.insert(installation.id(), plugin);
        Ok(())
    }

    pub(crate) fn get(&self, id: InstallationId) -> Option<&Plugin> {
        self.plugins.get(&id)
    }

    pub(crate) fn get_mut(&mut self, id: InstallationId) -> Option<&mut Plugin> {
        self.plugins.get_mut(&id)
    }

    /// The installed plugin with this publisher and id.
    pub(crate) fn by_ref(&self, plugin: &PluginRef) -> Option<&Plugin> {
        self.plugins
            .values()
            .find(|installed| installed.installation.plugin() == plugin)
    }

    pub(crate) fn remove(&mut self, id: InstallationId) -> Option<Plugin> {
        self.plugins.remove(&id)
    }

    /// Every installed plugin.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Plugin> {
        self.plugins.values()
    }

    /// Every installation id.
    pub(crate) fn ids(&self) -> Vec<InstallationId> {
        self.plugins.keys().copied().collect()
    }
}
