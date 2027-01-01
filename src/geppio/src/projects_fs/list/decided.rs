//! What the person decides about the projects of the list, as this run knows it, and the list as a
//! window shows it ([`Row`]).
//!
//! **What takes away counts at once** ([`List::take`]): the list of this run and what the plugins
//! see change before anything is read or written, and stay changed whatever becomes of the file.
//!
//! **What gives counts once it is written** ([`List::answers`], [`List::renew`],
//! [`List::renewed`]), but for what it takes from somebody on the way: a person who chose one
//! plugin instead of another takes the project from that one first, whatever happens then.
//!
//! **What is decided later overtakes it** ([`List::number`]): each decision about a project, and each
//! end of its trust, gives the project another number, and an answer has the one with which the
//! person was asked. So it gives nothing about a project of which something was taken since the
//! question showed, or that was answered about once more. One that let the person choose only who
//! sees a trusted project gives nothing either when a reading finds that trust gone.
//!
//! **What is given for this run** ([`ForNow`]) goes to no file. It is over what the file says of
//! the project, and holds as long as the folder is held open and the list has it where the person
//! was asked about it. A trust that the file had as well is the file's, and ends with it there.

use std::sync::Arc;

use geppio_core::projects::{Folder, Index, Inspected, Project, ProjectId, Visibility};

use super::super::decisions::{Holding, Refused};
use super::{BTreeSet, List, Problem, Viewers, trusted};

/// What the person gave for this run alone.
pub(super) struct ForNow {
    folder: Inspected,
    who: Visibility,
    /// The folder, held open while it is trusted: `None` once that ended.
    held: Option<Arc<Holding>>,
    /// The file has the trust as well, from before.
    lasts: bool,
}

impl ForNow {
    pub fn trusted(&self) -> bool {
        self.held.is_some()
    }

    /// Whether it is trusted by this alone, so that no file has it and none ends it.
    fn trusted_here(&self) -> bool {
        self.trusted() && !self.lasts
    }

    pub fn held(&self) -> Option<Arc<Holding>> {
        self.held.clone()
    }

    /// The trust ends, and the folder is let go. Who sees the project does not change.
    pub fn ends(&mut self) {
        self.held = None;
    }
}

/// What the person gives, once they answered: the trust in the folder, and who may see its
/// project.
#[derive(Clone)]
pub(in super::super) struct Giving {
    pub project: ProjectId,
    /// The project's number since they answered ([`List::answers`]).
    pub number: u64,
    /// The folder as it was when they answered.
    pub folder: Inspected,
    /// Whether they were asked as for a folder that they trust: not about the trust.
    pub trusted: bool,
    pub who: Visibility,
    /// Whether somebody who saw the project does not any more.
    pub fewer: bool,
    pub held: Arc<Holding>,
    /// Whether the file gets it. It gets nothing while "Remember project and saved tabs" is off.
    pub for_good: bool,
}

/// What the person takes away from a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taking {
    /// The trust. Who saw the project still sees that it is there.
    Trust,
    /// That any plugin sees it.
    Sharing,
    /// Its place in the list, and all that was decided about it. Its folder stays on the disk.
    Place,
}

/// What a reading of the file came to, for a decision.
pub(in super::super) struct Renewed {
    /// What the file has to hold.
    pub file: Index,
    /// The same for this run.
    run: Index,
    /// Whether the file gets what may wait for it.
    keep: bool,
    /// Whether it gets what the person gives.
    pub to_file: bool,
    takes: BTreeSet<ProjectId>,
}

/// The list as a window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listed {
    /// Nobody read it yet.
    Unread,
    /// The file cannot be read, and was kept.
    Unreadable,
    /// The projects, the one opened last first.
    Projects(Vec<Row>),
}

/// How a project's trust is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trusts {
    /// It is not trusted, or that is not decided.
    No,
    Yes,
    /// Until the application closes: the file does not have it.
    ForNow,
}

/// A project as a window shows it. Its name and its path are personal data, for the person alone.
#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub id: ProjectId,
    pub name: String,
    pub path: String,
    pub trusts: Trusts,
    pub who: Visibility,
    /// Whether a window has it open: it does not leave the list then.
    pub open: bool,
    /// Whether the file still gives more than this says.
    pub unsaved: bool,
}

/// Without the name and the path.
impl std::fmt::Debug for Row {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Row")
            .field("id", &self.id)
            .field("trusts", &self.trusts)
            .field("who", &self.who)
            .field("open", &self.open)
            .field("unsaved", &self.unsaved)
            .finish_non_exhaustive()
    }
}

