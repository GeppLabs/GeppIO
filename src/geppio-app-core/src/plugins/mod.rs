//! The plugins' thread, as the application holds it (`docs/architecture/plugins.md`, "Time
//! and the plugins' thread"): the plugin host and every plugin run on one thread of their own,
//! and the interface asks and reads through [`Plugins`] without ever waiting for it.
//!
//! - **In:** [`Plugins::send`] queues a [`Message`] and returns; the thread reads the waiting
//!   ones, at most [`ROUND`] and those that go first, before each slice of plugin code. Those that
//!   take away what a plugin may do go first, and all of them, so Stop acts within one slice and
//!   one turn, whatever a plugin does and however much waits. The disk holds it, up to
//!   [`SAVE_BOUND`] each time: for the install that is being done, for each uninstall before it and
//!   for an install of the same plugin. Past [`INBOX`] messages out, `send` answers `Full`; they
//!   have [`RESERVED`] places more.
//! - **What each plugin may see of the projects** is no message: [`Plugins::set_projects`] leaves
//!   the latest of it in one place, which the host reads for each answer. So a full inbox, a busy
//!   thread or one that panicked keeps nothing of what was taken back, and nobody waits for it.
//! - **Out:** what happened is one [`Report`], taken with [`Plugins::take`] when
//!   [`Plugins::changed`] says so, at most twice per cycle: once for the answers, once for the
//!   rest. What the plugins draw and set waits with the host, the latest of each, until the last
//!   of it was taken: an interface that is late is handed the present, not a queue. So does what
//!   they draw and set out of view, until something of it is in view: nobody is woken for that, nor
//!   for a message that was only read, nor because a plugin moved. Where nothing shows a plugin
//!   ([`Start::shown`]) all of it stays there.
//! - **At rest:** the thread sleeps until the first moment the host has something to do, and
//!   without a timer when there is none: a plugin that does nothing costs nothing.
//! - **The end:** [`Plugins::leave`] ends it within a bound and then flushes the writer. What the
//!   disk refuses then is lost, which the last [`Report`] says, and so are the messages not read,
//!   but for the uninstalls: a host does them before it goes, so one is lost only where none came
//!   to be ([`Over::NoRuntime`], [`Over::WritesLate`]). A plugin in the middle of a long turn makes
//!   the thread late; the process then ends anyway, and what is lost is what was not handed to the
//!   writer yet: of plugins' data, what came in that turn and in the 5 s before it (30 s for data
//!   above 128 KiB), or since its last write that succeeded when the one after failed; a save of
//!   the grants that failed and waited to be tried again; and every message not read. The grants of
//!   a plugin whose uninstall was lost so go at the next start all the same ([`Start::known`]); its
//!   data stays.
//! - **A panic** of a plugin's runtime is that plugin's failure; one of the host itself ends
//!   the thread, told as [`Over::Panicked`], and so does a runtime that can run nothing any more
//!   ([`PluginRuntime::broken`]); the application goes on without plugins. What was
//!   not saved of the grants, and the messages not read, are lost as above.
//!
//! Nothing runs before the first plugin that is to run: a start with none, or with disabled ones
//! alone, makes no thread, no runtime, and reads no file. The runtime is the caller's: this crate
//! names no engine.

mod cycle;
mod message;
mod projects;
mod report;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
mod thread;
mod waiting;

#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::Builder;
use std::time::{Duration, Instant};

use geppio_fs::{Disk, Profile, Writer};
use geppio_plugin_api::Locale;
use geppio_plugin_host::authority::Policy;
use geppio_plugin_host::broker::Numbers;
use geppio_plugin_host::{Clock, Installation, PluginRuntime, ProjectViews, Views, Wake};

pub use message::{Answer, Did, Installed, Message, RequestNo, Shown};
pub use projects::{Known, Viewers, listed_as};
pub use report::{Over, Report};

use crate::signal::Signal;
use report::Out;
use thread::{Fate, Letter, Seat};
use waiting::Asked;

/// The thread's name: the crash report tells a failure there from one of the application's own by
/// it.
pub const THREAD_NAME: &str = "geppio-plugins";

