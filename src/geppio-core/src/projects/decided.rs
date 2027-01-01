//! What the person decides about a project of the list: whether they trust it, who may see it, and
//! that it leaves the list.
//!
//! **What gives goes one way:** [`Index::allow`], for a folder that was inspected, with the trust
//! and who may see the project together. So no project is shared that the person does not trust at
//! that moment, and nobody comes to see one by any other call here. **What takes away** needs no
//! folder: [`Index::restrict`], [`Index::narrow`], [`Index::remove`] and
//! [`Index::keep_installations`] go by the project's id or by the installation, and none of them
//! can let anybody see more than before.
//!
//! These change the list in memory. When each one counts, and what of it outlives a file that could
//! not be written, is for whoever uses the list (see the documentation of [`super`]).

use super::{
    Chosen, Creator, Index, Inspected, Invalid, PluginInstallation, Project, ProjectId, Trust,
    Visibility,
};

/// Why a decision was not taken. Nothing of the list changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Undecided {
    /// The list does not have the project, or the folder.
    NotListed,
    /// The list has the folder at another path or inside other folders: it is not the one that the
    /// person was asked about, or the entry is older than it.
    OtherFolder,
    /// Somebody would see the project who does not now: only [`Index::allow`] gives that.
    Wider,
    /// No list may hold it, whether it gives or takes away: seen by its creator alone, when no
    /// plugin created it ([`Invalid::Visibility`]), or one installation id with two plugins
    /// ([`Invalid::DuplicateInstallation`]).
    Invalid(Invalid),
}

impl Project {
    /// Whether `plugin` may see the project. It sees that the project is there, what it is called
    /// and whether the person trusts it; anything more is asked for apart.
    pub fn seen_by(&self, plugin: &PluginInstallation) -> bool {
        match &self.visibility {
            Visibility::Core => false,
            Visibility::Creator => self.created_by(plugin),
            Visibility::All => true,
            Visibility::Chosen(chosen) => chosen.installations().contains(plugin),
        }
    }

    /// Those of `who` that see the project now: what is left of `who` when nobody comes to see it.
    /// [`Index::narrow`] takes it whatever `who` is, so whoever changes who sees a project takes
    /// away first and then gives.
    pub fn left_of(&self, who: &Visibility) -> Visibility {
        match who {
            Visibility::Core => Visibility::Core,
            Visibility::Creator if self.sees_all_of(who) => Visibility::Creator,
            Visibility::Creator => Visibility::Core,
            Visibility::All => self.visibility.clone(),
            Visibility::Chosen(chosen) => {
                let chosen = chosen.installations().iter();
                let left = Chosen::new(chosen.filter(|one| self.seen_by(one)).cloned().collect());
                // Of a choice only some are left, so what else a choice may not be is no case.
                left.map_or(Visibility::Core, Visibility::Chosen)
            }
        }
    }

    fn created_by(&self, plugin: &PluginInstallation) -> bool {
        matches!(&self.creator, Creator::Plugin(creator) if creator == plugin)
    }

    /// Whether everybody who would see the project with `who` sees it now.
    fn sees_all_of(&self, who: &Visibility) -> bool {
        match who {
            Visibility::Core => true,
            Visibility::Creator => match &self.creator {
                Creator::Plugin(creator) => self.seen_by(creator),
                Creator::GeppioCode => false,
            },
            Visibility::All => self.visibility == Visibility::All,
            Visibility::Chosen(chosen) => {
                let mut chosen = chosen.installations().iter();
                chosen.all(|plugin| self.seen_by(plugin))
            }
        }
    }
}

impl Index {
    /// The person trusts the folder `now`, and `who` may see its project from here on, whoever saw
    /// it before.
    ///
    /// `now` is what an inspection found when the person answered; the list has to have that folder
    /// at that path and inside those folders ([`Undecided::OtherFolder`]). Whoever asks the person
    /// also compares it with what the question showed.
    pub fn allow(&mut self, now: &Inspected, who: Visibility) -> Result<(), Undecided> {
        let folder = now.folder();
        let at = self.position(folder.identity());
        let at = at.ok_or(Undecided::NotListed)?;
        let project = &self.projects[at];
        if project.folder.chain() != folder.chain() || !project.folder.same_path(folder) {
            return Err(Undecided::OtherFolder);
        }
        let allowed = Project {
            trust: Trust::Trusted,
            visibility: who,
            ..project.clone()
        };
        self.may_hold(&allowed).map_err(Undecided::Invalid)?;
        self.projects[at] = allowed;
        Ok(())
    }

    /// Only `who` may see the project `id` from here on: some of those who see it now, or nobody.
    /// Its trust stays as it is.
    pub fn narrow(&mut self, id: &ProjectId, who: Visibility) -> Result<(), Undecided> {
        let at = self.projects.iter().position(|project| project.id == *id);
        let at = at.ok_or(Undecided::NotListed)?;
        let project = &self.projects[at];
        if !project.sees_all_of(&who) {
            return Err(Undecided::Wider);
        }
        let narrowed = Project {
            visibility: who,
            ..project.clone()
        };
        self.may_hold(&narrowed).map_err(Undecided::Invalid)?;
        self.projects[at] = narrowed;
        Ok(())
    }

    /// Takes the project `id` out of the list, with all that was decided about it; whether it was
    /// there. Its folder stays as it is on the disk.
    pub fn remove(&mut self, id: &ProjectId) -> bool {
        let before = self.projects.len();
        self.projects.retain(|project| project.id != *id);
        self.projects.len() < before
    }

    /// Takes away what every installation that is not `known` may see, as the host does at an
    /// uninstall and when the list is loaded: it is no longer among the [`Chosen`], and a project
    /// that it saw alone, as the last of them or as its creator, is seen by the core alone. Whether
    /// anything changed. The entry still says who created the project.
    pub fn keep_installations(&mut self, known: impl Fn(&PluginInstallation) -> bool) -> bool {
        let mut changed = false;
        for project in &mut self.projects {
            let left = match (&project.visibility, &project.creator) {
                (Visibility::Chosen(chosen), _) if !chosen.installations().iter().all(&known) => {
                    let left = chosen.installations().iter().filter(|one| known(one));
                    // Of a choice only some are left, so what else a choice may not be is no case.
                    let left = Chosen::new(left.cloned().collect());
                    left.map_or(Visibility::Core, Visibility::Chosen)
                }
                (Visibility::Creator, Creator::Plugin(creator)) if !known(creator) => {
                    Visibility::Core
                }
                _ => continue,
            };
            project.visibility = left;
            changed = true;
        }
        changed
    }

    /// Whether a list with the other projects of this one may hold `project`, by who may see it.
    fn may_hold(&self, project: &Project) -> Result<(), Invalid> {
        match &project.visibility {
            Visibility::Creator if project.creator == Creator::GeppioCode => {
                Err(Invalid::Visibility)
            }
            Visibility::Chosen(chosen) => {
                let others = self.projects.iter().filter(|other| other.id != project.id);
                let mut named = others.chain([project]).flat_map(Project::installations);
                let chosen = chosen.installations();
                if named.any(|known| chosen.iter().any(|one| known.clashes(one))) {
                    return Err(Invalid::DuplicateInstallation);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}
