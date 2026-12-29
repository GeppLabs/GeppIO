//! The list of projects as this run knows it, in memory alone: the list the file held when it was
//! last read, and with it what the file does not have.
//!
//! **What waits.** An opening that could not be saved waits for the next one that may be. An
//! opening with "Remember project and saved tabs" off is known for the run and never goes to the
//! file. Both are made again on each new reading, unless the list that was read has a later
//! opening of the folder, or of another one at its path, or trusts the folder at another path.
//!
//! **What the preference holds back.** While it is off an opening writes nothing, what waits
//! included. There are two exceptions: the end of a trust, and that a plugin that is gone sees
//! nothing any more ([`List::keep_installed`]).
//!
//! **What outlives every reading.** A trust that ended here stays ended for the whole run,
//! whatever is read or saved after it. It goes to an entry that the file has whatever the
//! preference says, and changes nothing else of the entry.
//!
//! **What the plugins see** is made of this list each time that it changes, and each time that a
//! trust ends, before the file has it ([`List::tell`]). It is made and handed over in one step with
//! the change, so what was made earlier never comes after what was made later.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

use geppio_app_core::plugins::{Plugins, Viewers};
use geppio_core::explorer::FileId;
use geppio_core::projects::{
    Creator, Folder, Index, Inspected, PROJECTS, PluginInstallation, Project, ProjectId, Trust,
};
use geppio_plugin_host::Views;

/// A folder that a window opened, inspected.
#[derive(Clone)]
pub(super) struct Opening {
    folder: Inspected,
    /// The project's id, should the folder become one.
    id: ProjectId,
    /// When it was opened, in milliseconds since 1970-01-01 UTC.
    at_ms: u64,
    /// Whether the file gets it.
    keep: bool,
}

/// A project that is found at another path and still trusted: what is at the path it had has to be
/// known first.
pub(super) struct Moved {
    pub project: ProjectId,
    pub had: Folder,
}

/// What the person has to be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Problem {
    /// The file cannot be read. It was kept, and there is no list.
    Unreadable,
    /// The trust of a project ended, and the file does not say so.
    RestrictionNotSaved,
}

/// A window's place and which of its openings an answer is for.
#[derive(Clone, Copy)]
pub(super) struct Seat {
    window: u64,
    turn: u64,
}

/// The project an opening gave, and whether its trust ended with it.
struct Entered {
    project: ProjectId,
    trust_ended: bool,
}

/// What an opening makes of the list that was read.
pub(super) struct Plan {
    /// What the file has to hold.
    pub file: Index,
    /// The same for this run, with the openings that the file does not get.
    run: Index,
    opening: Opening,
    /// The project of the opening; `None` when the list has no place for the folder.
    project: Option<ProjectId>,
    /// The other openings that waited, but those of a folder that is gone from its path.
    others: Vec<Opening>,
    /// Whether the file that was read trusts a project that it has to trust no more.
    restricts: bool,
}

#[derive(Default)]
pub(super) struct List {
    index: Option<Index>,
    /// In the order they happened, one for each folder and for each path.
    waiting: Vec<Opening>,
    /// The projects whose trust ended in this run.
    restricted: BTreeSet<ProjectId>,
    /// The projects that were found at another path than the list has, still trusted there, until
    /// one of their folder's openings is registered.
    moved: BTreeSet<ProjectId>,
    /// Each window's last opening, and its project once it is registered.
    windows: BTreeMap<u64, (u64, Option<ProjectId>)>,
    last_window: u64,
    /// Each problem that is there, and whether the person was told.
    problems: BTreeMap<Problem, bool>,
    /// The openings that are being registered.
    pub registering: usize,
    /// The plugins that see projects, once some are to run.
    viewers: Option<(Plugins, Viewers)>,
    /// Which of the plugins that the list named, as it was first read for these viewers, were gone;
    /// `None` until then. One that it names only later is not: another running copy installed it
    /// since, and what is known of the plugins here is as old as this start of them.
    gone: Option<HashSet<PluginInstallation>>,
}

/// The counts alone.
impl fmt::Debug for List {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let projects = self.index.as_ref().map(|index| index.projects().len());
        f.debug_struct("Projects")
            .field("projects", &projects)
            .field("waiting", &self.waiting.len())
            .field("restricted", &self.restricted.len())
            .field("problems", &self.problems)
            .finish_non_exhaustive()
    }
}