/// How long plugin code runs before the waiting messages are read again, in ms: a message
/// waits at most that and one turn, unless [`ROUND`] others wait before it, or one that waits for
/// the disk. By arithmetic, not by measure: short enough that Stop answers at once, long enough
/// that a tick is a small part of it.
pub const SLICE_MS: u64 = 20;

/// The most messages read before plugins run again, besides those that go first, so a flood of them
/// holds no plugin back.
pub const ROUND: usize = 64;

/// The most messages out at a time, not answered yet or their answer not taken. By arithmetic,
/// not by measure: one per frame for a whole turn of ten seconds is 600.
pub const INBOX: usize = 1_024;

/// The places beyond [`INBOX`] for the messages that take away what a plugin may do: what the
/// person did in a plugin that does not answer never keeps them from stopping it.
pub const RESERVED: usize = 64;

/// The places of the inbox for what only wakes the thread, beside those of the messages. Nothing
/// is lost past them: a full inbox wakes it as well.
const WAKES: usize = 64;

/// How long a change the person waits for (a revocation, an uninstall, an install over what an
/// earlier one left) waits for the disk, each, on the plugins' thread. Half of what
/// [`Plugins::leave`] gives that thread at the exit; past it the change is answered as not saved
/// yet, and saved again at the next tick.
pub const SAVE_BOUND: Duration = Duration::from_millis(500);

/// How long a start waits for the writer to do what it was given before, which may be the last
/// saves of an earlier host of this process. Past it nothing is read and no plugin runs
/// ([`Over::WritesLate`]): the files may be older than what the person took back, or than the data
/// a plugin kept. At the first start of a process there was no earlier host.
pub const LOAD_BOUND: Duration = Duration::from_secs(5);

/// What the host starts from.
#[derive(Debug)]
pub struct Start<D: Disk> {
    /// The plugins to run: every one the application has and whose files it could read, the
    /// disabled ones with them.
    pub installed: Vec<Installed>,
    /// Every plugin that was installed before this start, one whose files cannot be read now with
    /// them. Only these keep their stored grants. One of `installed` that is not here is new, and
    /// starts with none, whatever one with its id left; one that is in neither list was
    /// uninstalled, and what the file holds of it goes as the host starts. One that is only here
    /// can be uninstalled, and its number is given to no other. Whoever could not read which
    /// plugins there are has no list to give here, and starts none ([`Known`]).
    ///
    /// One that was new stays new, and out of this list, until the file holds nothing of an
    /// earlier one: the answer to its [`Message::Install`] says so, or [`Report::started`] when it
    /// was new at a start ([`Saved::Written`](geppio_plugin_host::broker::Saved::Written) or
    /// [`Saved::Unchanged`](geppio_plugin_host::broker::Saved::Unchanged), and nothing else, no
    /// answer included). The same goes for the list of projects, which may still share one with
    /// the earlier: whoever keeps this list has to know that it does not ([`Viewers::gone`]).
    pub known: Vec<Installation>,
    /// Where the grants and plugins' own data are kept, and what writes there; `None` keeps
    /// both for the run only.
    pub folder: Option<(Profile<D>, Writer<D>)>,
    /// What the application allows, whatever the person grants.
    pub policy: Policy,
    /// The interface's language.
    pub locale: Locale,
    /// Whether the interface shows plugins. Where it does, what one draws and sets in view wakes who
    /// waits for a [`Report`], and so does how it stands. Where it does not, all of that stays with
    /// the host, and only what is to be acted on wakes: an answer, a start, a refusal, a problem and
    /// the end.
    pub shown: bool,
}

impl<D: Disk> Start<D> {
    /// Whether one of its plugins is to run: without one there is nothing to start.
    pub fn runs(&self) -> bool {
        self.installed.iter().any(|plugin| plugin.enabled)
    }
}

/// Why the runtime could not be made: a text for the diagnostics, never shown as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeProblem(pub String);

/// Why the plugins' thread was not started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartProblem {
    /// One runs, or was asked to end and is not over: two would write the same files.
    Running,
    /// The system made no thread.
    Thread,
}

