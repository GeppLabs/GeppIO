//! What the dialog asks of its project's inventory.
//!
//! The inventory starts with the first term that can be searched, once for a dialog
//! ([`search_fs::run_inventory`]). A pass over its names ([`Job::quick_page`]) may look at each
//! of them, so it runs off the interface's thread, one at a time: a text that is typed while one
//! runs has its own when that one returns, and an answer shows only while its question is the
//! last one ([`Asked`]). While the inventory runs, the list is asked for again [`POLL_MS`] after
//! each answer. While an operation of the Explorer has the grant the inventory cannot start: the
//! question waits for it, until another one takes its place ([`project::wait`]). An inventory that
//! is let go stops at once, and what it holds, which may be every name of a large project, is
//! dropped off that thread too ([`QuickOpenUi::let_go`]).

use std::sync::Arc;
use std::time::Duration;

use geppio_app_core::project;
use geppio_core::search::quick_open::{LIMITS, POLL_MS};
use geppio_core::search::scan::{Job, QuickJob, QuickPage, SystemClock};
use geppio_core::search::{Status, valid_query};
use gpui::{App, Context, Task};

use super::QuickOpenUi;
use crate::search_fs;
use crate::workbench::Workbench;

/// What the dialog asked last, and the pass over the names that runs.
#[derive(Default)]
pub(crate) struct Asked {
    /// The number of the question. Another text, a file that opens and a dialog that closes end
    /// one: what a pass found for it is not shown any more.
    question: u64,
    /// When the inventory is asked, or asked again: at a time, or when the grant is back.
    timer: Option<Task<()>>,
    /// A pass runs, for this question or for one that is over.
    ranking: bool,
    /// Another pass is due when that one returns.
    again: bool,
    /// Tests: what each [`Work`] waits for before it starts.
    #[cfg(test)]
    gates: [Option<Arc<crate::signal::Signal>>; 4],
    /// Tests: how many passes began.
    #[cfg(test)]
    passes: usize,
}

impl Asked {
    /// Ends the question: nothing more is asked or shown for it.
    pub(super) fn end(&mut self) {
        self.question += 1;
        self.timer = None;
        self.again = false;
    }

    pub(super) fn question(&self) -> u64 {
        self.question
    }

    pub(super) fn ranking(&self) -> bool {
        self.ranking
    }
}

impl QuickOpenUi {
    /// Lets the inventory go: its walk stops, and what it holds is dropped apart.
    pub(super) fn let_go(&mut self, cx: &App) {
        self.job_root = None;
        let Some(job) = self.scanner.let_go() else {
            return;
        };
        #[cfg(test)]
        let starts = self.asked.starts(Work::LetGo, cx);
        let drops = cx.background_executor().spawn(async move {
            #[cfg(test)]
            starts.await;
            job.revoke_all();
        });
        drops.detach();
    }
}

impl Workbench {
    /// Whether `question` still waits for an answer: the dialog is open with a term that can be
    /// searched, and no file opens.
    fn quick_open_asks(&self, question: u64) -> bool {
        let q = &self.quick_open;
        q.asked.question == question
            && q.root.is_some()
            && valid_query(&q.query)
            && q.visible
            && !q.opening
            && !self.editing()
    }