impl Opening {
    pub fn new(folder: Inspected, id: ProjectId, at_ms: u64, keep: bool) -> Self {
        Self {
            folder,
            id,
            at_ms,
            keep,
        }
    }

    /// The same opening. The file gets it only when `keep` says so too, which is asked only when
    /// it matters.
    pub fn kept(mut self, keep: impl FnOnce() -> bool) -> Self {
        self.keep = self.keep && keep();
        self
    }

    fn is_at(&self, folder: &Folder) -> bool {
        self.folder.folder().same_path(folder)
    }

    fn is_of(&self, identity: FileId) -> bool {
        self.folder.folder().identity() == identity
    }

    /// Whether the two are of one folder.
    fn same_folder(&self, other: &Self) -> bool {
        self.is_of(other.folder.folder().identity())
    }

    /// Whether `earlier` has nothing more to say after this one: it is of the same folder, or of
    /// one whose path this one has now.
    fn replaces(&self, earlier: &Self) -> bool {
        self.same_folder(earlier) || self.is_at(earlier.folder.folder())
    }

    /// Registers the folder in `index`, with the projects `open` in windows. `Err` when the
    /// project is found at another path, is still trusted, and the path it had is not the one
    /// that was `looked` at, where the folder is no more.
    fn enter(
        &self,
        index: &mut Index,
        open: &[ProjectId],
        looked: Option<&str>,
    ) -> Result<Option<Entered>, Moved> {
        let (folder, id) = (self.folder.clone(), self.id.clone());
        let Ok(done) = index.register(folder, Creator::GeppioCode, open, id, self.at_ms) else {
            // Without a place in the list the folder is open and works all the same.
            return Ok(None);
        };
        let project = done.id;
        if let Some(had) = done.previous
            && trusted(index, &project)
            && looked != Some(had.path())
        {
            return Err(Moved { project, had });
        }
        Ok(Some(Entered {
            project,
            trust_ended: done.trust_ended,
        }))
    }

    /// Registers the folder again in a list that was read after it was opened, when that list
    /// has nothing later. A project that the list trusts at another path is left as it is there:
    /// only the folder's own registration looks at the path it had. Returns the project whose
    /// trust ended with it.
    fn enter_again(&self, index: &mut Index, open: &[ProjectId]) -> Option<ProjectId> {
        let left = index.projects().iter().any(|project| {
            let folder = project.folder();
            let later = project.opened_ms() >= Some(self.at_ms);
            if self.is_of(folder.identity()) {
                later || (project.recorded_trust() == Trust::Trusted && !self.is_at(folder))
            } else {
                // The path of a folder that nobody opened since does not matter.
                later && self.is_at(folder)
            }
        });
        if left {
            return None;
        }
        let entered = self.enter(index, open, None).ok().flatten()?;
        entered.trust_ended.then_some(entered.project)
    }
}

/// Whether the list has the project as trusted, so that there is a trust to end.
fn trusted(index: &Index, id: &ProjectId) -> bool {
    let project = index.get(id);
    project.is_some_and(|project| project.recorded_trust() == Trust::Trusted)
}

impl List {
    #[cfg(test)]
    pub fn index(&self) -> Option<&Index> {
        self.index.as_ref()
    }

    /// From here on `plugins` has what each of `viewers` may see of this list, and the handle of
    /// before nothing: nobody would tell it of a change any more.
    pub fn show_to(&mut self, plugins: Plugins, viewers: Viewers) {
        if let Some((before, _)) = self.viewers.take() {
            before.set_projects(Views::default());
        }
        self.viewers = Some((plugins, viewers));
        self.gone = None;
        if let Some(mut index) = self.index.take() {
            self.keep_installed(&mut index);
            self.index = Some(index);
        }
        self.tell();
    }

    /// Hands over what each plugin sees now: no views while there is no list, and no project as
    /// trusted whose trust ended in this run, or is not decided at the path where its folder was
    /// found. Nobody waits for it.
    fn tell(&self) {
        let Some((plugins, viewers)) = &self.viewers else {
            return;
        };
        let elsewhere = self.elsewhere();
        let trusted = |project: &Project| {
            project.recorded_trust() == Trust::Trusted
                && !self.restricted.contains(project.id())
                && !elsewhere.contains(project.id())
        };
        plugins.set_projects(viewers.views(self.index.as_ref(), trusted));
    }

