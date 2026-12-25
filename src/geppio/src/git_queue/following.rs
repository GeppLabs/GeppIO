//! The status of the whole project that nobody asks for ([`super`]): it follows what a program
//! changed, this one or another, as the watch of the project's folder tells it ([`Told`]).
//!
//! - It begins [`SOON`] after the first change, and not before the last status of the whole
//!   project rested [`REST`] times as long as it took: at most about a tenth of the time goes
//!   to it, however much changes. Where one after another ends without an answer the rest grows,
//!   up to [`LONGEST`].
//! - A status of the whole project that begins, whoever asked for it, takes with it all that was
//!   heard until then; what is heard while it runs has one more follow. One that ends without
//!   saying anything gives back what it was for ([`Following::ended`]).
//! - A watch hears nothing of what happened before it was open, so its opening counts as a change.
//!   The first status of a project waits for it, and then none follows; a watch that takes longer
//!   than [`OPENS`] has that status begin without it, and one more follow.
//! - It begins only while the window shows, whose every frame has the branch and the counts in its
//!   status bar. While the window is minimised it waits, and nothing runs.
//! - Nothing that shows moves or dims for it, and it ends for anything that the application or
//!   the person asks: a question about a row or the history goes right after it.
//! - At rest there is no timer: the one of [`crate::disk_follow`] runs for what was heard alone.
use std::sync::Arc;

use geppio_core::apps::code::GitMode;
use geppio_core::explorer::follow::Millis;
use geppio_core::git::GitError;
use geppio_core::git::left_out::LeftOut;
use geppio_core::git::limits::TIMEOUT_MS;
use geppio_core::search::scan::Job;
use gpui::Context;

use super::{AGAIN, Asking};
use crate::disk_follow::disk_now;
use crate::disk_watch::{Told, Watching};
use crate::git_fs::{GitStore, Request};
use crate::git_view::GitUi;
use crate::workbench::Workbench;

/// How long after the first change it begins, by the clock of [`crate::disk_follow`]: by then a
/// program has written most of what it writes at once.
pub(crate) const SOON: Millis = 1_000;

/// How many times its own duration must pass after a status of the whole project, complete or
/// stopped, whoever asked for it, before another follows by itself.
const REST: Millis = 10;

/// The longest rest after one that followed and ended without an answer: [`SOON`] after the first
/// such one in a row, and twice the last one after each more. The marks can be this old once a
/// program that kept Git from answering is done.
const LONGEST: Millis = 30_000;

/// How long the first status of a project waits at most for the watch of its folder to open: a
/// drive that answers at all opens it much sooner.
pub(crate) const OPENS: Millis = 500;

/// What was heard, and when a status may follow for it.
#[derive(Debug, Default)]
pub(crate) struct Following {
    /// Until when the first status of the project waits for the watch of its folder.
    pub(super) held: Option<Millis>,
    /// Since when something waits that a status may tell.
    heard: Option<Millis>,
    /// The same of what the status that runs is to tell.
    told: Option<Millis>,
    /// When the status of the whole project that runs began, and until when the last one rests.
    began: Option<Millis>,
    until: Option<Millis>,
    /// How many in a row ended by themselves saying nothing, with nothing heard.
    failed: u8,
    /// How many that nobody asked for ended in a row without an answer, whatever was heard.
    in_vain: u32,
    /// Something of the project could not be read, and no status was complete since.
    unread: bool,
    /// The folders of the project that Git looks at nothing of, as the last status that was
    /// answered left them ([`Self::ignored_last`]).
    pub(super) left_out: Arc<LeftOut>,
    /// The person's question that waits for the status that runs to end.
    pub(crate) next: Option<Request>,
}

impl Following {
    /// `job`, a search or the list of Quick Open that starts, going to the folders that Git ignores
    /// after everything else. They are the ones known by now, also while the next status runs, and
    /// none before the first was answered: nothing is asked for it, and nothing waits.
    pub(crate) fn ignored_last<S>(&self, job: Job<S>) -> Arc<Job<S>> {
        Arc::new(job.ignored_last(self.left_out.clone()))
    }

