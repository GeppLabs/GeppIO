//! When the window asks Git, and about what: the project that opens, "Atualizar", and what the
//! application changes on the disk; and what a failure says and holds. [`crate::git_view`] runs
//! the question and shows its answer.
//!
//! - One question runs at a time, once the Explorer, the documents and Edit left the disk; a
//!   history page asked for goes first. There is no polling or timer, and what the open
//!   documents hear of their files ([`crate::document_follow`]) asks nothing: a question
//!   starts when the last of them ends, or at the next frame.
//! - A file the application wrote is asked about alone ([`Request::Paths`]) while a snapshot
//!   is shown, with every other file owed by then ([`Owed`]). Where that is not enough, and
//!   without a snapshot, the question is about the whole project ([`Request::Status`]).
//! - A status of the whole project that runs when a file changes is stopped: the change to
//!   the file's folder makes it fail anyway, and the file's answer comes first. An index
//!   action, a comparison and a history page are never stopped by it.
//! - A replacement in many files writes one after the other: a status of the whole project waits
//!   for its end, instead of starting and stopping at each of them.
//! - An index action ends as the index is written: the editors, the Explorer, the saves and a
//!   close go on then. The rows shown are from before it, so a status of the whole project is
//!   owed: it starts at once, and no action starts from a row until its answer. Files that
//!   change meanwhile make that status start again, but not without an end ([`Written`]): then
//!   the window says that the index was written and could not be read again, and waits for
//!   "Atualizar Git".
//! - A status of the whole project that did not fit in its time or in a limit would not fit the
//!   next time either. Its message stays and no status starts ([`Hold`]) until
//!   something can change that ([`DiskChange::can_fit`]), which starts one.
//! - What another program changed shows when a status of the whole project follows a file's
//!   answer by itself. It starts right then or not at all, takes at most about a tenth of the
//!   time ([`Rest`]), and is stopped when the history is asked for.
use std::sync::Arc;
use std::time::{Duration, Instant};

use geppio_core::apps::code::GitMode;
use geppio_core::explorer::{ExplorerSession, Mutation, NodeId};
use geppio_core::git::owed::Owed;
use geppio_core::git::{GitError, GitFailure, GitSnapshot};
use gpui::Context;

use crate::document_fs::{self, Evidence};
use crate::git_fs::Request;
use crate::git_view::GitUi;
use crate::i18n::{Msg, Text};
use crate::workbench::Workbench;

/// What changed on disk through the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiskChange {
    /// These files, by their names from the project's folder joined by `/`; `written`: by the
    /// Explorer, whose writes renew the history too.
    Paths { names: Vec<String>, written: bool },
    /// Anything may have: an Explorer refresh.
    Everything,
}

impl DiskChange {
    /// What an operation of the Explorer changed: the files it `written`, or whatever it
    /// found when it `refreshed`. A new folder names no file: Git shows none in it.
    pub(crate) fn by_explorer(written: Option<Vec<String>>, refreshed: bool) -> Option<Self> {
        let names = written.filter(|names| !names.is_empty());
        match names {
            Some(names) => Some(Self::Paths {
                names,
                written: true,
            }),
            None => refreshed.then_some(Self::Everything),
        }
    }

    /// Whether a project that did not fit may fit after it: somebody asked for all of it again,
    /// or the application wrote rules of what Git leaves out.
    fn can_fit(&self) -> bool {
        let rules = |name: &String| {
            let file = name.rsplit('/').next().unwrap_or(name);
            file.eq_ignore_ascii_case(".gitignore")
        };
        match self {
            Self::Paths { names, .. } => names.iter().any(rules),
            Self::Everything => true,
        }
    }
}

/// The status that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asking {
    /// About some files alone.
    Files,
    /// About the whole project.
    Project,
    /// About the whole project, by itself after a file's answer.
    Following,
}

/// How many times its own duration must pass after a status of the whole project before
/// another may follow a file's answer.
const REST: u32 = 10;

/// How long the status that an index action owes starts again, from its first start on.
pub(crate) const AGAIN_FOR: Duration = Duration::from_secs(30);

/// How many times it starts again after a failure of its own: something else changes files.
pub(crate) const AGAIN: u8 = 3;

