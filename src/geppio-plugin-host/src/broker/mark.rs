//! What the host would show of one plugin, reduced to values to compare. The code that embeds the
//! host keeps the last ones and tells only what differs, without copying a log or an end:
//! [`PluginMark`] tells a screen of the plugin to look again, and [`Standing`] is what an area of it
//! goes by.

use geppio_fs::Disk;

use super::Broker;
use super::instance::InstanceId;
use super::registry::{Edition, Run};
use crate::identity::InstallationId;

/// Differs from an earlier one of the same plugin when its run state, its instance, its ends
/// or its log moved between the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PluginMark {
    run: Run,
    instance: Option<InstanceId>,
    ended: Option<InstanceId>,
    lines: u64,
}

/// What an area of a plugin goes by beside what the plugin draws there: small, and of all that the
/// plugin does by itself only its third failure moves it, so the interface keeps it and asks nobody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    /// Which edition of the plugin it is.
    pub edition: Edition,
    /// Whether it may run.
    pub run: Run,
    /// Whether it may have widgets now: it declares the permission, the person gave it, and the
    /// hosting app allows widgets and surfaces.
    pub widgets: bool,
}

impl<D: Disk> Broker<D> {
    /// The mark of every installed plugin.
    pub fn marks(&self) -> impl Iterator<Item = (InstallationId, PluginMark)> {
        self.registry.all().map(|plugin| {
            let id = plugin.installation.id();
            let mark = PluginMark {
                run: plugin.run,
                instance: plugin.instance,
                ended: self.ends(id).last().map(|end| end.instance),
                lines: self.logs.count(&plugin.installation),
            };
            (id, mark)
        })
    }

    /// The standing of every installed plugin, by installation: whether it may have widgets as of
    /// the last change of what it may do, or of the last tick when a grant ended by itself.
    pub fn standings(&self) -> impl Iterator<Item = (InstallationId, Standing)> {
        self.registry.all().map(|plugin| {
            let standing = Standing {
                edition: plugin.edition,
                run: plugin.run,
                widgets: plugin.widgets,
            };
            (plugin.installation.id(), standing)
        })
    }
}