    #[cfg(test)]
    pub(crate) fn ignores(&self, folder: &str) -> bool {
        self.left_out.ignores(folder)
    }

    /// Something changed that a status may tell.
    pub(crate) fn hear(&mut self, now: Millis) {
        self.heard.get_or_insert(now);
        self.failed = 0;
    }

    /// A status of the whole project begins.
    pub(crate) fn began(&mut self, now: Millis) {
        self.held = None;
        self.began = Some(now);
        self.told = self.heard.take();
    }

    /// The one that began, if any, ended; `said`: its answer or its failure was taken. If not,
    /// what it was for counts as heard now, but not without an end: [`AGAIN`] times.
    pub(crate) fn ended(&mut self, now: Millis, said: bool) {
        let Some(began) = self.began.take() else {
            return;
        };
        // The computer may have slept meanwhile, which the clock counts.
        let took = now.saturating_sub(began).min(TIMEOUT_MS);
        let vain = match self.in_vain {
            0 => 0,
            times => LONGEST.min(SOON << (times - 1).min(8)),
        };
        self.until = Some(now.saturating_add(vain.max(took * REST)));
        let told = self.told.take().is_some();
        if told && !said && self.heard.is_none() && self.failed < AGAIN {
            self.failed += 1;
            self.heard = Some(now);
        }
    }

    /// The one that runs is stopped: what it was to tell waits for the next one.
    fn stopped(&mut self) {
        self.heard = self.told.take().or(self.heard);
    }

    /// When one may follow for what was heard; none where nothing was, nor before the first
    /// status of the project ended.
    fn due(&self) -> Option<Millis> {
        let soon = self.heard?.saturating_add(SOON);
        Some(self.until?.max(soon))
    }

    /// Whether the last status of the whole project still rests at `now`.
    #[cfg(any(test, feature = "automation"))]
    pub(crate) fn rests(&self, now: Millis) -> bool {
        self.until.is_some_and(|until| now < until)
    }

    /// Whether the status that ran as `asking` followed by itself and ended with nothing to
    /// say: files changed meanwhile. What could not be read, or not in time, is worth saying the
    /// second time, unless a status of the whole project was complete in between. Before
    /// [`Self::ended`], whose rest goes by how the last ones ended.
    pub(crate) fn passes(&mut self, asking: Option<Asking>, failure: Option<GitError>) -> bool {
        if !matches!(asking, Some(Asking::Project | Asking::Following)) {
            return false;
        }
        let follows = asking == Some(Asking::Following);
        // One that ended for a question already gave back what it was to tell, and is not in vain.
        let vain = follows && failure.is_some() && self.told.is_some();
        self.in_vain = if vain { self.in_vain + 1 } else { 0 };
        let unread = matches!(failure, Some(GitError::Unavailable | GitError::Timeout));
        let again = unread && self.unread;
        self.unread = unread || (self.unread && failure.is_some());
        let passing = unread || failure.is_some_and(GitError::is_passing);
        follows && passing && !again
    }
}

impl GitUi {
    /// The watch of the project's folder told something of it.
    pub(crate) fn hears(&mut self, told: Told, now: Millis) {
        if told == Told::Nothing || self.root.is_none() {
            return;
        }
        // With other rules of what Git ignores, a project that did not fit may fit. The wait
        // counts from them then: that of an older change is long over.
        if told == Told::Rules && self.hold.unfit {
            self.hold.unfit = false;
            self.following.heard = None;
        }
        self.following.hear(now);
    }

    /// Whether Git runs for more than a status nobody asked for. Such a one ends for any
    /// question, and the person's that waits for its end counts as running.
    pub(crate) fn engaged(&self) -> bool {
        let follows = self.asking == Some(Asking::Following);
        self.busy && (!follows || self.following.next.is_some())
    }