/// An index action wrote the index, and no status has answered since.
///
/// The status it owes starts again when files change while it runs: for each file that the
/// application writes within [`AGAIN_FOR`], and [`AGAIN`] times when it fails by itself. So once
/// it can start, the rows wait at most that long and one more status, whatever is saved, and Git
/// does not read the project over and over while another program writes in it.
#[derive(Clone, Copy, Debug, Default)]
struct Written {
    since: Option<Instant>,
    failed: u8,
}

/// What keeps a status from starting by itself, and what an index action still waits for.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Hold {
    /// The index may not be what the last status said: nothing is asked until "Atualizar Git".
    in_doubt: bool,
    /// The last status of the whole project did not fit in its time or in a limit: nothing is
    /// asked until something can change that ([`DiskChange::can_fit`]).
    unfit: bool,
    written: Option<Written>,
}

impl Hold {
    /// Whether no status starts by itself.
    pub(crate) fn holds(&self) -> bool {
        self.in_doubt || self.unfit
    }

    /// Whether it is the index that is in doubt, which the history's panel says too.
    pub(crate) fn in_doubt(&self) -> bool {
        self.in_doubt
    }

    /// Whether a status that an index action owes is still to be answered.
    pub(crate) fn owes(&self) -> bool {
        self.written.is_some()
    }

    /// A status of the whole project starts.
    pub(crate) fn began(&mut self, now: Instant) {
        if let Some(written) = self.written.as_mut() {
            written.since.get_or_insert(now);
        }
    }

    /// A status told what the index has.
    pub(crate) fn told(&mut self) {
        self.written = None;
    }

    /// Somebody asked for the whole project: what an index action waits for counts anew.
    fn anew(&mut self) {
        self.written = self.written.map(|_| Written::default());
    }

    /// The status that an index action owes ended without an answer, `stopped` by a file that
    /// the application wrote or by itself: whether it starts again ([`Written`]).
    fn starts_again(&mut self, stopped: bool, now: Instant) -> bool {
        let Some(written) = self.written.as_mut() else {
            return false;
        };
        written.failed += u8::from(!stopped);
        let since = written.since.unwrap_or(now);
        written.failed <= AGAIN && now.saturating_duration_since(since) <= AGAIN_FOR
    }

    /// A question about the `whole` project or another ended with `failure`: whether an index
    /// action owed it.
    fn failed(&mut self, whole: bool, failure: GitError) -> bool {
        let written = whole && self.written.take().is_some();
        let unfit = matches!(failure, GitError::Timeout | GitError::Limit);
        self.unfit |= whole && unfit;
        self.in_doubt |= failure == GitError::Uncertain || (written && !unfit);
        written
    }
}

/// The rest after each status of the whole project, complete or stopped, whoever asked for it.
#[derive(Debug, Default)]
pub(crate) struct Rest {
    began: Option<Instant>,
    until: Option<Instant>,
    /// Something of the project could not be read, and no status was complete since.
    unread: bool,
}

impl Rest {
    /// A status of the whole project begins.
    pub(crate) fn began(&mut self, now: Instant) {
        self.began = Some(now);
    }

    /// The one that began, if any, ended.
    pub(crate) fn ended(&mut self, now: Instant) {
        if let Some(began) = self.began.take() {
            let took = now.saturating_duration_since(began);
            self.until = now.checked_add(took.saturating_mul(REST));
        }
    }

    /// Whether the status that ran as `asking` followed by itself and ended with nothing to
    /// say: files changed meanwhile. What could not be read, or not in time, is worth saying the
    /// second time, unless a status of the whole project was complete in between.
    pub(crate) fn passes(&mut self, asking: Option<Asking>, failure: Option<GitError>) -> bool {
        if !matches!(asking, Some(Asking::Project | Asking::Following)) {
            return false;
        }
        let unread = matches!(failure, Some(GitError::Unavailable | GitError::Timeout));
        let again = unread && self.unread;
        self.unread = unread || (self.unread && failure.is_some());
        let passing = unread || failure.is_some_and(GitError::is_passing);
        asking == Some(Asking::Following) && passing && !again
    }

    /// Whether another may follow: not before the first one ended.
    fn over(&self, now: Instant) -> bool {
        self.until.is_some_and(|until| now > until)
    }
}

impl GitUi {
    /// Ends the status nobody asked for, if one runs. It is not owed: one may follow again.
    pub(crate) fn stop_following(&mut self) {
        if self.asking == Some(Asking::Following) {
            self.cancel();
        }
    }

    /// An index action wrote the index: the rows shown are from before it.
    pub(crate) fn index_written(&mut self) {
        self.hold.written = Some(Written::default());
        self.owed.everything();
        self.runs.asked(true);
    }

