//! The Explorer's tree follows the disk: what another program makes, renames or deletes in an
//! unfolded folder shows by itself. When a folder is looked at is [`Follow`]'s;
//! [`crate::disk_watch`] says that its entries may have changed; a [`Look`] asks the disk. Here
//! the answers meet the grant, the session and the tree. The watches, the timer and the window's
//! activation are [`crate::disk_follow`]'s.
//!
//! - **No press waits for a look, and none is lost**: a look has a question of its own and never
//!   holds the grant. While the Explorer is not free ([`Workbench::tree_free`]) no look starts and
//!   an answer waits; the frame that finds it free goes on ([`Workbench::tree_waits`]).
//! - One job at a time looks at the folders that are due ([`answer`]), and what it has shows
//!   before another one begins.
//! - An answer is taken only when it is about what the grant holds by then, else its folder is
//!   looked at again. All the answers of a job are one change of the tree.
//! - Nothing here moves the focus, scrolls, unfolds, closes the name form or stops an operation:
//!   what the person points at goes on with the entry that has its name
//!   ([`crate::explorer_view::ExplorerUi::follow_disk`]).
//! - At rest there is no timer and no frame, and a tree that is not on screen asks for none.

use geppio_core::explorer::follow::{Follow, LARGE, Millis};
use geppio_core::explorer::{Adopted, Found, Names, NodeId};
use gpui::{Context, Task};

use crate::disk_follow::disk_now;
use crate::explorer_listing::Listing;
use crate::explorer_took::Part;
use crate::explorer_view::disk::Findings;
use crate::workbench::Workbench;

mod disk;
use disk::{Answers, Ask, answer};

/// Looks in flight. They stop at the next entry when nobody waits for their answers any more.
struct Job {
    listing: Listing,
    _answers: Task<()>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.listing.stop();
    }
}

/// The window's side of the folders that follow the disk.
#[derive(Default)]
pub(crate) struct ExplorerFollow {
    pace: Follow,
    /// What the folders were derived from: the open root, and how often the tree had changed.
    from: Option<(NodeId, u64)>,
    /// The folders that were unfolded then.
    unfolded: Vec<NodeId>,
    job: Option<Job>,
    /// What was found and is not taken yet.
    found: Vec<(Found, Millis)>,
    /// Something waits for the Explorer to be free.
    waits: bool,
    #[cfg(test)]
    pub(crate) tests: Tests,
}

impl ExplorerFollow {
    /// Whether no project is followed.
    pub(crate) fn is_empty(&self) -> bool {
        self.from.is_none()
    }

    /// Entries of folder `id` came or went, `names` if they are known.
    pub(crate) fn hear(&mut self, id: NodeId, names: Names, now: Millis) {
        self.pace.hear(id, names, now);
    }

    /// The window became active. Every folder that shows is looked at, but while the project is
    /// `watched` only what nobody reports: its own folder may have been moved, and a folder that
    /// was refused may be readable by now.
    pub(crate) fn activated(&mut self, watched: bool, now: Millis) {
        if let Some((root, _)) = self.from {
            self.pace.look(watched.then_some(root), now);
        }
    }

    /// When the next look may begin, if there is one to make. The end of a job asks again.
    pub(crate) fn due(&self) -> Option<Millis> {
        self.pace.due().filter(|_| self.job.is_none())
    }

    /// Runs `f` off the interface's thread.
    fn spawn<R: Send + 'static>(
        &self,
        cx: &mut Context<Workbench>,
        f: impl FnOnce() -> R + Send + 'static,
    ) -> Task<R> {
        #[cfg(test)]
        let (gate, late) = (self.tests.gate.clone(), self.tests.late.clone());
        #[cfg(test)]
        let f = crate::disk_follow::held_back(gate, late, f);
        #[cfg(not(test))]
        let f = async move { f() };
        cx.background_executor().spawn(f)
    }
}

impl Workbench {
    /// Whether the tree may change by itself now, and the grant be asked: nothing the person
    /// started runs, Edit is off and the window is not closing.
    fn tree_free(&self) -> bool {
        !self.project.is_lent() && !self.explorer_disabled()
    }