    /// Asks for the list in `ms`, unless the question is over by then.
    pub(super) fn quick_open_schedule(&mut self, ms: u64, cx: &mut Context<Self>) {
        let question = self.quick_open.asked.question;
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ms))
                .await;
            let _ = this.update(cx, |this, cx| this.quick_open_fetch(question, cx));
        });
        self.quick_open.asked.timer = Some(timer);
    }

    /// `fetch()`: starts the dialog's inventory once, then ranks it for the current term.
    fn quick_open_fetch(&mut self, question: u64, cx: &mut Context<Self>) {
        if !self.quick_open_asks(question) {
            return;
        }
        let job = self.quick_open.scanner.current();
        if let Some(job) = job.or_else(|| self.quick_open_start(cx)) {
            self.quick_open_rank(job, cx);
        }
    }

    /// Asks for the list when no operation of the Explorer has the grant any more, unless the
    /// question is over by then.
    fn quick_open_wait(&mut self, cx: &mut Context<Self>) {
        let question = self.quick_open.asked.question;
        let back = move |this: &mut Self, cx: &mut Context<Self>| {
            let back = !this.project.is_lent();
            back.then(|| this.quick_open_fetch(question, cx))
        };
        let waits = cx.spawn(async move |this, cx| {
            project::wait(&this, None, cx, back).await;
        });
        self.quick_open.asked.timer = Some(waits);
    }

    /// The dialog's inventory, started; none while it has to wait, and then the list is asked
    /// for again.
    fn quick_open_start(&mut self, cx: &mut Context<Self>) -> Option<Arc<QuickJob>> {
        // One scanner per window: a revoked inventory still returning comes first.
        if self.quick_open.scanner.scanning() {
            self.quick_open.pending = true;
            return None;
        }
        let Some(grant) = self.project.grant() else {
            self.quick_open_wait(cx);
            return None;
        };
        let (root, store) = grant?;
        let q = &mut self.quick_open;
        if Some(root) != q.root {
            return None;
        }
        q.next_job += 1;
        let job = Job::quick(q.next_job, LIMITS, Box::new(SystemClock::start()));
        let job = self.git.following.ignored_last(job);
        q.scanner.begin(job.clone());
        q.job_root = Some(root);
        let scan = job.clone();
        #[cfg(test)]
        let starts = q.asked.starts(Work::Walk, cx);
        let task = cx.background_executor().spawn(async move {
            #[cfg(test)]
            starts.await;
            search_fs::run_inventory(&scan, &store, root);
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| {
                let q = &mut this.quick_open;
                q.scanner.finished();
                if std::mem::take(&mut q.pending) {
                    let question = q.asked.question;
                    this.quick_open_fetch(question, cx);
                }
            });
        })
        .detach();
        Some(job)
    }

    /// Ranks what the inventory has by now for the current term, off the interface's thread: at
    /// once, or when the pass that runs returns.
    fn quick_open_rank(&mut self, job: Arc<QuickJob>, cx: &mut Context<Self>) {
        let q = &mut self.quick_open;
        if q.asked.ranking {
            q.asked.again = true;
            return;
        }
        q.asked.ranking = true;
        #[cfg(test)]
        let starts = q.asked.starts(Work::Pass, cx);
        let (question, query) = (q.asked.question, q.query.clone());
        let pass = cx.background_executor().spawn(async move {
            #[cfg(test)]
            starts.await;
            job.quick_page(&query)
        });
        cx.spawn(async move |this, cx| {
            let page = pass.await;
            let _ = this.update(cx, |this, cx| this.quick_open_ranked(question, page, cx));
        })
        .detach();
    }

    /// The pass for `question` returned: its list shows if that is still the question, and
    /// otherwise what was asked meanwhile has its own pass.
    fn quick_open_ranked(&mut self, question: u64, page: QuickPage, cx: &mut Context<Self>) {
        let asked = &mut self.quick_open.asked;
        asked.ranking = false;
        let (again, last) = (std::mem::take(&mut asked.again), asked.question);
        if !self.quick_open_asks(question) {
            if again {
                self.quick_open_fetch(last, cx);
            }
            return;
        }
        if page.status == Status::Running {
            self.quick_open_schedule(POLL_MS, cx);
        }
        let q = &mut self.quick_open;
        let same = q.error.is_none() && q.page.as_ref().is_some_and(|shown| alike(shown, &page));
        q.page = Some(page);
        q.error = None;
        self.quick_open_say(cx);
        if !same {
            cx.notify();
        }
    }
}

/// Whether the dialog shows the same for both: how many entries the walk visited is not said.
fn alike(one: &QuickPage, other: &QuickPage) -> bool {
    one.status == other.status && one.truncated == other.truncated && one.items == other.items
}

/// Tests: what the dialog leaves to other threads, each piece held back as it starts when a test
/// says so.
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Work {
    Walk,
    Pass,
    Open,
    LetGo,
}

#[cfg(test)]
impl Asked {
    /// Holds every `work` back as it starts, until it is released.
    pub(crate) fn pause(&mut self, work: Work) {
        self.gates[work as usize] = Some(Arc::default());
    }

    /// Lets the `work` held back run; the next ones are held back too.
    pub(crate) fn release(&self, work: Work) {
        if let Some(gate) = &self.gates[work as usize] {
            gate.notify();
        }
    }

    /// What comes before `work`: it is held back while a test says so, and then it is not on the
    /// interface's thread.
    pub(super) fn starts(
        &mut self,
        work: Work,
        cx: &App,
    ) -> impl Future<Output = ()> + Send + use<> {
        self.passes += usize::from(work == Work::Pass);
        let gate = self.gates[work as usize].clone();
        let executor = cx.background_executor().clone();
        async move {
            if let Some(gate) = gate {
                gate.wait().await;
            }
            assert!(!executor.is_main_thread(), "on the interface's thread");
        }
    }

    pub(crate) fn passes(&self) -> usize {
        self.passes
    }
}
