//! What each plugin may see of the projects ([`Views`]), made out of the list that the core keeps
//! ([`Index`]). Everything a plugin comes to know of a project passes here: its name, whether the
//! person trusts it and a key; never its path, who created it, who else sees it or its id.
//!
//! **The key** is half of a hash of the installation and of the project's id. So a plugin finds its
//! project again after a restart while GeppIO remembers it, two plugins cannot tell by their keys
//! that they see the same one, and no file has it. A project that left the list and was opened
//! again is another one, with another key.
//!
//! **What was shared with a plugin that is gone** goes out of the list ([`Viewers::gone`]): one
//! that is installed later may have its id and its number. That is for good, so only the whole
//! record of what is installed says that one is gone ([`Known`]).

use std::collections::HashSet;

use geppio_core::projects::{Chosen, Index, PluginInstallation, Project, Visibility};
use geppio_plugin_api::ProjectKey;
use geppio_plugin_host::{Installation, SeenProject, Views};

use crate::contributor::half_hash;

/// What the hash of a key starts with, so that no other name made of an installation is the same.
const DOMAIN: &str = "geppio-plugin-project";

/// The plugins that were installed before a start, by the application's own record of them. One
/// that is not in it is gone, and what the person gave it leaves the files for good: so this says
/// whether the record was read at all, which no empty list would.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Known {
    /// Nobody read the record, or it could not be read: any plugin may still be installed. None
    /// runs then, and no file loses what it has of one.
    #[default]
    Unread,
    /// The whole record: every one of them, also one that is disabled or whose files cannot be
    /// read now.
    All(Vec<Installation>),
}

impl Known {
    /// Every one of them; `None` while nobody knows that.
    pub fn all(&self) -> Option<&[Installation]> {
        match self {
            Self::Unread => None,
            Self::All(all) => Some(all),
        }
    }
}

/// The plugins that may see projects, as one start of them has it. One that is installed while they
/// run is not among them, and sees none until the application makes these again. One that is new at
/// the start sees what is shared with all, and what is shared with it by name only once the list was
/// cleaned of the plugins that are gone ([`Self::settled`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Viewers {
    each: Vec<Viewer>,
    /// What was installed before this start, as the list names it; `None` when nobody knows it.
    known: Option<Vec<PluginInstallation>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Viewer {
    installation: Installation,
    /// How the list names it; `None` for one that sees only what every plugin does.
    named: Option<PluginInstallation>,
}

impl Viewers {
    /// Those of `installed`, the plugins that may run. One that `known` does not have is new, or
    /// nobody knows whether it is: what the list shares by name with one of its id may have been
    /// given to another, which is gone, so it sees nothing of that.
    pub fn new<'a>(installed: impl IntoIterator<Item = &'a Installation>, known: &Known) -> Self {
        let known = known.all();
        let there = |one: &Installation| known.is_some_and(|known| known.contains(one));
        let viewer = |installation: &Installation| Viewer {
            named: there(installation)
                .then(|| listed_as(installation))
                .flatten(),
            installation: installation.clone(),
        };
        Self {
            each: installed.into_iter().map(viewer).collect(),
            known: known.map(|known| known.iter().filter_map(listed_as).collect()),
        }
    }

    /// The same ones once the list has nothing of a plugin that is gone: what it names from here on
    /// was given to one of these, also to one that is new.
    pub fn settled(mut self) -> Self {
        if let Some(known) = &mut self.known {
            for viewer in self.each.iter_mut().filter(|one| one.named.is_none()) {
                viewer.named = listed_as(&viewer.installation);
                known.extend(viewer.named.clone());
            }
        }
        self
    }

    /// Whether the person may share a project with `one` by name: it is one of these, and what the
    /// list has of its id was not given to another.
    pub fn may_be_chosen(&self, one: &PluginInstallation) -> bool {
        self.each.iter().any(|it| it.named.as_ref() == Some(one))
    }

    /// Those that `index` names and that were not installed before this start: what it shares with
    /// one of them was given to a plugin that is gone, and is to go out of it. One whose files
    /// cannot be read now was installed. One that is new, and stays so for the next starts too
    /// ([`Start::known`](super::Start::known)), is among them when the list still names another by
    /// its identity. None is while nobody knows what is installed.
    ///
    /// To be asked once, of the list as it is first read: one that it names only later was
    /// installed since, by another running copy of the application, and is not gone.
    pub fn gone(&self, index: &Index) -> HashSet<PluginInstallation> {
        let Some(known) = &self.known else {
            return HashSet::new();
        };
        let named = index.projects().iter().flat_map(Project::installations);
        named.filter(|one| !known.contains(one)).cloned().collect()
    }

    /// What is left of `who` without the plugins that are gone, as [`Self::gone`] says of a list.
    pub fn left_of(&self, who: &Visibility) -> Visibility {
        let (Visibility::Chosen(chosen), Some(known)) = (who, &self.known) else {
            return who.clone();
        };
        let left = chosen.installations().iter();
        let left = Chosen::new(left.filter(|one| known.contains(one)).cloned().collect());
        // Of a choice only some are left, so what else a choice may not be is no case.
        left.map_or(Visibility::Core, Visibility::Chosen)
    }

    /// What each of them sees of `index`, in its order. Without a list there are no views, which
    /// is not the same as a list in which nobody sees anything. `trusted` says whether the person
    /// trusts a project.
    pub fn views(&self, index: Option<&Index>, trusted: impl Fn(&Project) -> bool) -> Views {
        let Some(index) = index else {
            return Views::default();
        };
        let mut views = Views::of_a_list();
        for viewer in &self.each {
            let seen = index.projects().iter();
            let seen = seen.filter(|project| viewer.sees(project));
            let seen = seen.map(|project| SeenProject {
                key: key(&viewer.installation, project),
                name: project.name().to_owned(),
                trusted: trusted(project),
            });
            views.give(viewer.installation.clone(), seen.collect());
        }
        views
    }
}

impl Viewer {
    fn sees(&self, project: &Project) -> bool {
        match &self.named {
            Some(named) => project.seen_by(named),
            None => *project.visibility() == Visibility::All,
        }
    }
}

/// `installation` as the list of projects names it.
pub fn listed_as(installation: &Installation) -> Option<PluginInstallation> {
    let plugin = installation.plugin();
    let (publisher, id) = (plugin.publisher.to_string(), plugin.id.to_string());
    PluginInstallation::new(&publisher, &id, &installation.id().to_string()).ok()
}

/// What `installation` knows `project` by.
fn key(installation: &Installation, project: &Project) -> ProjectKey {
    let plugin = installation.plugin();
    ProjectKey::from_bytes(half_hash(&[
        DOMAIN.as_bytes(),
        plugin.publisher.to_string().as_bytes(),
        plugin.id.to_string().as_bytes(),
        installation.id().to_string().as_bytes(),
        project.id().as_str().as_bytes(),
    ]))
}
