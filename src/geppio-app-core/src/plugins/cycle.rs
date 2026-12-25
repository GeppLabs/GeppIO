//! One cycle of the plugins' thread, without its waiting: the messages that came, the host's
//! tick, one bounded slice of plugin code, and what the interface would show differently. The
//! thread sleeps between two cycles as [`Next`] says; tests drive cycles on their own thread
//! with a clock set by hand.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use geppio_fs::Disk;
use geppio_plugin_host::broker::{Broker, EXPIRY_CHECK_MS, Numbers, PluginMark, Setup};
use geppio_plugin_host::grants_file::Problems;
use geppio_plugin_host::{
    Clock, Control, DataFiles, DataStore, Due, GrantStore, GrantsFile, InstallationId, MemoryStore,
    PluginHost, PluginRuntime, Pumped, Time, Wake,
};

use super::message::{Installed, Message};
use super::report::{Out, Report};
use super::thread::{Letter, Seat};
use super::waiting::{Asked, Waiting};
use super::{ROUND, SAVE_BOUND, SLICE_MS, Start};

/// How the thread waits for its next cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// Not at all: work is left. The messages that came meanwhile are read first.
    Again,
    /// For a letter, at most this long: something is due then.
    After(Duration),
    /// For a letter, however long it takes: no timer runs, and nothing wakes the thread.
    Wait,
}

/// The host and what the application was last told of it.
pub(super) struct Cycle<R: PluginRuntime, D: Disk> {
    host: PluginHost<R, D>,
    /// The grants file's problems, when there is a file.
    problems: Option<Problems>,
    marks: BTreeMap<InstallationId, PluginMark>,
    waiting: Waiting,
}

impl<R: PluginRuntime, D: Disk> Cycle<R, D> {
    /// A host with no plugin yet, over `start`'s grants and data, naming what it makes by
    /// `numbers`; and the plugins to install.
    pub(super) fn open(
        start: Start<D>,
        (wake, numbers): (Wake, Arc<Numbers>),
        runtime: R,
        clock: Box<dyn Clock>,
    ) -> (Cycle<R, D>, Vec<Installed>) {
        let Start {
            installed,
            known,
            folder,
            policy,
            trust,
            locale,
        } = start;
        let (mut grants, mut file) = (GrantStore::new(), None);
        let mut data: Box<dyn DataStore> = Box::new(MemoryStore::new());
        if let Some((profile, writer)) = folder {
            let stored =
                GrantsFile::new(profile.clone(), Some(writer.clone())).waking(wake.clone());
            // A file that cannot be read is among its problems, gives no grant and is never written
            // over.
            let now = Time::from_millis(clock.wall_ms());
            grants = stored.load(&known, now).unwrap_or_default();
            file = Some(stored);
            data = Box::new(DataFiles::new(profile, Some(writer)).waking(wake));
        }
        let problems = file.as_ref().map(GrantsFile::problems);
        let broker = Broker::new(Setup {
            grants,
            file,
            policy,
            trust,
            locale,
            save_bound: SAVE_BOUND,
            data,
            numbers,
            known,
        });
        let cycle = Cycle {
            host: PluginHost::new(broker, runtime, clock),
            problems,
            marks: BTreeMap::new(),
            waiting: Waiting::default(),
        };
        (cycle, installed)
    }

    /// Installs what the application has, one the host refuses left out and told; takes out of the
    /// grants file what the load left out; and starts those that start with the host.
    pub(super) fn install(&mut self, installed: Vec<Installed>, out: &Out) {
        let mut news = Report::default();
        for plugin in installed {
            let id = plugin.installation.id();
            let outcome = plugin.install(&mut self.host.control(), Control::install);
            if let Err(error) = outcome {
                news.refused.push((id, error));
            }
        }
        news.started = Some(self.host.control().settle());
        self.host.start_up();
        out.put(news);
    }