    /// The projects of which the last that is known is that their folder is at another path than
    /// the one the list trusts them at ([`Self::trust`] decides nothing about it there).
    fn elsewhere(&self) -> BTreeSet<&ProjectId> {
        let projects = self.index.iter().flat_map(Index::projects);
        let trusted = projects.filter(|project| project.recorded_trust() == Trust::Trusted);
        let waiting = trusted.filter(|project| {
            let folder = project.folder();
            let mut since = self.waiting.iter();
            since.any(|one| {
                one.is_of(folder.identity())
                    && !one.is_at(folder)
                    && project.opened_ms() < Some(one.at_ms)
            })
        });
        waiting.map(Project::id).chain(&self.moved).collect()
    }

    /// Takes out of `index` what it shares with a plugin that was gone as these viewers began;
    /// whether there was any. Until all the plugins are known nothing is taken: that none is to
    /// run, or that nobody could read which there are, says of none that it is gone.
    fn keep_installed(&mut self, index: &mut Index) -> bool {
        let Some((_, viewers)) = &self.viewers else {
            return false;
        };
        let gone = self.gone.get_or_insert_with(|| viewers.gone(index));
        index.keep_installations(|one| !gone.contains(one))
    }

    /// The list `saved` that the file held. It is this run's when no opening was registered over
    /// one yet: what waits comes after it, and the file gets nothing of that. Gives what the file
    /// has to hold instead, when it shares a project with a plugin that is not installed any more:
    /// the next one may have its id.
    pub fn loaded(&mut self, saved: &Index) -> Option<Index> {
        let mut file = saved.clone();
        let shared = self.keep_installed(&mut file);
        if self.index.is_none() {
            let (mut run, open) = (file.clone(), self.open());
            for earlier in &self.waiting {
                self.restricted.extend(earlier.enter_again(&mut run, &open));
            }
            self.restrict(&mut run);
            self.index = Some(run);
            self.problems.remove(&Problem::Unreadable);
            self.tell();
        }
        shared.then_some(file)
    }

    /// What the person decided about the folder `now`. `None` is "not decided": there is no list,
    /// the folder is not in it, or it has the project as trusted at another path, where nobody
    /// has looked yet whether the folder is there still.
    pub fn trust(&self, now: &Inspected) -> Option<Trust> {
        let project = self.index.as_ref()?.find(now.folder().identity())?;
        if project.trusted_at(now) && !self.restricted.contains(project.id()) {
            let here = project.folder().same_path(now.folder());
            here.then_some(Trust::Trusted)
        } else {
            Some(Trust::Restricted)
        }
    }

    /// What `opening` makes of the list `saved` that the file holds, after all that waits.
    /// `Err` is a path to look at first ([`Opening::enter`]). A trust that ends here has ended,
    /// whatever becomes of the plan.
    pub fn plan(
        &mut self,
        saved: &Index,
        opening: &Opening,
        looked: Option<&str>,
    ) -> Result<Plan, Moved> {
        let ended = self.restricted.len();
        let plan = self.planned(saved, opening, looked);
        let moved = plan.as_ref().err().map(|moved| moved.project.clone());
        let undecided = moved.is_some_and(|project| self.moved.insert(project));
        if undecided || self.restricted.len() != ended {
            self.tell();
        }
        plan
    }

    fn planned(
        &mut self,
        saved: &Index,
        opening: &Opening,
        looked: Option<&str>,
    ) -> Result<Plan, Moved> {
        let opening = self.with_known_id(opening);
        let waiting = self.waiting.iter();
        let others = waiting.filter(|earlier| !opening.replaces(earlier));
        let others: Vec<Opening> = others.cloned().collect();
        let open = self.open();
        let mut file = saved.clone();
        self.keep_installed(&mut file);
        self.restrict(&mut file);
        let goes = |earlier: &&Opening| opening.keep && earlier.keep;
        let mut ends = |ended: Option<ProjectId>| self.restricted.extend(ended);
        for earlier in others.iter().filter(goes) {
            ends(earlier.enter_again(&mut file, &open));
        }
        let mut entered = None;
        if opening.keep {
            entered = opening.enter(&mut file, &open, looked)?;
        }
        let mut run = file.clone();
        for earlier in others.iter().filter(|earlier| !goes(earlier)) {
            ends(earlier.enter_again(&mut run, &open));
        }
        if !opening.keep {
            entered = opening.enter(&mut run, &open, looked)?;
        }
        let own = entered.as_ref().filter(|entered| entered.trust_ended);
        ends(own.map(|entered| entered.project.clone()));
        // The list of this run has them already.
        self.restrict(&mut file);
        let restricts = saved.projects().iter().any(|project| {
            project.recorded_trust() == Trust::Trusted && !trusted(&file, project.id())
        });
        Ok(Plan {
            file,
            run,
            opening,
            project: entered.map(|entered| entered.project),
            others,
            restricts,
        })
    }

