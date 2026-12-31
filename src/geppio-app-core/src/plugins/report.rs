//! What happened on the plugins' thread, as the application takes it: one [`Report`] behind a
//! lock held only to put values in it or to take them out, never while the host works.
//!
//! Everything in it is bounded however late the application takes it: an answer waits for each
//! message at most, and no more than [`INBOX`] messages are out (asked and not answered, or
//! answered and not taken), and [`RESERVED`] more of those that take away what a plugin may do; one
//! copy of what a screen shows of each plugin, which holds its log, is out at a time; problems
//! merge with the identical ones; plugins are a set, and each has one standing, the last. What the
//! plugins changed in the interface is taken from the host only once the last of it was taken: the
//! host keeps the latest of each until then, and a queue of trees would have no end.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use geppio_plugin_host::broker::{InterfaceChange, Saved, Standing};
use geppio_plugin_host::grants_file::{Problems, Reported};
use geppio_plugin_host::{
    DataProblems, FileState, HostError, InstallationId, OwnFile, OwnFiles, StoreProblem,
};

use super::message::{Answer, Message, RequestNo};
use super::{INBOX, RESERVED, RuntimeProblem, SendProblem};
use crate::signal::Signal;

/// The most problems of the grants file kept until they are taken; more are left out, so the
/// first one, that the file could not be read, always stays.
const PROBLEMS: usize = 64;

/// Why the plugins' thread is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Over {
    /// The application ended it.
    Ended,
    /// The runtime could not be made: no file was read and no plugin ran.
    NoRuntime(RuntimeProblem),
    /// What the writer was given before was not done within [`LOAD_BOUND`](super::LOAD_BOUND), and
    /// it may hold the last saves of an earlier host: nothing was read, nothing was written and no
    /// plugin ran. Nothing starts it again by itself.
    WritesLate,
    /// A defect of the host itself. Nothing starts it again by itself.
    Panicked,
}

/// What happened since the last [`Plugins::take`](super::Plugins::take).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The answers to messages, in the order they were read.
    pub answers: Vec<(RequestNo, Answer)>,
    /// A host started, and this became on disk of what the grants file held of the plugins that
    /// are not among [`Start::known`](super::Start::known), and of what
    /// [`Start::policy`](super::Start::policy) forbids: for those new at this start, what the
    /// answer to [`Message::Install`] is for one installed later. It comes before every answer.
    pub started: Option<Saved>,
    /// The plugins the host refused as it started, and why; the others run.
    pub refused: Vec<(InstallationId, HostError)>,
    /// Problems with the stored grants.
    pub grant_problems: Vec<Reported>,
    /// Problems with plugins' own data.
    pub data_problems: Vec<StoreProblem>,
    /// How the host's files that moved stand now: what the problems above come to. One stands so
    /// until it is here again, and one that never was is well.
    pub files: BTreeMap<OwnFile, FileState>,
    /// The plugins whose run state, instance, ends or log moved, for a screen that shows one
    /// to ask for it again. Nobody is woken for it alone: a plugin that writes in its log every
    /// second draws no window every second.
    pub changed: BTreeSet<InstallationId>,
    /// How the plugins whose standing moved stand now; `None` for one that is there no more.
    pub standing: BTreeMap<InstallationId, Option<Standing>>,
    /// What the plugins and the host changed in the interface, in the order to follow it, until the
    /// hand-over: what changed since waits for the next one.
    pub interface: Vec<InterfaceChange>,
    /// The longest a message waited before it was read, among those answered here.
    pub waited: Duration,
    /// Why the thread is over, once it is. All it told of the interface before is over too, and so
    /// is each standing, so `interface` and `standing` beside it are of a host started since. A
    /// message sent before it that has no answer may or may not have been done; after
    /// [`Over::Panicked`] an answer that was left out may be of one that was.
    pub over: Option<Over>,
    /// The end of the application ([`Plugins::leave`](super::Plugins::leave)) did not wait for all
    /// that was left to do: the thread or a write was late, so what the plugins or the person
    /// changed last may not be on the disk.
    pub late: bool,
}

/// Where a host and the writer's thread leave the problems with the host's files. The writer goes
/// on after the host is gone, so these are looked at after it too.
#[derive(Clone, Debug, Default)]
pub(super) struct Lists {
    pub(super) grants: Problems,
    pub(super) data: DataProblems,
    pub(super) files: OwnFiles,
}

