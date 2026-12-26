//! Git's part of the application state that the trace and the test channel read
//! ([`crate::app_state`]): the snapshot's branch, counts and listed changes (each file by
//! its path relative to the opened project, the only path there), the mode, the comparison
//! and the history; and, in the test builds, how the last status query went ([`Runs`]): its
//! wait, its run per phase, the Git programs it started and its delivery to the window, in
//! numbers, with whether a status is pending and a failure's fixed code. The view tests also count the Git panels drawn
//! while a status is asked for or running, and those that drew the snapshot's lines.
use std::time::Duration;
#[cfg(any(test, feature = "automation"))]
use std::time::Instant;

use geppio_app_core::surfaces::GIT_CHANGES;
use geppio_core::apps::code::GitMode;
use geppio_core::git::{GitError, GitFailure, diff};

use crate::git_text;
use crate::git_timing::Phases;
use crate::i18n::Msg;
use crate::workbench::Workbench;

/// A moment the timed runs measure from: the clock read in the test builds, nothing read in
/// any other build.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment(#[cfg(any(test, feature = "automation"))] Instant);

#[cfg(any(test, feature = "automation"))]
impl Moment {
    /// Now.
    pub(crate) fn now() -> Self {
        Self(Instant::now())
    }

    /// The time since this moment.
    pub(crate) fn elapsed(self) -> Duration {
        self.0.elapsed()
    }
}

#[cfg(not(any(test, feature = "automation")))]
impl Moment {
    /// No moment: no clock is read outside the test builds.
    pub(crate) fn now() -> Self {
        Self()
    }

    /// No time: no clock is read outside the test builds.
    pub(crate) fn elapsed(self) -> Duration {
        Duration::ZERO
    }
}

/// How a status query went, from the moment it was asked for to its result on the window.
#[cfg(any(test, feature = "automation"))]
#[derive(Clone, Copy, Debug)]
struct Last {
    /// The number of changes of the snapshot, or the failure's code.
    outcome: Result<usize, &'static str>,
    /// Git was asked about some files alone, not about the whole project.
    scoped: bool,
    /// From the query asked for to its start: the disk held by another operation, a frame,
    /// a query still running.
    wait: Duration,
    /// The operation off the UI thread.
    run: Duration,
    /// The rest of the way: the task's start off the UI thread, and its result's way back to
    /// the window.
    deliver: Duration,
    /// The window taking it, up to the snapshot stored.
    apply: Duration,
    phases: Phases,
}

/// The status queries of a window, for the timed runs: the test builds keep the last one and
/// count those whose result the window took; any other build keeps nothing.
#[derive(Default)]
pub(crate) struct Runs {
    /// The first ask since the last start.
    #[cfg(any(test, feature = "automation"))]
    asked: Option<Instant>,
    /// The running query's start, and how long it waited for it.
    #[cfg(any(test, feature = "automation"))]
    started: Option<(Instant, Duration)>,
    /// How many queries began, and how many results the window took.
    #[cfg(any(test, feature = "automation"))]
    begun: u64,
    #[cfg(any(test, feature = "automation"))]
    applied: u64,
    #[cfg(any(test, feature = "automation"))]
    last: Option<Last>,
    /// View tests: the Git panels drawn while a status was asked for or running, and those of
    /// them that drew the snapshot's lines.
    #[cfg(test)]
    waiting: std::cell::Cell<(usize, usize)>,
    /// View tests: what holds each query back as it starts.
    #[cfg(test)]
    pub(crate) gate: Option<std::sync::Arc<crate::signal::Signal>>,
}

impl Runs {
    /// Whether a status query is asked for (it may wait): the first ask since the last start
    /// counts.
    pub(crate) fn asked(&mut self, asked: bool) {
        #[cfg(any(test, feature = "automation"))]
        if asked && self.asked.is_none() {
            self.asked = Some(Instant::now());
        }
        #[cfg(not(any(test, feature = "automation")))]
        let _ = asked;
    }

    /// A Git panel was drawn, while a status was asked for or running (`waiting`), with the
    /// snapshot's lines or (first) at all: the view tests count the panels drawn while
    /// waiting.
    pub(crate) fn drew_panel(&self, waiting: bool, lines: bool) {
        #[cfg(test)]
        if waiting {
            let (drawn, with_lines) = self.waiting.get();
            self.waiting.set(if lines {
                (drawn, with_lines + 1)
            } else {
                (drawn + 1, with_lines)
            });
        }
        #[cfg(not(test))]
        let _ = (waiting, lines);
    }

    /// View tests: the Git panels drawn while a status was asked for or running since the
    /// last call, and those of them that drew the snapshot's lines.
    #[cfg(test)]
    pub(crate) fn take_waiting_panels(&self) -> (usize, usize) {
        self.waiting.take()
    }

    /// The status query starts off the UI thread.
    pub(crate) fn started(&mut self) {
        #[cfg(any(test, feature = "automation"))]
        {
            let now = Instant::now();
            let waited = self
                .asked
                .take()
                .map(|asked| now.saturating_duration_since(asked));
            self.started = Some((now, waited.unwrap_or_default()));
            self.begun += 1;
        }
    }