/// Whether the two are one folder at one path inside the same folders.
pub(in super::super) fn same_place(one: &Folder, other: &Folder) -> bool {
    one.chain() == other.chain() && one.same_path(other)
}

/// Gives in `index` what `folder` and `who` say, when it is the project `id` that has the folder
/// there; whether it did.
fn give(index: &mut Index, id: &ProjectId, folder: &Inspected, who: &Visibility) -> bool {
    let listed = index.find(folder.folder().identity());
    listed.is_some_and(|project| project.id() == id) && index.allow(folder, who.clone()).is_ok()
}

impl Giving {
    fn gives_in(&self, index: &mut Index) -> bool {
        give(index, &self.project, &self.folder, &self.who)
    }
}

impl List {
    /// The list for a window.
    pub fn listed(&self) -> Listed {
        let Some(index) = &self.index else {
            let unreadable = self.problems.contains_key(&Problem::Unreadable);
            return if unreadable {
                Listed::Unreadable
            } else {
                Listed::Unread
            };
        };
        let (open, trusting) = (self.open(), self.trusting());
        let row = |project: &Project| {
            let id = project.id().clone();
            Row {
                name: project.name().to_owned(),
                path: project.folder().path().to_owned(),
                trusts: match trusting(project) {
                    false => Trusts::No,
                    true if self.given.get(&id).is_some_and(|given| !given.lasts) => Trusts::ForNow,
                    true => Trusts::Yes,
                },
                who: project.visibility().clone(),
                open: open.contains(&id),
                unsaved: self.unsaved.contains(&id),
                id,
            }
        };
        let mut projects: Vec<&Project> = index.projects().iter().collect();
        projects.sort_by_key(|project| std::cmp::Reverse(project.opened_ms()));
        Listed::Projects(projects.into_iter().map(row).collect())
    }

    /// The project `id` of this run's list.
    pub fn project(&self, id: &ProjectId) -> Option<&Project> {
        self.index.as_ref()?.get(id)
    }

    /// The number of the project `id`: another one after each decision about it and each end of its
    /// trust.
    pub fn number(&self, id: &ProjectId) -> u64 {
        self.numbers.get(id).copied().unwrap_or_default()
    }

    /// Something is decided about the project `id`, or its trust ends: its new number.
    pub(super) fn counts(&mut self, id: &ProjectId) -> u64 {
        let number = self.numbers.entry(id.clone()).or_default();
        *number += 1;
        *number
    }

    /// Whether the file gives no more than it has to, of any project. What was taken away and is still
    /// on its way there is not saved either, though nobody is told that yet.
    pub fn is_saved(&self) -> bool {
        let more = self.in_file.as_ref().is_some_and(|saved| {
            let mut file = saved.clone();
            self.take_away(&mut file);
            !self.takes(saved, &file).is_empty()
        });
        self.unsaved.is_empty() && !more
    }

    /// Whether something was taken away from the project `id` in this run and not given again.
    pub fn took(&self, id: &ProjectId) -> bool {
        let took = self.restricted.contains(id) || self.narrowed.contains_key(id);
        took || self.removed.contains(id)
    }

    /// Takes `what` away from the project `id`: it counts from here on, and what is being given to
    /// the project is not. A project that a window has open keeps its place.
    pub fn take(&mut self, id: &ProjectId, what: Taking) -> Result<(), Refused> {
        self.project(id).ok_or(Refused::NotListed)?;
        match what {
            Taking::Trust => self.ends(id.clone()),
            Taking::Sharing => self.narrows(id, &Visibility::Core),
            Taking::Place if self.open().contains(id) => return Err(Refused::Open),
            Taking::Place => self.leaves(id),
        }
        self.counts(id);
        self.changed();
        Ok(())
    }

    /// Of those who see the project `id` only those of `who` go on seeing it.
    fn narrows(&mut self, id: &ProjectId, who: &Visibility) {
        let Some(project) = self.project(id) else {
            return;
        };
        let left = project.left_of(who);
        if left == *project.visibility() {
            return;
        }
        if let Some(given) = self.given.get_mut(id) {
            given.who = left.clone();
        }
        self.narrowed.insert(id.clone(), left);
    }

    /// The project `id` leaves the list, with what waits for its folder.
    fn leaves(&mut self, id: &ProjectId) {
        if let Some(folder) = self.project(id).map(|project| project.folder().identity()) {
            self.waiting.retain(|earlier| !earlier.is_of(folder));
        }
        self.given.remove(id);
        self.narrowed.remove(id);
        self.restricted.remove(id);
        self.moved.remove(id);
        self.removed.insert(id.clone());
    }

