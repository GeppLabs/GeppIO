//! The installed plugins the broker knows: each installation with its manifest, its code,
//! whether it may run, its recent failures and its running instance, if any. One installation
//! per plugin (publisher and id) and per installation id; a plugin finds another only through
//! an edge it declared, never by listing (no method lists plugins).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use geppio_plugin_api::{Manifest, PluginRef, Texts};

use super::instance::{InstanceId, Share};
use super::rate::{Pace, Tally};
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

/// An installed plugin as it is until its next update, whatever version its manifest names: each
/// installation and each update gives another one, and none comes back. What the interface says of
/// a plugin's files is about one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Edition(u64);

/// The numbers that name an [`Edition`] and an instance: none is given twice by the hosts that
/// share them. One host after another in the same process shares them, or what the interface
/// still holds of the first would name something of the second.
#[derive(Debug, Default)]
pub struct Numbers {
    editions: AtomicU64,
    instances: AtomicU64,
}

impl Numbers {
    /// The next number of `count`; `None` once every one was given.
    fn next(count: &AtomicU64) -> Option<u64> {
        let more = |given: u64| given.checked_add(1);
        let given = count.try_update(Ordering::Relaxed, Ordering::Relaxed, more);
        given.ok().and_then(more)
    }

    /// The number of a new instance; `None` once every one was given.
    pub(super) fn instance(&self) -> Option<u64> {
        Numbers::next(&self.instances)
    }

    /// Gives every number of an instance.
    #[cfg(test)]
    pub(super) fn give_every_instance(&self) {
        self.instances.store(u64::MAX, Ordering::Relaxed);
    }
}

/// An installed plugin.
#[derive(Debug)]
pub(crate) struct Plugin {
    pub(crate) installation: Installation,
    pub(crate) edition: Edition,
    pub(crate) manifest: Manifest,
    /// Its entry file's bytes, read once by the host.
    pub(crate) code: Arc<[u8]>,
    /// Its text tables, once the application gave them for this manifest.
    pub(crate) texts: Option<Arc<Texts>>,
    pub(crate) run: Run,
    /// When it failed lately, the oldest first.
    pub(crate) failures: VecDeque<Monotonic>,
    /// When an instance of it last ended because the machine was slow.
    pub(crate) slow: Option<Monotonic>,
    /// How many ended so in a row, since the last one that did not
    /// ([`Broker::end`](super::Broker::end)).
    pub(crate) slow_ends: u32,
    /// Whether it may have widgets, as the host last looked ([`Standing::widgets`]).
    ///
    /// [`Standing::widgets`]: super::Standing::widgets
    pub(crate) widgets: bool,
    /// Its running instance.
    pub(crate) instance: Option<InstanceId>,
    /// The computation of its instances in the time share's window.
    pub(crate) share: Share,
    /// The pace of its instances' requests, and what they owe.
    pub(crate) pace: Pace,
    /// Its answers that were too large for their callers, for its log.
    pub(crate) too_large: Tally,
}

/// The installed plugins, by installation id.
#[derive(Debug, Default)]
pub(crate) struct Registry {
    plugins: BTreeMap<InstallationId, Plugin>,
    pub(super) numbers: Arc<Numbers>,
}

impl Registry {
    /// Without a plugin yet, taking its numbers from `numbers`.
    pub(crate) fn new(numbers: Arc<Numbers>) -> Registry {
        Registry {
            plugins: BTreeMap::new(),
            numbers,
        }
    }

    /// An edition that no plugin had before.
    pub(crate) fn next_edition(&self) -> Edition {
        // One for each installation and each update: they do not run out.
        Edition(Numbers::next(&self.numbers.editions).unwrap_or(u64::MAX))
    }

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
            edition: self.next_edition(),
            manifest,
            code,
            texts: None,
            run: Run::Enabled,
            failures: VecDeque::new(),
            slow: None,
            slow_ends: 0,
            widgets: false,
            instance: None,
            share: Share::default(),
            pace: Pace::default(),
            too_large: Tally::default(),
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
