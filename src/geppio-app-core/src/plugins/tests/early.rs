//! The end asked while the thread is still starting: each step begun is the last one, so closing
//! the application waits for one of them and not for all.

use geppio_fs::ProfileFile;
use geppio_plugin_host::broker::{DataChoice, Saved};
use geppio_plugin_host::{Breach, Launch, PluginRuntime, Turn};

use super::super::cycle::Cycle;
use super::cycle::seat;
use super::stored::{both, granted, on_disk};
use super::*;

/// Starts `plugins` over `start` with a runtime whose making is held: what says that it is being
/// made, and what lets it go on.
fn held_runtime(plugins: &Plugins, start: Start<MemoryDisk>) -> Hold {
    let ((reach, reached), (release, held)) = (channel(), channel::<()>());
    plugins
        .start(Builder::new(), start, move || {
            reach.send(()).unwrap();
            let _ = held.recv();
            let runtime = MemoryRuntime::new();
            runtime.script(READER, || starting(|_| panic!("a plugin ran")));
            Ok((runtime, ManualClock::new(now()).boxed()))
        })
        .unwrap();
    Hold { reached, release }
}

/// The report of a thread that did nothing but end.
fn only_over() -> Report {
    Report {
        over: Some(Over::Ended),
        ..Report::default()
    }
}

#[test]
fn an_end_asked_while_the_earlier_writes_are_awaited_makes_no_runtime() {
    let folder = Folder::new("early-writes");
    let (release, held) = channel::<()>();
    folder.writer.submit(ProfileFile::Preferences, move |_| {
        let _ = held.recv();
        Ok(())
    });
    let plugins = Plugins::default();
    let (made, never) = channel::<()>();
    let start = folder.with(vec![plugin(READER, 1, true)]);
    let started = plugins.start(Builder::new(), start, move || {
        made.send(()).unwrap();
        Ok((MemoryRuntime::new(), ManualClock::new(now()).boxed()))
    });
    assert_eq!(started, Ok(()));
    assert!(!plugins.end(Duration::ZERO));
    release.send(()).unwrap();
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report, only_over());
    assert!(never.recv().is_err(), "the runtime was made");
}

#[test]
fn an_end_asked_while_the_runtime_is_made_begins_nothing_of_the_host() {
    let folder = Folder::new("early-runtime");
    let plugins = Plugins::default();
    folder.disk.forget_touched();
    let hold = held_runtime(&plugins, folder.with(vec![plugin(READER, 1, true)]));
    hold.reached();
    plugins.send(Message::Resume(id(1))).unwrap();
    assert!(!plugins.end(Duration::ZERO));
    hold.release();
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report, only_over());
    assert!(folder.disk.touched().is_empty(), "no file was read");
}

/// What the person took away for good is taken away all the same, for which the host is needed;
/// no plugin runs for it.
#[test]
fn an_uninstall_asked_before_the_end_is_done_however_early_it_came() {
    let folder = Folder::new("early-uninstall");
    granted(&folder);
    let plugins = Plugins::default();
    let hold = held_runtime(&plugins, folder.with(both()));
    hold.reached();
    let gone = Message::Uninstall(id(2), DataChoice::Keep);
    let no = plugins.send(gone).unwrap();
    assert!(!plugins.end(Duration::ZERO));
    hold.release();
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.answers, vec![(no, Answer::Saved(Saved::Queued))]);
    assert_eq!(report.started, None, "nobody waited for the disk");
    folder.settle();
    assert_eq!(on_disk(&folder).grants().count(), 0);
}

#[test]
fn no_plugin_is_installed_once_the_end_is_asked() {
    for asked in [false, true] {
        let clock = ManualClock::new(now()).boxed();
        let nothing = (Wake::default(), Arc::default());
        let start = only(both());
        let (mut cycle, installed) = Cycle::open(start, nothing, MemoryRuntime::new(), clock);
        let (_letters, seat) = seat(&Arc::default());
        if asked {
            assert!(!seat.fate.ask());
        }
        cycle.install(installed, &seat);
        let here = |n| cycle.host().broker().run_state(id(n)).is_some();
        assert_eq!([1, 2].map(here), [!asked; 2]);
        let started = seat.out.take(Instant::now()).0.started;
        assert_eq!(started.is_some(), !asked);
    }
}

/// A runtime that breaks down at its first delivery.
struct BreaksDown {
    runtime: MemoryRuntime,
    broken: bool,
}

impl PluginRuntime for BreaksDown {
    type Instance = <MemoryRuntime as PluginRuntime>::Instance;

    fn start(&mut self, launch: Launch<'_>, wall: Time) -> Result<Self::Instance, Breach> {
        self.runtime.start(launch, wall)
    }

    fn deliver(&mut self, instance: &mut Self::Instance, frame: &[u8], wall: Time) -> Turn {
        self.broken = true;
        self.runtime.deliver(instance, frame, wall)
    }

    fn go_on(&mut self, instance: &mut Self::Instance, wall: Time) -> Turn {
        self.runtime.go_on(instance, wall)
    }

    fn stop(&mut self, instance: Self::Instance) {
        self.runtime.stop(instance);
    }

    fn broken(&self) -> bool {
        self.broken
    }
}

/// Whatever is started on it fails, and no plugin is to blame for that: the host ends, told as a
/// defect.
#[test]
fn a_runtime_that_can_run_nothing_any_more_ends_the_host() {
    let plugins = Plugins::default();
    let start = only(vec![plugin(READER, 1, true)]);
    plugins
        .start(Builder::new(), start, || {
            let runtime = BreaksDown {
                runtime: MemoryRuntime::new(),
                broken: false,
            };
            Ok((runtime, ManualClock::new(now()).boxed()))
        })
        .unwrap();
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.over, Some(Over::Panicked));
    assert!(!plugins.running());
}
