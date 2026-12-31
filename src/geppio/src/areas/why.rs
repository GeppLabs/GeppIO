//! Why there is nothing to see in the place of a plugin's widget.
//!
//! It is one choice, made here for a widget that the window lists and for one that only the layout
//! has, so that no two places say different things of one plugin. What cannot change by itself is
//! said before what can: that a plugin is turned off, before that it failed. **"Not installed" is
//! said only of a plugin that is not:** no host has it, and it is not among those that GeppIO had as
//! the window opened ([`Known`]), which are known before any host is.

use std::collections::BTreeMap;

use geppio_app_core::contributor::Owner;
use geppio_plugin_api::SurfaceName;
use geppio_plugin_host::InstallationId;
use geppio_plugin_host::broker::{Run, Standing};
use geppio_plugin_ui::Surface;

use super::{AreaKey, Areas, Files};
use crate::i18n::Msg;
use crate::plugins_start::Had;

/// Why nothing of its plugin shows in the place of a widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    NotInstalled,
    /// The person turned the plugin off.
    TurnedOff,
    /// It may have no widgets.
    NotAllowed,
    /// This edition of it declares no such widget.
    NotDeclared,
    /// The host refused it, or its files are not there or do not fit its manifest.
    Unreadable,
    /// No host is there to run any plugin.
    NotRunning,
    Paused,
    /// It failed so often that nothing starts it until the person does.
    Suspended(InstallationId),
    /// Something is on its way.
    Loading,
}

impl Why {
    /// What the person reads; `None` while something is on its way.
    pub(crate) fn says(self) -> Option<Msg> {
        Some(match self {
            Why::NotInstalled => Msg::WidgetsPluginNotInstalled,
            Why::TurnedOff => Msg::WidgetsPluginOff,
            Why::NotAllowed => Msg::WidgetsPluginNotAllowed,
            Why::NotDeclared => Msg::WidgetsPluginWithoutWidget,
            Why::Unreadable => Msg::PluginsUnreadable,
            Why::NotRunning => Msg::PluginsNotRunning,
            Why::Paused => Msg::PluginsPaused,
            Why::Suspended(_) => Msg::PluginsStoppedWorking,
            Why::Loading => return None,
        })
    }

    /// The plugin that the person can start again from here.
    pub(crate) fn starts(self) -> Option<InstallationId> {
        match self {
            Why::Suspended(of) => Some(of),
            _ => None,
        }
    }
}

/// How each plugin stands, as the host told last; `None` once it is there no more. It says so of one
/// that the window may hear of only in a later report, so this is no part of what is known of each.
/// Nothing is kept of a host that is over.
#[derive(Default)]
pub(super) struct Standings(BTreeMap<InstallationId, Option<Standing>>);

impl Standings {
    /// Whether that is news.
    pub(super) fn told(&mut self, of: InstallationId, standing: Option<Standing>) -> bool {
        self.0.insert(of, standing) != Some(standing)
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// Whether `of` may have widgets. One that the person turned off is as if it were not there: it
    /// has what it was given all the same.
    pub(super) fn may(&self, of: &InstallationId) -> bool {
        let standing = self.0.get(of).copied().flatten();
        standing.is_some_and(|own| own.widgets && own.run != Run::Disabled)
    }

    /// Whether `of` may run, as far as is known.
    pub(super) fn run(&self, of: &InstallationId) -> Option<Run> {
        self.0.get(of).copied().flatten().map(|own| own.run)
    }

    /// Whether nothing starts `of` until the person has it go on: it is paused, or suspended after
    /// it failed. Its areas take nothing meanwhile.
    pub(super) fn quiet(&self, of: &InstallationId) -> bool {
        matches!(self.run(of), Some(Run::Paused | Run::Suspended))
    }
}

/// A plugin that GeppIO had as the window opened, whether or not anything of it ran since.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Known {
    owner: Owner,
    /// The person did not turn it off. Of one that is not `readable` it is not known, and is no
    /// reason.
    enabled: bool,
    /// Its manifest and its code could be read.
    readable: bool,
}

impl Known {
    /// Every one of `had`; none while the record of them was not read. Whatever installs a plugin
    /// while the window is open adds it to these.
    pub(crate) fn of(had: &Had) -> Vec<Known> {
        let read = had.installed.iter().map(|one| Known {
            owner: Owner::of(&one.installation),
            enabled: one.enabled,
            readable: true,
        });
        let mut all: Vec<_> = read.collect();
        for installation in had.known.all().unwrap_or_default() {
            let owner = Owner::of(installation);
            if !all.iter().any(|known| known.owner == owner) {
                all.push(Known {
                    owner,
                    enabled: true,
                    readable: false,
                });
            }
        }
        all
    }

    /// Whose widget the layout's `type_id` is among `known`.
    pub(crate) fn find<'a>(known: &'a [Known], type_id: &str) -> Option<&'a Known> {
        known.iter().find(|known| known.owner.has_type(type_id))
    }

    /// Why nothing of it shows while no host said how it stands, by whether one `refused` it, and
    /// whether one can still `come`.
    pub(crate) fn untold(&self, refused: bool, come: bool) -> Why {
        if !self.enabled {
            Why::TurnedOff
        } else if refused || !self.readable {
            Why::Unreadable
        } else if come {
            Why::Loading
        } else {
            Why::NotRunning
        }
    }
}

impl Areas {
    /// What draws the widget `key`, which is listed, or why nothing of its plugin shows there.
    pub(crate) fn place(&self, key: &AreaKey) -> Result<Surface, Why> {
        let (of, surface) = key;
        let why = if self.standing.0.contains_key(of) {
            self.reason(*of, |name| name == surface)
        } else {
            self.over.then_some(Why::NotRunning)
        };
        why.map_or_else(|| self.area(key).ok_or(Why::Loading), Err)
    }

    /// Why the layout's `type_id`, a widget of the plugin `known`, is not listed.
    pub(crate) fn why_missing(&self, known: &Known, type_id: &str) -> Why {
        let of = known.owner.installation();
        if !self.standing.0.contains_key(&of) {
            return known.untold(self.refused.contains(&of), !self.over);
        }
        let why = self.reason(of, |name| known.owner.is_type(name, type_id));
        // It is listed as soon as the window takes the list.
        why.unwrap_or(Why::Loading)
    }

    /// What stands between the plugin `of`, whose standing was told, and its widget, which is the one
    /// that `is` it by its name.
    fn reason(&self, of: InstallationId, is: impl Fn(&SurfaceName) -> bool) -> Option<Why> {
        let Some(standing) = self.standing.0.get(&of).copied().flatten() else {
            return Some(Why::NotInstalled);
        };
        if standing.run == Run::Disabled {
            return Some(Why::TurnedOff);
        }
        let owner = self.owners.get(&of);
        let files = owner.and_then(|owner| owner.files.as_ref());
        let declares = |files: &Files| files.widgets.iter().any(|(own, _)| is(own.name()));
        let was_read = owner.is_some_and(|owner| owner.edition.is_some() && !owner.awaited);
        match files {
            Some(files) if !declares(files) => return Some(Why::NotDeclared),
            None if was_read => return Some(Why::Unreadable),
            _ => {}
        }
        if !standing.widgets {
            return Some(Why::NotAllowed);
        }
        match standing.run {
            _ if files.is_none() => Some(Why::Loading),
            Run::Paused => Some(Why::Paused),
            Run::Suspended => Some(Why::Suspended(of)),
            Run::Enabled | Run::Disabled => None,
        }
    }
}