    /// The open root, and how often the tree changed: the folders that show are others only when
    /// one of the two is another.
    fn tree_shows(&self) -> Option<(NodeId, u64)> {
        let root = self.explorer.session().root()?.id;
        Some((root, self.explorer.tree.changes()))
    }

    /// Whether [`Self::tree_follow`] or [`Self::tree_look_due`] has something to do that nothing
    /// else brings about. Asked at each frame: it compares a few numbers and nothing else.
    pub(crate) fn tree_waits(&self) -> bool {
        let follow = &self.disk.tree;
        follow.from != self.tree_shows() || (follow.waits && self.tree_free())
    }

    /// Whether a folder is due or being looked at, and nothing holds that back.
    #[cfg(any(test, feature = "automation"))]
    pub(crate) fn tree_looks(&self) -> bool {
        let follow = &self.disk.tree;
        let busy = follow.pace.is_busy() || !follow.found.is_empty();
        self.tree_free() && (busy || self.tree_waits())
    }

    /// Follows the folders that show now. `renewed`: the project has another watch. A folder that
    /// starts to show is looked at now, for what happened there before, unless its watch is about
    /// to name every one. A job ends once none of its folders shows.
    pub(crate) fn tree_follow(&mut self, renewed: bool, now: Millis) {
        let shows = self.tree_shows();
        let follow = &mut self.disk.tree;
        if shows == follow.from && !renewed {
            return;
        }
        // An entry keeps its name and its folder as long as it has its id: while the same ones
        // are unfolded the same folders show.
        let unfolded = self.explorer.session().expanded();
        let same = unfolded.eq(follow.unfolded.iter().copied());
        follow.from = shows;
        if same && !renewed {
            return;
        }
        let took = self.explorer.tree.took();
        let (shown, look) = took.time(Part::Change, || {
            let shown = self.explorer.session().followed();
            // The watch knows them before they are looked at, so nothing falls between the two.
            let look = self.project_watch().is_none_or(|watch| watch.show(&shown));
            (shown, look)
        });
        let follow = &mut self.disk.tree;
        follow.unfolded = self.explorer.session().expanded().collect();
        took.time(Part::Change, || {
            follow.pace.show(&shown, look.then_some(now));
        });
        #[cfg(test)]
        {
            follow.tests.told += 1;
        }
        if !follow.pace.is_looking() {
            follow.job = None;
        }
    }

    /// Takes what was found and looks at the folders that are due, once the Explorer is free.
    pub(crate) fn tree_look_due(&mut self, now: Millis, cx: &mut Context<Self>) {
        let free = self.tree_free();
        let follow = &mut self.disk.tree;
        let due = |follow: &ExplorerFollow| follow.due().is_some_and(|at| at <= now);
        follow.waits = !free && (due(follow) || !follow.found.is_empty());
        if !free {
            return;
        }
        if !follow.found.is_empty() {
            self.tree_take(now, cx);
        }
        // The folders that one go is about may all be gone: another one begins, then.
        while due(&self.disk.tree) {
            let begun = self.disk.tree.pace.begin(now);
            self.tree_look(begun, now, cx);
        }
    }

    /// Asks the disk about the folders in `begun`, each with what was heard of it.
    fn tree_look(&mut self, begun: Vec<(NodeId, Names)>, now: Millis, cx: &mut Context<Self>) {
        let root = self.explorer.session().root().map(|root| root.id);
        let grant = root.zip(self.project.store());
        let follow = &mut self.disk.tree;
        let mut asks = Vec::with_capacity(begun.len());
        self.explorer.tree.took().time(Part::Found, || {
            for (id, names) in begun {
                let passed = follow.pace.passed(id);
                match grant.and_then(|(root, store)| store.look(root, id)) {
                    Some(look) => asks.push(Ask {
                        look,
                        names,
                        passed,
                    }),
                    // It is too deep to be listed, or gone: there is nothing to find.
                    None => {
                        follow.pace.looked(id, 0, None, now);
                    }
                }
            }
        });
        if asks.is_empty() {
            return;
        }
        #[cfg(test)]
        {
            follow.tests.looks += asks.len();
        }
        let listing = Listing::quiet();
        #[cfg(test)]
        let listing = listing.stepping(std::time::Duration::from_millis(follow.tests.looking));
        let running = listing.clone();
        let answers = follow.spawn(cx, move || answer(asks, LARGE, &running));
        let answers = cx.spawn(async move |this, cx| {
            let answers = answers.await;
            let _ = this.update(cx, |this, cx| this.tree_found(answers, cx));
        });
        self.disk.tree.job = Some(Job {
            listing,
            _answers: answers,
        });
    }