    /// The list of this run with what changed besides it.
    fn changed(&mut self) {
        if let Some(run) = self.index.take() {
            self.becomes(run);
        }
        self.tell();
    }

    /// Takes away in `index` all that was taken away in this run.
    pub(super) fn take_away(&self, index: &mut Index) {
        for id in &self.removed {
            index.remove(id);
        }
        for id in &self.restricted {
            index.restrict(id);
        }
        for (id, who) in &self.narrowed {
            if let Some(left) = index.get(id).map(|project| project.left_of(who)) {
                // What is left lets nobody see more, so it is never refused.
                let _ = index.narrow(id, left);
            }
        }
    }

    /// Whether the project `id` is trusted for this run alone.
    pub fn trusted_for_now(&self, id: &ProjectId) -> bool {
        self.given.get(id).is_some_and(ForNow::trusted_here)
    }

    /// Lets the folders go that nobody could let go any more: of a project that `index`, the list as
    /// it is by now, does not have, and of one whose trust was the file's and ended there.
    pub(super) fn lets_go(&mut self, index: &Index) {
        self.given.retain(|id, _| index.get(id).is_some());
        for (id, given) in &mut self.given {
            if given.lasts && !trusted(index, id) {
                given.ends();
            }
        }
    }

    /// Gives in `index` what the person gave for this run, where the list still has the folder at
    /// the place they were asked about.
    pub(super) fn give_for_now(&self, index: &mut Index) {
        for (id, given) in &self.given {
            let trusts = given.trusted_here() || (given.lasts && trusted(index, id));
            if give(index, id, &given.folder, &given.who) && !trusts {
                index.restrict(id);
            }
        }
    }

    /// Takes a plugin that is gone out of what the person gave for this run.
    pub(super) fn keep_given(&mut self, viewers: &Viewers) {
        for given in self.given.values_mut() {
            given.who = viewers.left_of(&given.who);
        }
    }

    /// The person begins a new list: what they gave for this run was of the one before it.
    pub fn begins_again(&mut self) {
        self.given.clear();
    }

    /// The project `id` was registered with its folder where `now` is. What the person gave for
    /// this run about the folder at another place is over, and it is held no more.
    pub(super) fn registered(&mut self, id: &ProjectId, now: &Folder) {
        let elsewhere = |given: &ForNow| !same_place(given.folder.folder(), now);
        if self.given.get(id).is_some_and(elsewhere) {
            self.given.remove(id);
        }
    }

    /// The person answered the question about the project `id` that was made with `number`: whoever
    /// is not in `who` stops seeing it now, also when nothing else comes of the answer. `Ok` has the
    /// answer's own number and whether there was anybody. The rest counts once it is
    /// [`Self::renewed`].
    pub fn answers(
        &mut self,
        id: &ProjectId,
        who: &Visibility,
        number: u64,
    ) -> Result<(u64, bool), Refused> {
        let project = self.project(id).ok_or(Refused::NotListed)?;
        let fewer = project.left_of(who) != *project.visibility();
        self.narrows(id, who);
        let answers = (number == self.number(id) && self.may_see(who)).then(|| self.counts(id));
        self.changed();
        let number = answers.ok_or(Refused::Changed)?;
        Ok((number, fewer))
    }

    /// Whether each plugin that `who` names can be chosen, when the list knows which there are.
    fn may_see(&self, who: &Visibility) -> bool {
        let (Visibility::Chosen(chosen), Some((_, viewers))) = (who, &self.viewers) else {
            return true;
        };
        let mut chosen = chosen.installations().iter();
        chosen.all(|one| viewers.may_be_chosen(one))
    }

    /// Whether `giving` still gives something over `file`, which has what the file held as it was
    /// just read without what was taken away here.
    fn holds(&self, giving: &Giving, file: &Index) -> bool {
        let here = self.given.get(&giving.project);
        let trusts = here.is_some_and(ForNow::trusted_here) || trusted(file, &giving.project);
        giving.number == self.number(&giving.project) && (trusts || !giving.trusted)
    }

    /// What the file has to hold once `saved` was read, with all that this run knows and what
    /// `giving` gives. `keep` says whether it gets anything but what takes away.
    pub fn renew(
        &mut self,
        saved: &Index,
        keep: bool,
        giving: Option<&Giving>,
    ) -> Result<Renewed, Refused> {
        self.in_file = Some(saved.clone());
        let waiting = self.waiting.clone();
        let mut file = self.for_file(saved, &waiting, keep);
        let run = self.for_run(&file, &waiting, keep);
        self.take_away(&mut file);
        // Until the answer is written the file has too much without it.
        let takes = self.takes(saved, &file);
        let to_file = giving.is_some_and(|giving| giving.for_good && keep);
        if let Some(giving) = giving {
            let holds = self.holds(giving, &file) && giving.gives_in(&mut run.clone());
            if !holds || (to_file && !giving.gives_in(&mut file)) {
                self.tell();
                return Err(Refused::Changed);
            }
        }
        Ok(Renewed {
            takes,
            file,
            run,
            keep,
            to_file,
        })
    }