/// Why a message was not sent. Nothing of it happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendProblem {
    /// No host runs, or its end was asked.
    NotRunning,
    /// [`INBOX`] messages are out ([`RESERVED`] more for one that takes something away). Whoever
    /// waits for [`Plugins::changed`] is woken once there is room, whether or not there is
    /// something to take.
    Full,
    /// A [`Message::Show`] of the same plugin is out: its answer says as much as this one's.
    Asked,
}

/// One thread, as its handle holds it.
struct Running {
    inbox: SyncSender<Letter>,
    fate: Arc<Fate>,
}

impl Running {
    /// Whether it still takes messages.
    fn open(&self) -> bool {
        !self.fate.asked() && !self.fate.over()
    }

    /// Asks for its end; whether it was asked before. A full inbox takes no letter, and needs
    /// none: the thread is awake, and looks at the end before the next letter.
    fn ask(&self) -> bool {
        let before = self.fate.ask();
        let _ = self.inbox.try_send(Letter::Wake);
        before
    }
}

#[derive(Default)]
struct Inner {
    out: Arc<Out>,
    run: Mutex<Option<Running>>,
    asked: AtomicU64,
    /// Those of every host this handle starts.
    numbers: Arc<Numbers>,
    /// What the plugins may see of the projects, whichever host runs.
    projects: ProjectViews,
}

impl Inner {
    /// The thread's handle. Held only by the calls of [`Plugins`], never by the thread.
    fn run(&self) -> MutexGuard<'_, Option<Running>> {
        self.run.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Inner {
    /// The last handle is gone: the thread ends, and nobody waits for it.
    fn drop(&mut self) {
        if let Some(running) = &*self.run() {
            running.ask();
        }
    }
}

/// The application's handle to the plugins' thread; clones share it. Made idle: it costs
/// nothing until a start with a plugin.
#[derive(Clone, Default)]
pub struct Plugins {
    inner: Arc<Inner>,
}

impl fmt::Debug for Plugins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plugins")
            .field("running", &self.running())
            .finish_non_exhaustive()
    }
}

impl Plugins {
    /// Starts the thread `builder` makes (with the stack the runtime needs; its name is
    /// [`THREAD_NAME`], whatever `builder` has) over `start`, with the runtime and the clocks
    /// `runtime` makes there; without a plugin that is enabled, nothing. Whatever goes wrong after
    /// this returned is told in a [`Report`].
    pub fn start<R, D>(
        &self,
        builder: Builder,
        start: Start<D>,
        runtime: impl FnOnce() -> Result<(R, Box<dyn Clock>), RuntimeProblem> + Send + 'static,
    ) -> Result<(), StartProblem>
    where
        R: PluginRuntime + 'static,
        D: Disk,
    {
        if !start.runs() {
            return Ok(());
        }
        self.spawn(builder, start.shown, move |seat, wake| {
            thread::host(seat, start, wake, runtime)
        })
    }

    fn spawn(
        &self,
        builder: Builder,
        shown: bool,
        work: impl FnOnce(&Seat, Wake) -> Over + Send + 'static,
    ) -> Result<(), StartProblem> {
        let mut run = self.inner.run();
        let (seat, wake, running) = self.seat(run.as_ref(), shown)?;
        builder
            .name(THREAD_NAME.to_owned())
            .spawn(move || thread::live(&seat, |seat| work(seat, wake)))
            .map_err(|_| StartProblem::Thread)?;
        *run = Some(running);
        Ok(())
    }

    /// What a host works with, what wakes it, and how the handle holds it: refused while the one of
    /// before, `run`, is not over.
    fn seat(
        &self,
        run: Option<&Running>,
        shown: bool,
    ) -> Result<(Seat, Wake, Running), StartProblem> {
        if run.is_some_and(|running| !running.fate.over()) {
            return Err(StartProblem::Running);
        }
        let (inbox, letters) = sync_channel(INBOX + RESERVED + WAKES);
        let fate = Arc::new(Fate::default());
        let seat = Seat {
            inbox: letters,
            out: Arc::clone(&self.inner.out),
            fate: Arc::clone(&fate),
            numbers: Arc::clone(&self.inner.numbers),
            projects: self.inner.projects.clone(),
        };
        let bell = inbox.clone();
        let wake = Wake::new(move || {
            // Full: the thread has letters to read, so it looks again without this one.
            let _ = bell.try_send(Letter::Wake);
        });
        self.inner.out.restart(shown);
        Ok((seat, wake, Running { inbox, fate }))
    }