impl Report {
    /// Drops what may no longer be followed `passed` after it was handed over: a request to bring a
    /// surface into view or to move the focus counts for a short while after the person's act, and
    /// takes their attention from what they do now when it is followed later.
    fn grow_old(&mut self, passed: Duration) {
        let passed = u64::try_from(passed.as_millis()).unwrap_or(u64::MAX);
        self.interface.retain_mut(|change| match change {
            InterfaceChange::Show { left_ms, .. } | InterfaceChange::Focus { left_ms, .. } => {
                *left_ms = left_ms.saturating_sub(passed);
                *left_ms > 0
            }
            _ => true,
        });
    }

    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        *self == Report::default()
    }

    /// Whether it says something that is to be acted on, whether or not anything shows a plugin.
    fn calls(&self) -> bool {
        !self.answers.is_empty()
            || self.started.is_some()
            || !self.refused.is_empty()
            || !self.grant_problems.is_empty()
            || !self.data_problems.is_empty()
            || !self.files.is_empty()
            || self.over.is_some()
            || self.late
    }

    /// Whether it says something that what shows a plugin goes by.
    fn shows(&self) -> bool {
        !self.interface.is_empty() || !self.standing.is_empty()
    }

    /// Adds what happened after it.
    pub(super) fn add(&mut self, later: Report) {
        self.answers.extend(later.answers);
        self.started = later.started.or_else(|| self.started.take());
        self.refused.extend(later.refused);
        for problem in later.grant_problems {
            let same = self
                .grant_problems
                .iter_mut()
                .find(|kept| kept.problem == problem.problem);
            if let Some(kept) = same {
                kept.times = kept.times.saturating_add(problem.times);
            } else if self.grant_problems.len() < PROBLEMS {
                self.grant_problems.push(problem);
            }
        }
        for problem in later.data_problems {
            if !self.data_problems.contains(&problem) {
                self.data_problems.push(problem);
            }
        }
        self.files.extend(later.files);
        self.changed.extend(later.changed);
        self.standing.extend(later.standing);
        self.interface.extend(later.interface);
        self.waited = self.waited.max(later.waited);
        self.over = later.over.or_else(|| self.over.take());
        self.late |= later.late;
    }
}

#[derive(Debug, Default)]
struct Kept {
    report: Report,
    /// The messages out: asked and not done yet, or answered and not taken yet.
    out: usize,
    /// The [`Message::Show`] of each plugin among them.
    shows: BTreeMap<InstallationId, RequestNo>,
    /// When the `interface` of the report was left here.
    handed: Option<Instant>,
    /// The thread left what changed in the interface with the host, since the last of it was still
    /// here: once that is taken, the thread is to look again.
    behind: bool,
    /// Nothing shows a plugin ([`Start::shown`](super::Start::shown)).
    unseen: bool,
    /// A message found no room since the last report was taken: whoever sent it waits for some.
    refused: bool,
    /// Those of the last host.
    lists: Lists,
}

/// Where the thread leaves what happened and the application takes it.
#[derive(Default)]
pub(super) struct Out {
    kept: Mutex<Kept>,
    changed: Arc<Signal>,
    /// Told how the thread is about to sleep, each time.
    #[cfg(test)]
    rests: Mutex<Option<std::sync::mpsc::Sender<super::cycle::Next>>>,
}

impl Out {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Leaves `news`, if any, and wakes whoever waits for them: for what is to be acted on
    /// ([`Report::calls`]), and where something shows a plugin for what that goes by
    /// ([`Report::shows`]). That a plugin only moved waits for the next of these.
    pub(super) fn put(&self, news: Report) {
        self.put_after(0, news);
    }

    /// As [`Out::put`], `done` more messages being done that have no answer: there is room for as
    /// many others, which wakes only who found none.
    pub(super) fn put_after(&self, done: usize, news: Report) {
        if news.is_empty() && done == 0 {
            return;
        }
        let mut kept = self.kept();
        kept.out = kept.out.saturating_sub(done);
        let room = done > 0 && std::mem::take(&mut kept.refused);
        let wakes = room || news.calls() || (news.shows() && !kept.unseen);
        if !news.interface.is_empty() {
            kept.handed = Some(Instant::now());
        }
        kept.report.add(news);
        drop(kept);
        if wakes {
            self.changed.notify();
        }
    }