    /// One cycle: of `first`, if a letter ended the wait, and of the letters that came, those that
    /// go first ([`Waiting::forward`]) and at most [`ROUND`] others, one install at most among
    /// these; the tick; a slice of plugin code; and what moved, left for the application, with what
    /// changed in the interface when the last of that was taken. Once the end is asked nothing more
    /// is begun.
    pub(super) fn turn(&mut self, first: Option<Letter>, seat: &Seat) -> Next {
        let mut news = Report::default();
        self.waiting
            .add(first.into_iter().chain(seat.inbox.try_iter()));
        let first = self.waiting.forward();
        for done in 0..first + ROUND {
            // Asked while one of them waited for the disk: the others are the end's to sort.
            if seat.fate.asked() {
                break;
            }
            let Some(asked) = self.waiting.pop() else {
                break;
            };
            let installs = matches!(asked.message, Message::Install(_));
            self.read(asked, &mut news);
            // It may have waited for the disk: what came meanwhile is sorted before the next one.
            if installs && done >= first {
                break;
            }
        }
        // What was done is told before anything else runs: a defect of the host after this leaves
        // no answer out.
        seat.out.put(std::mem::take(&mut news));
        if seat.fate.asked() {
            return Next::Again;
        }
        // A save of the tick's own that failed is among the grants file's problems already.
        let _ = self.host.tick();
        let pumped = self.host.pump(SLICE_MS);
        self.look(&mut news);
        if seat.out.takes_interface() {
            news.interface = self.host.control().interface_changes();
        }
        seat.out.put(news);
        if pumped == Pumped::More || !self.waiting.is_empty() {
            return Next::Again;
        }
        match self.host.next_due() {
            Due::Now => Next::Again,
            Due::At(at) => {
                // The clock goes on while the computer sleeps, and the wait does not: no wait is
                // so long that what is due comes later than this.
                let left = at.since(self.host.now().monotonic).min(EXPIRY_CHECK_MS);
                Next::After(Duration::from_millis(left))
            }
            Due::Never => Next::Wait,
        }
    }

    /// The end was asked: what of the grants is not on disk goes to the writer, and so does, of the
    /// messages not done, what changes for good what is stored
    /// ([`Message::lasts`](super::Message)). Nothing waits for the disk: whoever asked for the end
    /// flushes the writer. No plugin runs any more, and nothing more is told of the interface.
    pub(super) fn close(&mut self, first: Option<Letter>, seat: &Seat) {
        let mut news = Report::default();
        // A save that cannot be queued is among the grants file's problems.
        let _ = self.host.control().leave();
        self.waiting
            .add(first.into_iter().chain(seat.inbox.try_iter()));
        while let Some(asked) = self.waiting.pop() {
            if asked.message.lasts() {
                self.read(asked, &mut news);
            }
        }
        self.look(&mut news);
        seat.out.put(news);
    }

    fn read(&mut self, asked: Asked, news: &mut Report) {
        let Asked { no, sent, message } = asked;
        let waited = sent.elapsed();
        news.waited = news.waited.max(waited);
        let now = self.host.now();
        let answer = message.after(waited).apply(&mut self.host.control(), now);
        news.answers.push((no, answer));
    }

    /// The problems since the last look, and the plugins that moved.
    fn look(&mut self, news: &mut Report) {
        if let Some(problems) = &self.problems {
            news.grant_problems = problems.take();
        }
        news.data_problems = self.host.control().data_problems();
        let broker = self.host.broker();
        let mut installed = 0;
        for (id, mark) in broker.marks() {
            installed += 1;
            if self.marks.insert(id, mark) != Some(mark) {
                news.changed.insert(id);
            }
        }
        if self.marks.len() > installed {
            self.marks.retain(|id, _| {
                let here = broker.run_state(*id).is_some();
                if !here {
                    news.changed.insert(*id);
                }
                here
            });
        }
    }

    /// The host, for the tests that set it up by hand.
    #[cfg(test)]
    pub(super) fn host(&mut self) -> &mut PluginHost<R, D> {
        &mut self.host
    }
}