    /// Whether a host runs and takes messages.
    pub fn running(&self) -> bool {
        self.inner.run().as_ref().is_some_and(Running::open)
    }

    /// Sends `message` and returns; its answer, but for [`Message::Happened`], comes in a [`Report`]
    /// under this number.
    pub fn send(&self, message: Message) -> Result<RequestNo, SendProblem> {
        let run = self.inner.run();
        let Some(running) = run.as_ref().filter(|running| running.open()) else {
            return Err(SendProblem::NotRunning);
        };
        let no = RequestNo(self.inner.asked.fetch_add(1, Ordering::Relaxed));
        self.inner.out.ask(no, &message)?;
        let letter = Letter::Message(Asked {
            no,
            sent: Instant::now(),
            message,
        });
        running.inbox.try_send(letter).map_err(|error| {
            self.inner.out.withdraw(no);
            match error {
                TrySendError::Full(_) => SendProblem::Full,
                TrySendError::Disconnected(_) => SendProblem::NotRunning,
            }
        })?;
        Ok(no)
    }

    /// Each plugin sees what `views` has for it and nothing else, from here on: every answer that
    /// is made after this returned goes by them, whatever the thread does and however much waits.
    /// A project that left a plugin's view is not in an answer any more, but for one that already
    /// waited for the plugin. `Views::default()` are those of no list, and until the first call
    /// there is none: a plugin that asks is told so.
    ///
    /// A plugin that was uninstalled in this process sees nothing, whatever is given for it here,
    /// and nor does one that comes back under its whole identity.
    ///
    /// The last call counts, also for a host that starts later. The plugins whose own view changed
    /// are told once the thread looks, which this wakes. It waits for nothing the thread does.
    /// Whoever makes views on more than one thread puts them here in the order they were made.
    pub fn set_projects(&self, views: Views) {
        self.inner.projects.set(views);
        if let Some(running) = self.inner.run().as_ref() {
            // Full: the thread has letters to read, so it looks again without this one.
            let _ = running.inbox.try_send(Letter::Wake);
        }
    }

    /// Takes what happened since the last time.
    pub fn take(&self) -> Report {
        let (report, again) = self.inner.out.take(Instant::now());
        if again && let Some(running) = self.inner.run().as_ref() {
            // Full: the thread has letters to read, so it looks again without this one.
            let _ = running.inbox.try_send(Letter::Wake);
        }
        report
    }

    /// Marked each time there is something to [`take`](Plugins::take).
    pub fn changed(&self) -> Arc<Signal> {
        self.inner.out.changed()
    }

    /// Ends the host and waits until it is gone, at most `bound`; whether it is. It never waits
    /// behind the messages: the thread looks at the end first. A second call does not wait.
    pub fn end(&self, bound: Duration) -> bool {
        let (fate, before) = match &*self.inner.run() {
            None => return true,
            Some(running) => (Arc::clone(&running.fate), running.ask()),
        };
        if before {
            return fate.over();
        }
        fate.wait(bound)
    }

    /// What the application does before its process ends: ends the host within half of `within`,
    /// so what it hands over as it goes reaches `writer`, then flushes `writer` for the rest.
    /// Whether both were done in time; past it the process ends anyway. The last [`Report`] says
    /// which of the host's last writes the disk refused, known only now, and whether this was late
    /// ([`Report::late`]).
    pub fn leave<D: Disk>(&self, writer: Option<&Writer<D>>, within: Duration) -> bool {
        let from = Instant::now();
        let ended = self.end(within / 2);
        let left = within.saturating_sub(from.elapsed());
        let flushed = writer.is_none_or(|writer| writer.flush(left).complete);
        let done = ended && flushed;
        // Without a host nothing of this is about plugins.
        if self.inner.run().is_some() {
            self.inner.out.look_back(!done);
        }
        done
    }

    /// How the thread is about to sleep, each time from here on.
    #[cfg(test)]
    fn rests(&self) -> std::sync::mpsc::Receiver<cycle::Next> {
        let (tell, rests) = std::sync::mpsc::channel();
        self.inner.out.watch(tell);
        rests
    }
}