    /// The status that an index action owes ended without an answer, `stopped` by a file that
    /// the application wrote or by itself: whether it starts again, asked for here.
    pub(crate) fn starts_again(&mut self, stopped: bool) -> bool {
        let again = self.hold.starts_again(stopped, (self.clock)());
        if again {
            self.owed.everything();
            self.runs.asked(true);
        }
        again
    }

    /// The question `request` ended with `failure`: what the panel shows of it, what is said when
    /// the person asked, and what holds the next ones. Gives the snapshot that no longer shows.
    pub(crate) fn failed(
        &mut self,
        request: &Request,
        failure: GitFailure,
    ) -> Option<Arc<GitSnapshot>> {
        let whole = *request == Request::Status;
        let message = failure.message();
        let owed = self.hold.failed(whole, failure.kind);
        let error = match owed {
            true => Text::new(Msg::GitIndexRefreshFailed).arg(message),
            false => message.into(),
        };
        let asked = match request {
            Request::Status => std::mem::take(&mut self.asked) || owed,
            Request::Paths(_) => false,
            _ => true,
        };
        if asked {
            self.news = Some(error.clone());
        }
        self.error = Some(error);
        self.code = Some(failure.kind);
        if self.hold.holds() {
            self.owed = Owed::default();
        }
        // A failed status clears the snapshot it would have replaced.
        let status = whole || matches!(request, Request::Paths(_));
        let old = matches!(failure.kind, GitError::Stale | GitError::Uncertain);
        self.status.take_if(|_| status || old)
    }
}

/// The files that `operation` writes in the project unless it is refused, by their names from
/// the project's folder: the new one, called `name`, and the old one of a rename. `node` and
/// `parent` as in [`ExplorerSession::mutate`], before it runs.
pub(crate) fn written_names(
    session: &ExplorerSession,
    operation: Mutation,
    node: NodeId,
    parent: Option<NodeId>,
    name: &str,
) -> Vec<String> {
    let (folder, old) = match operation {
        Mutation::CreateDirectory => return Vec::new(),
        Mutation::CreateFile => (Some(node), None),
        Mutation::RenameFile => (parent, session.path(node)),
    };
    let new = folder.and_then(|folder| session.path(folder)).map(|path| {
        // The project's own folder has an empty path.
        let within = if path.is_empty() { "" } else { "/" };
        format!("{path}{within}{name}")
    });
    new.into_iter().chain(old).collect()
}

impl Workbench {
    /// The Explorer's root changed, or the disk changed through the application.
    pub(crate) fn git_sync(&mut self, disk: Option<DiskChange>, cx: &mut Context<Self>) {
        let root = self.explorer.session().root().map(|root| root.id);
        let git = &mut self.git;
        if root != git.root {
            // The previous root's work stops and its results are dropped.
            git.cancel();
            if let Some(store) = git.store.as_mut() {
                // The names of a whole index are freed off the interface's thread.
                self.explorer.tree.drop_later(store.revoke());
            }
            git.history_generation += 1;
            git.pending_history = false;
            git.clear_history();
            git.hold = Hold::default();
            git.generation += 1;
            git.rest = Rest::default();
            git.owed = Owed::default();
            if root.is_some() {
                git.owed.everything();
            }
            git.root = root;
            (git.asked, git.asked_history) = (false, false);
            // Another project's snapshot never shows.
            self.explorer.tree.mark(None);
            self.explorer.tree.drop_later(git.status.take());
            git.comparison = None;
            git.busy = git.running;
            git.error = None;
            git.code = None;
            if git.mode == GitMode::History && root.is_some() {
                git.pending_history = true;
            }
        } else if let (Some(change), Some(_)) = (disk, root) {
            if matches!(change, DiskChange::Paths { written: true, .. }) {
                git.history_generation += 1;
                git.pending_history = git.mode == GitMode::History;
                git.clear_history();
                if git.mode == GitMode::History {
                    git.comparison = None;
                }
            }
            // No snapshot is shown then, so what follows is about the whole project.
            git.hold.unfit &= !change.can_fit();
            match change {
                // Nothing is asked, so nothing is owed.
                _ if git.hold.holds() => {}
                DiskChange::Paths { names, .. } => {
                    for name in &names {
                        git.owed.path(name);
                    }
                    if git.asking == Some(Asking::Project) {
                        git.cancel();
                        git.owed.everything();
                    }
                }
                DiskChange::Everything => {
                    git.owed.everything();
                    git.hold.anew();
                    if git.asking == Some(Asking::Project) {
                        git.cancel();
                    }
                }
            }
            git.stop_following();
            // The snapshot shown stays until the next one replaces it.
            git.generation += 1;
            if git.mode == GitMode::Changes {
                git.comparison = None;
            }
            git.busy = git.running;
            if !git.hold.holds() {
                git.error = None;
                git.code = None;
            }
        }
        self.git.runs.asked(!self.git.owed.is_nothing());
        self.git_drain(cx);
        cx.notify();
    }