    /// Takes what `renewed` came to: `saved` says whether the file has all of it now. `Err` when
    /// what was given is not, or when the file does not have what was taken away. An answer that was
    /// overtaken meanwhile gives nothing, and the file may have it until the next write.
    pub fn renewed(
        &mut self,
        renewed: Renewed,
        giving: Option<&Giving>,
        saved: bool,
    ) -> Result<(), Refused> {
        let Renewed {
            file,
            mut run,
            keep,
            to_file,
            takes,
        } = renewed;
        let current = |giving: &&Giving| giving.number == self.number(&giving.project);
        let answered = giving.filter(current);
        if to_file && !saved {
            // The list of this run stays without it.
            self.file_takes(takes, false);
            self.tell();
            return Err(Refused::NotSaved);
        }
        if let Some(giving) = answered {
            self.gives(giving, to_file);
            giving.gives_in(&mut run);
        }
        self.becomes(run);
        let elsewhere: Vec<_> = self.elsewhere().into_iter().cloned().collect();
        self.moved.extend(elsewhere);
        if saved && keep {
            self.waiting.retain(|earlier| !earlier.keep);
        }
        self.problems.remove(&Problem::Unreadable);
        let told = saved || takes.is_empty() || giving.is_some();
        self.file_takes(takes, saved);
        if saved {
            self.in_file = Some(file);
            self.is_clean();
        }
        self.tell();
        if let Some(giving) = giving.filter(|_| answered.is_none()) {
            if to_file {
                self.may_be_given(giving);
            }
            return Err(Refused::Changed);
        }
        told.then_some(()).ok_or(Refused::NotSaved)
    }

    /// The file may have what `giving` gives, which does not count here: it is as if that had been
    /// taken away, so the next write takes it out, until the person gives it. What they gave for this
    /// run alone is not to be in the file either.
    pub fn may_be_given(&mut self, giving: &Giving) {
        let id = &giving.project;
        let project = self.project(id);
        let saved = project.filter(|_| !self.given.contains_key(id));
        let who = saved.map_or(Visibility::Core, |project| project.visibility().clone());
        if self.trusted_for_now(id) || !project.is_some_and(self.trusting()) {
            self.restricted.insert(id.clone());
        }
        self.narrowed.insert(id.clone(), who);
        self.not_in_the_file(id);
    }

    /// The file may give more of the project `id` than it has to.
    fn not_in_the_file(&mut self, id: &ProjectId) {
        self.unsaved.insert(id.clone());
        self.found(Problem::RestrictionNotSaved);
    }

    /// What `giving` gives counts from here on: all that was known against it is of before.
    fn gives(&mut self, giving: &Giving, in_the_file: bool) {
        let (id, folder) = (&giving.project, giving.folder.folder());
        let trusted = self.project(id).is_some_and(self.trusting());
        let lasts = trusted && self.given.get(id).is_none_or(|given| given.lasts);
        self.moved.remove(id);
        let elsewhere = |one: &super::Opening| one.is_of(folder.identity()) && !one.is_at(folder);
        self.waiting.retain(|earlier| !elsewhere(earlier));
        if in_the_file {
            self.restricted.remove(id);
            self.narrowed.remove(id);
            self.given.remove(id);
        } else {
            let given = ForNow {
                folder: giving.folder.clone(),
                who: giving.who.clone(),
                held: Some(Arc::clone(&giving.held)),
                lasts,
            };
            self.given.insert(id.clone(), given);
        }
    }

    /// The writer ended without telling what came of a decision, maybe after its write: the file may
    /// have what `giving` gives.
    pub fn not_told(&mut self, giving: Option<&Giving>, taken: Option<&ProjectId>) {
        if let Some(giving) = giving.filter(|giving| giving.for_good) {
            self.may_be_given(giving);
        }
        self.not_renewed(taken, false);
    }

    /// The file could not be read for a decision: nothing is given, and what was `taken` away from a
    /// project is not known to be in the file. One that is `damaged` leaves no list.
    pub fn not_renewed(&mut self, taken: Option<&ProjectId>, damaged: bool) {
        if let Some(id) = taken {
            self.not_in_the_file(id);
        }
        if damaged {
            self.is_gone();
            self.found(Problem::Unreadable);
            self.tell();
        }
    }
}