    /// Ends the status nobody asked for, if one runs.
    pub(super) fn stop_following(&mut self) {
        if self.asking == Some(Asking::Following) {
            self.cancel();
            self.following.stopped();
        }
    }

    /// When a status may begin that only waits for that time: the first one of the project, or one
    /// for what was heard.
    pub(crate) fn due(&self) -> Option<Millis> {
        self.following.held.or_else(|| self.follows_at())
    }

    /// When one is due for what was heard, whatever else keeps it from beginning.
    pub(crate) fn follows_at(&self) -> Option<Millis> {
        self.following.due().filter(|_| !self.hold.holds())
    }
}

impl Workbench {
    /// Whether the first status of the project waits at `now` for the watch of its folder.
    pub(super) fn git_held(&self, now: Millis) -> bool {
        let waits = self.git.following.held.is_some_and(|until| now < until);
        waits && self.project_watch().is_none_or(Watching::is_opening)
    }

    /// Whether a status may follow at `now`: one is due, and somebody can see its answer.
    pub(super) fn git_follows(&self, now: Millis) -> bool {
        self.git.follows_at().is_some_and(|at| at <= now) && !self.disk.hidden
    }

    /// Asks about the whole project by itself, if that is due at `now`.
    pub(super) fn git_follow(&mut self, now: Millis, cx: &mut Context<Self>) {
        if self.git_follows(now) {
            self.git_run(Request::Status, Some(Asking::Following), cx);
        }
    }

    /// A status of the whole project begins: it tells all that was heard until now.
    pub(crate) fn git_begins(&mut self, cx: &gpui::App) {
        self.git.following.began(disk_now(cx));
        self.git.hold.began((self.git.clock)());
        if let Some(watch) = self.project_watch() {
            watch.status_begins();
        }
    }

    /// A status of the whole project was answered, or ended with `failure`: the watch of the
    /// project's folder, and the next search, go by what Git ignores now, or did when it last said
    /// it.
    pub(crate) fn git_leaves_out(&mut self, failure: Option<GitError>, cx: &gpui::App) {
        let folders = match (failure, self.git.store.as_ref()) {
            (Some(GitError::NotRepository), _) => Arc::new(LeftOut::all()),
            (_, store) => store.map(GitStore::left_out).unwrap_or_default(),
        };
        let known = &mut self.git.following.left_out;
        if !Arc::ptr_eq(known, &folders) {
            let last = std::mem::replace(known, folders.clone());
            self.explorer.tree.drop_later(last);
        }
        let Some(watch) = self.project_watch() else {
            return;
        };
        let last = watch.leave_out(folders.clone());
        // Heard once more after a failure: rules that came while it ran lift the hold it set.
        let mut told = watch.told();
        if !Arc::ptr_eq(&last, &folders) {
            // What happened in a folder that is not among them any more was not heard.
            if !last.within(&folders) {
                told = told.max(Told::Something);
            }
            self.explorer.tree.drop_later(last);
        }
        self.git.hears(told, disk_now(cx));
    }

    /// Whether `request` cannot begin because a question runs. A status nobody asked for ends for
    /// it, and it goes next.
    pub(crate) fn git_waits(&mut self, request: &Request) -> bool {
        let git = &mut self.git;
        if git.asking == Some(Asking::Following) {
            git.stop_following();
            git.following.next = Some(request.clone());
        }
        git.running
    }

    /// A question ended: the person's that waited for it goes next, unless its row waits for
    /// another answer by now or does not show any more. Then what the disk has Git asked.
    pub(crate) fn git_next(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.git.following.next.take() {
            if request.history() {
                self.git_history_read(request, cx);
            } else if self.git.mode == GitMode::Changes
                && self.git.settled()
                && !self.window_closing()
            {
                self.git_query(request, cx);
            }
        }
        let now = disk_now(cx);
        self.git_drain_at(now, cx);
        self.disk_arm(now, cx);
    }
}

#[cfg(test)]
mod tests;