    /// A confirmed write left the file `now` on the disk, in the place of the one whose
    /// identity chain was `before` (`None`: there was none, or none the write knew): the
    /// Explorer's grant hears of it, and Git is asked about it.
    pub(crate) fn file_written(
        &mut self,
        before: Option<&str>,
        now: &Evidence,
        cx: &mut Context<Self>,
    ) {
        self.explorer_file_replaced(before, now);
        self.git_sync(self.git_changed_file(&now.path), cx);
    }

    /// What the file at the disk path `path`, just written, changes for Git: nothing outside
    /// the open project.
    pub(crate) fn git_changed_file(&self, path: &str) -> Option<DiskChange> {
        let (_, folder) = self.explorer.project_place()?;
        let names = document_fs::names_below(&folder, path)?;
        Some(DiskChange::Paths {
            names: vec![names.join("/")],
            written: false,
        })
    }

    /// Whether a deferred question could start now (checked every frame).
    pub(crate) fn git_wants_drain(&self) -> bool {
        let git = &self.git;
        git.root.is_some()
            && !git.running
            && git.comparison.is_none()
            && ((!git.owed.is_nothing() && !git.hold.holds())
                || (git.pending_history && git.mode == GitMode::History))
            && self.git_free()
    }

    /// Nothing else holds the disk: no Explorer or document operation, no Edit; and the window
    /// is not closing, which would stop what starts now.
    fn git_free(&self) -> bool {
        !self.explorer.busy
            && !self.documents.busy
            && !self.editing()
            && !self.window_closing()
            && self.explorer.root_descriptor().is_some()
    }

    /// `drain`: the next deferred history page, else the files owed, else the whole project.
    pub(crate) fn git_drain(&mut self, cx: &mut Context<Self>) {
        if self.git.running || self.git.comparison.is_some() || !self.git_free() {
            return;
        }
        if self.git.root.is_some() && self.git.pending_history && self.git.mode == GitMode::History
        {
            self.git.pending_history = false;
            self.git_history_read(Request::History, cx);
            return;
        }
        let git = &mut self.git;
        if git.hold.holds() {
            return;
        }
        // Some files' rows are put among the others', so there must be some, of the index as it
        // is now.
        let shown = git.status.is_some() && !git.hold.owes();
        let request = match shown.then(|| git.owed.take_paths()).flatten() {
            Some(paths) => Request::Paths(paths),
            None if self.search.review.applying => return,
            None if git.owed.take_everything() => Request::Status,
            None => return,
        };
        self.git_query(request, cx);
    }

    /// After a file's answer, once what was owed started: a status of the whole project, if
    /// nothing runs and the last one rested. If files change while it runs, it fails and what
    /// is shown stays ([`Rest::passes`]).
    pub(crate) fn git_follow(&mut self, cx: &mut Context<Self>) {
        let git = &self.git;
        let free = !git.running && git.comparison.is_none() && self.git_free();
        if !free || !git.rest.over((git.clock)()) {
            return;
        }
        self.git_query(Request::Status, cx);
        if let Some(asking) = self.git.asking.as_mut() {
            *asking = Asking::Following;
        }
    }

    /// "Atualizar Git" and the Explorer's "Atualizar" (`refresh`).
    pub(crate) fn git_refresh(&mut self, cx: &mut Context<Self>) {
        if self.git.root.is_none() || self.editing() {
            return;
        }
        let git = &mut self.git;
        (git.hold.in_doubt, git.hold.unfit) = (false, false);
        git.hold.anew();
        git.generation += 1;
        // The whole project's answer has the files owed until now.
        git.owed = Owed::default();
        git.owed.everything();
        git.runs.asked(true);
        git.asked = true;
        git.comparison = None;
        git.error = None;
        git.code = None;
        self.git_drain(cx);
        cx.notify();
    }
}