    /// The window took the status query's result (`outcome`: the changes of the snapshot, or
    /// the failure), which was about some files alone (`scoped`) or everything, ran for `run`
    /// and reached the window at `entered`; what the run spent per phase is `phases`.
    pub(crate) fn applied(
        &mut self,
        outcome: Result<usize, GitError>,
        scoped: bool,
        run: Duration,
        entered: Moment,
        phases: Phases,
    ) {
        #[cfg(any(test, feature = "automation"))]
        {
            let entered = entered.0;
            let (started, wait) = self.started.take().unwrap_or((entered, Duration::ZERO));
            let ended = started.checked_add(run).unwrap_or(entered);
            self.applied += 1;
            self.last = Some(Last {
                outcome: outcome.map_err(GitError::code),
                scoped,
                wait,
                run,
                deliver: entered.saturating_duration_since(ended),
                apply: entered.elapsed(),
                phases,
            });
        }
        #[cfg(not(any(test, feature = "automation")))]
        let _ = (outcome, scoped, run, entered, phases);
    }
}

impl Workbench {
    /// The window took a status query's answer or `failure`, about some files alone (`scoped`)
    /// or about everything, which ran for `ran` off the UI thread and reached the window at `entered`,
    /// spending `phases`: the next frame shows it, and the timed runs read how it went.
    pub(crate) fn git_status_applied(
        &mut self,
        scoped: bool,
        failure: Option<GitFailure>,
        ran: Duration,
        entered: Moment,
        phases: Phases,
    ) {
        self.automation.shown(crate::automation::Shown::Git);
        let git = &mut self.git;
        let outcome = match failure {
            None => Ok(git.status.as_ref().map_or(0, |s| s.status().changes.len())),
            Some(failure) => Err(failure.kind),
        };
        git.runs.applied(outcome, scoped, ran, entered, phases);
    }

    /// The trace's view of Git: names and counts, and the changed files the panel lists by
    /// their path relative to the opened project (never an absolute path). The counts are
    /// of all the changes the snapshot holds.
    pub(crate) fn trace_git(&self) -> serde_json::Value {
        let git = &self.git;
        let snapshot = git.status.as_ref();
        let status = snapshot.map(|s| s.status());
        let count = |title: Msg| {
            let mut groups = snapshot.into_iter().flat_map(|s| s.groups());
            let group = groups.find(|(group, _)| group.title == title);
            group.map_or(0, |(group, _)| group.count)
        };
        let changes = snapshot.map(|s| {
            s.listed()
                .map(|c| format!("{}{} {}", c.index, c.working, c.name))
                .collect::<Vec<_>>()
        });
        let window = self.floating.get(&GIT_CHANGES);
        let bounds = self.floating_bounds_of(&GIT_CHANGES);
        serde_json::json!({
            "repo": status.is_some(),
            "branch": status.map(|s| git_text::status_branch(crate::i18n::current(), s).to_string()),
            "staged": count(Msg::GitGroupStaged),
            "unstaged": count(Msg::GitGroupUnstaged),
            "untracked": count(Msg::GitGroupUntracked),
            "changes": changes,
            "mode": match git.mode { GitMode::Changes => "changes", GitMode::History => "history" },
            // One that nobody asked for shows nothing and ends for whatever is: who drives the
            // application does not wait for it.
            "busy": git.engaged(),
            "error": git.code.map(GitError::code),
            "comparison": git.comparison.as_ref().map(|c| c.comparison.name.clone()),
            // The comparison's view: inline under the width breakpoint, and its sideways scroll.
            "comparisonInline": git.comparison.as_ref().map(|_| {
                1100f32.min(self.viewport.0 as f32 * 0.92) - 46.0 < diff::INLINE_BREAKPOINT
            }),
            "comparisonLeft": git.comparison.as_ref().map(|_| git.diff_left.round()),
            "history": git.history.as_ref().map(|h| h.commits.iter().map(|c| c.hash.clone()).collect::<Vec<_>>()),
            "commit": git.commit.as_ref().map(|c| c.hash.clone()),
            "window": window.map(|w| serde_json::json!({
                "bounds": bounds.map(|(x, y, w, h)| [x, y, w, h]),
                "moving": w.move_origin.is_some(),
                "dragging": w.drag.is_some(),
            })),
        })
    }

    /// The status queries, for the timed runs (the test builds only): whether one is asked
    /// for and has not started, or is to follow by itself and has not ended (`pending`); whether the
    /// next one that follows would wait for the rest of the last one (`rests`); how many began and
    /// how many results the window took; and the last one: its outcome (`changes`, or the failure's
    /// `error` code), whether it was about some files alone (`scope`: `paths` or `full`), its
    /// wait, run, delivery and application, the run's microseconds per phase, the Git programs
    /// it started and the files and bytes of its private copy. Numbers and fixed words only.
    #[cfg(any(test, feature = "automation"))]
    pub(crate) fn trace_git_runs(&self, cx: &gpui::App) -> serde_json::Value {
        use crate::git_queue::Asking;
        use crate::git_timing::Phase;
        let runs = &self.git.runs;
        let follows = self.git.asking == Some(Asking::Following) || self.git.follows_at().is_some();
        let us = |d: Duration| u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
        let last = runs.last.map(|last| {
            let phases: serde_json::Map<String, serde_json::Value> = Phase::ALL
                .iter()
                .map(|p| (p.key().to_owned(), last.phases.of(*p).into()))
                .collect();
            serde_json::json!({
                "changes": last.outcome.ok(),
                "error": last.outcome.err(),
                "scope": if last.scoped { "paths" } else { "full" },
                "waitUs": us(last.wait),
                "runUs": us(last.run),
                "deliverUs": us(last.deliver),
                "applyUs": us(last.apply),
                "phasesUs": phases,
                "programs": last.phases.programs,
                "copiedFiles": last.phases.files,
                "copiedBytes": last.phases.bytes,
            })
        });
        serde_json::json!({
            "pending": !self.git.owed.is_nothing() || follows,
            "rests": self.git.following.rests(crate::disk_follow::disk_now(cx)),
            "begun": runs.begun,
            "applied": runs.applied,
            "last": last,
        })
    }
}
