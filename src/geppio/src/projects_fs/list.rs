//! The list of projects as this run knows it, in memory alone: the list the file held when it was
//! last read, and with it what the file does not have.
//!
//! **What waits.** An opening that could not be saved waits for the next one that may be. An
//! opening with "Remember project and saved tabs" off is known for the run and never goes to the
//! file. Both are made again on each new reading, unless the list that was read has a later
//! opening of the folder, or of another one at its path, or trusts the folder at another path.
//!
//! **What the preference holds back.** While it is off an opening writes nothing, what waits
//! included, and what the person gives holds for this run ([`decided`]). What takes away is
//! written all the same: the end of a trust or of a sharing, a project that left the list, and
//! that a plugin that is gone sees nothing any more ([`List::keep_installed`]).
//!
//! **What outlives every reading.** What was taken away here stays so for the whole run, whatever
//! is read or saved after it, until the person gives it again. It goes to an entry that the file
//! has whatever the preference says, and changes nothing else of the entry.
//!
//! **What the plugins see** is made of this list each time that it changes, and each time that a
//! trust ends, before the file has it ([`List::tell`]). It is made and handed over in one step with
//! the change, so what was made earlier never comes after what was made later.

mod decided;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::sync::Arc;

use geppio_app_core::plugins::{Plugins, Viewers};
use geppio_core::explorer::FileId;
use geppio_core::projects::{
    Creator, Folder, Index, Inspected, PROJECTS, PluginInstallation, Project, ProjectId, Trust,
    Visibility,
};
use geppio_plugin_host::Views;

use super::decisions::Holding;
use decided::ForNow;

pub(super) use decided::{Giving, same_place};
pub use decided::{Listed, Row, Taking, Trusts};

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
    /// Something was taken away from a project, and the file does not say so.
    RestrictionNotSaved,
}

/// A window's place and which of its openings an answer is for.
#[derive(Clone, Copy)]
pub(super) struct Seat {
    window: u64,
    turn: u64,
}

/// What a window has open.
#[derive(Default)]
struct Place {
    /// The number of its last opening.
    turn: u64,
    /// The folder of that opening, while there is no list that has it.
    waits: Option<FileId>,
    /// Its project, in the last list that had it.
    project: Option<ProjectId>,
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
    /// The projects of which the file that was read gives more than it has to.
    takes: BTreeSet<ProjectId>,
}

