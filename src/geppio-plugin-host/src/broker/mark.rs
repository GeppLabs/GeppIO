//! What the host's screens would show of one plugin, reduced to a value to compare
//! ([`PluginMark`]): the code that embeds the host keeps the last one and tells a screen to
//! look again only when it differs, without copying a log or an end.

use geppio_fs::Disk;

use super::Broker;
use super::instance::InstanceId;
use super::registry::Run;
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
}