    /// Ends in `index` every trust that ended in this run.
    fn restrict(&self, index: &mut Index) {
        for id in &self.restricted {
            index.restrict(id);
        }
    }

    /// The drive of `project` was copied: its trust ends, whatever the next reading finds.
    pub fn copied(&mut self, project: ProjectId) {
        self.restricted.insert(project);
        self.tell();
    }

    /// Takes what `plan` came to: `saved` says whether the file has all of it now.
    pub fn settle(&mut self, plan: Plan, saved: bool, seat: Seat) {
        let Plan {
            run,
            opening,
            project,
            others,
            restricts,
            ..
        } = plan;
        self.index = Some(run);
        // What waited is dropped from here on, and of those that were found elsewhere nobody
        // decided anything.
        let elsewhere: Vec<_> = self.elsewhere().into_iter().cloned().collect();
        self.moved.extend(elsewhere);
        self.waiting = others;
        if let Some(project) = &project {
            // Registered where its folder is, so whatever the list says of its trust is of there.
            self.moved.remove(project);
        }
        self.problems.remove(&Problem::Unreadable);
        if saved {
            if opening.keep {
                self.waiting.retain(|earlier| !earlier.keep);
            }
            self.problems.remove(&Problem::RestrictionNotSaved);
        } else if restricts {
            self.found(Problem::RestrictionNotSaved);
        }
        if let Some(project) = project {
            if !(saved && opening.keep) {
                self.wait(opening);
            }
            if let Some((turn, open)) = self.windows.get_mut(&seat.window)
                && *turn == seat.turn
            {
                *open = Some(project);
            }
        }
        self.tell();
    }

    /// The file cannot be read: there is no list, and `opening` waits for one.
    pub fn unreadable(&mut self, opening: &Opening) {
        self.index = None;
        self.wait(self.with_known_id(opening));
        self.found(Problem::Unreadable);
        self.tell();
    }

    /// `opening` with the id that its folder has in this run, if it waited already.
    fn with_known_id(&self, opening: &Opening) -> Opening {
        let mut waiting = self.waiting.iter();
        let known = waiting.find(|earlier| opening.same_folder(earlier));
        Opening {
            id: known.unwrap_or(opening).id.clone(),
            ..opening.clone()
        }
    }

    /// Keeps `opening` for the next reading, and no more of them than a list has projects.
    fn wait(&mut self, opening: Opening) {
        self.waiting.retain(|earlier| !opening.replaces(earlier));
        if self.waiting.len() >= PROJECTS {
            self.waiting.remove(0);
        }
        self.waiting.push(opening);
    }

    /// `problem` is there: the person is told once, until it is solved.
    fn found(&mut self, problem: Problem) {
        self.problems.entry(problem).or_insert(false);
    }

    /// The next problem that the person was not told, who is told now.
    pub fn take_problem(&mut self) -> Option<Problem> {
        let next = self.problems.iter_mut().find(|(_, told)| !**told);
        next.map(|(problem, told)| {
            *told = true;
            *problem
        })
    }

    /// The place of a new window.
    pub fn sit(&mut self) -> u64 {
        self.last_window += 1;
        self.windows.insert(self.last_window, (0, None));
        self.last_window
    }

    /// The window closed.
    pub fn leave(&mut self, window: u64) {
        self.windows.remove(&window);
    }

    /// The window opened another folder or closed its own: its project is open there no more, and
    /// an answer for an earlier opening gives it none.
    pub fn turn(&mut self, window: u64) -> Seat {
        let (turn, project) = self.windows.entry(window).or_default();
        *turn += 1;
        *project = None;
        Seat {
            window,
            turn: *turn,
        }
    }

    /// The project open in `window`.
    pub fn open_in(&self, window: u64) -> Option<ProjectId> {
        self.windows.get(&window)?.1.clone()
    }

    /// The projects open in windows.
    pub fn open(&self) -> Vec<ProjectId> {
        let projects = self.windows.values();
        projects
            .filter_map(|(_, project)| project.clone())
            .collect()
    }
}