#[derive(Default)]
pub(super) struct List {
    index: Option<Index>,
    /// What the file held when it was last read or written here.
    in_file: Option<Index>,
    /// In the order they happened, one for each folder and for each path.
    waiting: Vec<Opening>,
    /// The projects whose trust ended in this run, and was not given again for good.
    restricted: BTreeSet<ProjectId>,
    /// Who still sees a project, of those that were taken away from in this run.
    narrowed: BTreeMap<ProjectId, Visibility>,
    /// The projects that the person took out of the list in this run.
    removed: BTreeSet<ProjectId>,
    /// What the person gave for this run alone.
    given: BTreeMap<ProjectId, ForNow>,
    /// How often something was decided about each project in this run, or ended its trust: an answer
    /// counts only while the number is the one it was given with ([`Self::number`]).
    numbers: BTreeMap<ProjectId, u64>,
    /// The projects of which the file still gives more than it has to.
    unsaved: BTreeSet<ProjectId>,
    /// The projects that were found at another path than the list has, still trusted there, until
    /// one of their folder's openings is registered.
    moved: BTreeSet<ProjectId>,
    windows: BTreeMap<u64, Place>,
    last_window: u64,
    /// Each problem that is there, and whether the person was told.
    problems: BTreeMap<Problem, bool>,
    /// What is being done with it off the interface's thread ([`Working`]), and how much of that is
    /// for the file.
    pub working: usize,
    pub writing: usize,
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
        self.keep_given(&viewers);
        self.viewers = Some((plugins, viewers));
        self.gone = None;
        if let Some(mut index) = self.index.take() {
            self.keep_installed(&mut index);
            self.index = Some(index);
        }
        self.tell();
    }

    /// The file has nothing any more of a plugin that is gone, so a project can be shared by name with
    /// one that is new too.
    pub fn cleaned(&mut self) {
        self.is_clean();
        self.tell();
    }

    fn is_clean(&mut self) {
        let Some((plugins, viewers)) = self.viewers.take() else {
            return;
        };
        let viewers = viewers.settled();
        if let Some(gone) = &mut self.gone {
            gone.retain(|one| !viewers.may_be_chosen(one));
        }
        self.viewers = Some((plugins, viewers));
    }

    /// Whether the person may share a project with `one` by name.
    pub fn may_share_with(&self, one: &PluginInstallation) -> bool {
        let viewers = self.viewers.as_ref();
        viewers.is_some_and(|(_, viewers)| viewers.may_be_chosen(one))
    }

    /// Hands over what each plugin sees now: no views while there is no list, and no project as
    /// trusted whose trust ended in this run, or is not decided at the path where its folder was
    /// found. Nobody waits for it.
    fn tell(&self) {
        let Some((plugins, viewers)) = &self.viewers else {
            return;
        };
        let trusted = self.trusting();
        plugins.set_projects(viewers.views(self.index.as_ref(), trusted));
    }

    /// Whether the person trusts a project of the list, by all that this run knows. It is for
    /// showing: what decides is [`Self::trust`], over the folder as it is now.
    fn trusting(&self) -> impl Fn(&Project) -> bool + '_ {
        let elsewhere = self.elsewhere();
        move |project| {
            project.recorded_trust() == Trust::Trusted
                && !self.ended(project.id())
                && !elsewhere.contains(project.id())
        }
    }

    /// Whether the trust of the project `id` ended in this run, and was not given again since.
    fn ended(&self, id: &ProjectId) -> bool {
        let given = self.given.get(id).is_some_and(ForNow::trusted);
        self.restricted.contains(id) && !given
    }

    /// The trust of the project `id` ends in this run, whatever is read after it.
    fn ends(&mut self, id: ProjectId) {
        self.counts(&id);
        if let Some(given) = self.given.get_mut(&id) {
            given.ends();
        }
        self.restricted.insert(id);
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
        self.in_file = Some(saved.clone());
        let mut file = saved.clone();
        let shared = self.keep_installed(&mut file);
        if self.index.is_none() {
            let waiting = self.waiting.clone();
            let run = self.for_run(&file, &waiting, false);
            self.becomes(run);
            self.problems.remove(&Problem::Unreadable);
            self.tell();
        }
        shared.then_some(file)
    }

    /// What the person decided about the folder `now`. `None` is "not decided": there is no list,
    /// the folder is not in it, or it has the project as trusted at another path, where nobody
    /// has looked yet whether the folder is there still. A trust for this run holds as long as
    /// the folder that comes with it is held where it was ([`Holding::leads_here`]), which whoever
    /// asks has to see for itself: that asks the drive.
    pub fn trust(&self, now: &Inspected) -> Option<(Trust, Option<Arc<Holding>>)> {
        let project = self.index.as_ref()?.find(now.folder().identity())?;
        if project.trusted_at(now) && !self.ended(project.id()) {
            let here = project.folder().same_path(now.folder());
            let held = self.given.get(project.id()).and_then(ForNow::held);
            here.then_some((Trust::Trusted, held))
        } else {
            Some((Trust::Restricted, None))
        }
    }

    /// The folder `now`, trusted for this run, is not the one that was held: the trust ends.
    pub fn let_go(&mut self, now: &Inspected) {
        let listed = self.index.as_ref();
        let project = listed.and_then(|index| index.find(now.folder().identity()));
        if let Some(id) = project.map(|project| project.id().clone()) {
            self.ends(id);
            self.tell();
        }
    }

    /// The list `saved` as the file has to hold it: with what was taken away here, and with those
    /// of `waiting` that it may have when it `may` have any.
    fn for_file(&mut self, saved: &Index, waiting: &[Opening], may: bool) -> Index {
        let (mut file, open) = (saved.clone(), self.open());
        self.keep_installed(&mut file);
        self.take_away(&mut file);
        for earlier in waiting.iter().filter(|earlier| may && earlier.keep) {
            let ended = earlier.enter_again(&mut file, &open);
            ended.into_iter().for_each(|id| self.ends(id));
        }
        file
    }

    /// The list `file` with the others of `waiting`, for this run.
    fn for_run(&mut self, file: &Index, waiting: &[Opening], may: bool) -> Index {
        let (mut run, open) = (file.clone(), self.open());
        for earlier in waiting.iter().filter(|earlier| !(may && earlier.keep)) {
            let ended = earlier.enter_again(&mut run, &open);
            ended.into_iter().for_each(|id| self.ends(id));
        }
        run
    }

    /// `run` is the list of this run, with what was taken away and given since it was made.
    fn becomes(&mut self, mut run: Index) {
        self.take_away(&mut run);
        self.lets_go(&run);
        self.give_for_now(&mut run);
        for place in self.windows.values_mut() {
            if let Some(project) = place.waits.and_then(|folder| run.find(folder)) {
                place.project = Some(project.id().clone());
                place.waits = None;
            }
        }
        self.index = Some(run);
    }

    /// The projects of which `saved` gives more than `file`, by what was taken away here.
    fn takes(&self, saved: &Index, file: &Index) -> BTreeSet<ProjectId> {
        let more = |project: &&Project| {
            let id = project.id();
            let left = file.get(id);
            let seen = left.is_some_and(|left| left.visibility() != project.visibility());
            self.removed.contains(id)
                || (project.recorded_trust() == Trust::Trusted && !trusted(file, id))
                || (self.narrowed.contains_key(id) && seen)
        };
        let projects = saved.projects().iter().filter(more);
        projects.map(|project| project.id().clone()).collect()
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
        self.in_file = Some(saved.clone());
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
        let mut file = self.for_file(saved, &others, opening.keep);
        let mut entered = None;
        if opening.keep {
            entered = opening.enter(&mut file, &open, looked)?;
        }
        let mut run = self.for_run(&file, &others, opening.keep);
        if !opening.keep {
            entered = opening.enter(&mut run, &open, looked)?;
        }
        if let Some(entered) = entered.as_ref().filter(|entered| entered.trust_ended) {
            self.ends(entered.project.clone());
        }
        // The list of this run gets it as it becomes that.
        self.take_away(&mut file);
        Ok(Plan {
            takes: self.takes(saved, &file),
            file,
            run,
            opening,
            project: entered.map(|entered| entered.project),
            others,
        })
    }

    /// The drive of `project` was copied: its trust ends, whatever the next reading finds.
    pub fn copied(&mut self, project: ProjectId) {
        self.ends(project);
        self.tell();
    }

    /// Takes what `plan` came to: `saved` says whether the file has all of it now.
    pub fn settle(&mut self, plan: Plan, saved: bool, seat: Seat) {
        let Plan {
            file,
            run,
            opening,
            project,
            others,
            takes,
        } = plan;
        if let Some(project) = &project {
            self.registered(project, opening.folder.folder());
        }
        self.becomes(run);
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
        if saved && opening.keep {
            self.waiting.retain(|earlier| !earlier.keep);
        }
        self.file_takes(takes, saved);
        if saved {
            self.in_file = Some(file);
            self.is_clean();
        }
        if let Some(project) = project {
            if !(saved && opening.keep) {
                self.wait(opening);
            }
            if let Some(place) = self.place(seat) {
                place.project = Some(project);
            }
        }
        self.tell();
    }

    /// The file had to take away from the projects `takes`; whether it did is `saved`.
    fn file_takes(&mut self, takes: BTreeSet<ProjectId>, saved: bool) {
        self.unsaved = if saved { BTreeSet::new() } else { takes };
        if self.unsaved.is_empty() {
            self.problems.remove(&Problem::RestrictionNotSaved);
        } else {
            self.found(Problem::RestrictionNotSaved);
        }
    }

    /// The file cannot be read: there is no list, and `opening` waits for one. So does the window at
    /// `seat`, which has the folder open all the same.
    pub fn unreadable(&mut self, opening: &Opening, seat: Seat) {
        self.is_gone();
        self.wait(self.with_known_id(opening));
        if let Some(place) = self.place(seat) {
            place.waits = Some(opening.folder.folder().identity());
        }
        self.found(Problem::Unreadable);
        self.tell();
    }

    /// There is no list any more. The next one may have a folder that a window has open as another
    /// project, so each of them waits for it.
    fn is_gone(&mut self) {
        let Some(index) = self.index.take() else {
            return;
        };
        for place in self.windows.values_mut() {
            let project = place.project.as_ref().and_then(|id| index.get(id));
            if let Some(project) = project {
                place.waits = Some(project.folder().identity());
            }
        }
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
        self.windows.insert(self.last_window, Place::default());
        self.last_window
    }

    /// The window closed.
    pub fn leave(&mut self, window: u64) {
        self.windows.remove(&window);
    }

    /// The window opened another folder or closed its own: its project is open there no more, and
    /// an answer for an earlier opening gives it none.
    pub fn turn(&mut self, window: u64) -> Seat {
        let place = self.windows.entry(window).or_default();
        let turn = place.turn + 1;
        *place = Place {
            turn,
            ..Place::default()
        };
        Seat { window, turn }
    }

    /// What the window of `seat` has open, unless it opened or closed a folder since.
    fn place(&mut self, seat: Seat) -> Option<&mut Place> {
        let place = self.windows.get_mut(&seat.window)?;
        (place.turn == seat.turn).then_some(place)
    }

    /// The project open in `window`.
    pub fn open_in(&self, window: u64) -> Option<ProjectId> {
        self.windows.get(&window)?.project.clone()
    }

    /// The projects open in windows.
    pub fn open(&self) -> Vec<ProjectId> {
        let places = self.windows.values();
        places.filter_map(|place| place.project.clone()).collect()
    }
}