    /// A job ended.
    fn tree_found(&mut self, answers: Answers, cx: &mut Context<Self>) {
        let now = disk_now(cx);
        let follow = &mut self.disk.tree;
        follow.job = None;
        follow.pace.worked(answers.took(), now);
        for id in answers.left {
            follow.pace.again(id, now);
        }
        follow.found.extend(answers.found);
        self.disk_look_due(now, cx);
    }

    /// Takes what was found: the grant first, then what shows it, in one change of the tree.
    fn tree_take(&mut self, now: Millis, cx: &mut Context<Self>) {
        let follow = &mut self.disk.tree;
        let mut all = Findings::default();
        for (adopted, took) in self.explorer.adopt(&mut self.project, &mut follow.found) {
            match adopted {
                Adopted::Same(id) => {
                    follow.pace.looked(id, took, None, now);
                    all.readable.push(id);
                }
                Adopted::Again(found) => {
                    follow.pace.again(found.folder(), now);
                    self.explorer.tree.drop_later(found);
                }
                Adopted::Listed(relisted) => {
                    follow.pace.looked(relisted.folder, took, None, now);
                    all.relisted.push(relisted);
                }
                Adopted::Refused(refused) => {
                    let (id, refusal) = (refused.folder, refused.refusal);
                    if follow.pace.looked(id, took, Some(refusal), now) {
                        all.refused.push((id, refusal.error));
                    }
                    self.explorer.tree.drop_later(refused);
                }
            }
        }
        if !self.explorer.follow_disk(all) {
            return;
        }
        // An unfolded folder may have gone.
        self.tree_follow(false, now);
        #[cfg(test)]
        {
            let tests = &mut self.disk.tree.tests;
            tests.changes += 1;
            crate::disk_follow::lasts(tests.changing, cx);
        }
        let after = disk_now(cx);
        let pace = &mut self.disk.tree.pace;
        pace.changed(after.saturating_sub(now), after);
        if self.explorer.tree.on_screen.get() {
            cx.notify();
        }
    }
}

/// What the tests hold back, count and set. By default a look takes no time, and a change of the
/// tree neither.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Tests {
    /// While it is set, the looks of a job wait for it before they start.
    pub gate: Option<std::sync::Arc<crate::signal::Signal>>,
    /// While it is set, what a job found waits for it before it is an answer.
    pub late: Option<std::sync::Arc<crate::signal::Signal>>,
    /// How many folders were looked at.
    pub looks: usize,
    /// How often the tree changed for what was found.
    pub changes: usize,
    /// How often the folders that show were told to the watch and to the pace.
    pub told: usize,
    /// How long each look takes, by its job's clock.
    pub looking: Millis,
    /// How long a change of the tree takes: the window's clock goes on by it.
    pub changing: Millis,
}

#[cfg(test)]
impl ExplorerFollow {
    /// The folders in `gone`, which the grant does not have, are due.
    pub(crate) fn wants(&mut self, gone: impl Iterator<Item = NodeId>, now: Millis) {
        let gone: std::collections::HashMap<_, _> = gone.map(|id| (id, ())).collect();
        self.pace.show(&gone, Some(now));
    }

    /// The listings of the looks in flight.
    pub(crate) fn listing(&self) -> Option<Listing> {
        self.job.as_ref().map(|job| job.listing.clone())
    }
}