    /// Leaves how the thread ended and `tell`s that it is over in one step, so whoever finds
    /// the one finds the other.
    pub(super) fn end(&self, over: Over, tell: impl FnOnce()) {
        let mut kept = self.kept();
        kept.report.over = Some(over);
        kept.report.standing.clear();
        let shown = std::mem::take(&mut kept.report.interface);
        kept.behind = false;
        tell();
        drop(kept);
        self.changed.notify();
        // Whole trees, which the interface would wait for behind the lock.
        drop(shown);
    }

    /// A host begins that leaves its problems in `lists`. What came into those of the last one
    /// after it was gone is told first: its writes are over.
    pub(super) fn follow(&self, lists: Lists) {
        self.look_back(false);
        self.kept().lists = lists;
    }

    /// Leaves the problems that came since the host looked last, and whether the application's end
    /// was too `late` for some of what was left to do.
    pub(super) fn look_back(&self, late: bool) {
        let lists = self.kept().lists.clone();
        self.put(Report {
            grant_problems: lists.grants.take(),
            data_problems: lists.data.take(),
            files: lists.files.take(),
            late,
            ..Report::default()
        });
    }

    /// Takes, at `now`, everything left since the last time and still of use; and whether the
    /// thread is to look again, for what changed in the interface meanwhile.
    pub(super) fn take(&self, now: Instant) -> (Report, bool) {
        let mut kept = self.kept();
        let mut report = std::mem::take(&mut kept.report);
        kept.refused = false;
        kept.out = kept.out.saturating_sub(report.answers.len());
        kept.shows
            .retain(|_, show| !report.answers.iter().any(|(no, _)| no == show));
        let (handed, behind) = (kept.handed.take(), std::mem::take(&mut kept.behind));
        drop(kept);
        if let Some(handed) = handed {
            report.grow_old(now.saturating_duration_since(handed));
        }
        (report, behind)
    }

    /// Whether what changed in the interface may be left here: something shows it, and all that was
    /// is taken. When it is not, whoever takes it is told to have the thread look again: so it is
    /// asked only when there is something to leave.
    pub(super) fn takes_interface(&self) -> bool {
        let mut kept = self.kept();
        if kept.unseen {
            return false;
        }
        kept.behind = !kept.report.interface.is_empty();
        !kept.behind
    }

    /// Counts `message`, the number `no`, out; refused when as many as allowed are, or when the
    /// same was asked and its answer not taken.
    pub(super) fn ask(&self, no: RequestNo, message: &Message) -> Result<(), SendProblem> {
        let mut kept = self.kept();
        let most = if message.takes_away() {
            INBOX + RESERVED
        } else {
            INBOX
        };
        if kept.out >= most {
            kept.refused = true;
            return Err(SendProblem::Full);
        }
        if let Message::Show(id) = message {
            if kept.shows.contains_key(id) {
                return Err(SendProblem::Asked);
            }
            kept.shows.insert(*id, no);
        }
        kept.out += 1;
        Ok(())
    }

    /// The message `no`, counted out, was not sent.
    pub(super) fn withdraw(&self, no: RequestNo) {
        let mut kept = self.kept();
        kept.refused = true;
        kept.out = kept.out.saturating_sub(1);
        kept.shows.retain(|_, show| *show != no);
    }

    /// Another thread starts, what its plugins draw `shown` or not: what the last one never
    /// answered is no longer out, and what it told of its own start is not of this one's.
    pub(super) fn restart(&self, shown: bool) {
        let mut kept = self.kept();
        (kept.unseen, kept.refused) = (!shown, false);
        let Kept {
            report, out, shows, ..
        } = &mut *kept;
        report.started = None;
        *out = report.answers.len();
        shows.retain(|_, show| report.answers.iter().any(|(no, _)| no == show));
    }

    pub(super) fn changed(&self) -> Arc<Signal> {
        Arc::clone(&self.changed)
    }

    /// What is left and not taken, and whether the thread left something behind.
    #[cfg(test)]
    pub(super) fn peek<T>(&self, look: impl FnOnce(&Report, bool) -> T) -> T {
        let kept = self.kept();
        look(&kept.report, kept.behind)
    }

    /// Tells the test that watches how the thread is about to sleep.
    #[cfg(test)]
    pub(super) fn rests(&self, next: super::cycle::Next) {
        let watched = self.rests.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tell) = &*watched {
            let _ = tell.send(next);
        }
    }

    /// Has `tell` told how the thread sleeps, from here on.
    #[cfg(test)]
    pub(super) fn watch(&self, tell: std::sync::mpsc::Sender<super::cycle::Next>) {
        *self.rests.lock().unwrap_or_else(PoisonError::into_inner) = Some(tell);
    }
}
