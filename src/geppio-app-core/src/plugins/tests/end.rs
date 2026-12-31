//! The end, in every order: with work under way, with an inbox nobody read, with a thread
//! that does not come back, after a panic, and with nobody left to ask for it.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::RecvTimeoutError;

use geppio_fs::ProfileFile;
use geppio_fs::disk::memory::Step;
use geppio_plugin_api::Name;
use geppio_plugin_api::protocol::Event;
use geppio_plugin_host::broker::{DataChoice, RETRY_FIRST_MS, Saved};
use geppio_plugin_host::data_file::HANDOVER_MS;
use geppio_plugin_host::grants_file::FileProblem;
use geppio_plugin_host::testing::quiet;
use geppio_plugin_host::{DataFiles, DataStore, FileState, OwnFile, StoreError, StoreProblem};

use super::stored::{both, granted, on_disk};
use super::*;

/// The reader's value of `n` in `folder`.
fn stored(folder: &Folder) -> Option<Json> {
    let owner = plugin(READER, 1, true).installation;
    let mut files = DataFiles::new(folder.profile.clone(), None);
    files.load(&owner, now().monotonic).unwrap();
    files.value(&owner, "n").unwrap()
}

fn number(value: u64) -> Option<Json> {
    Json::from_host_value(value.into()).ok()
}

/// Keeps 1 as it starts and 2 a second later.
fn keeps_twice() -> Script {
    Box::new(|frame, guest| match frame {
        ToGuest::Init(_) => {
            guest.started();
            guest.request(keep(1));
            guest.request(MethodCall::TimerSet {
                name: Name::parse("second").unwrap(),
                after_ms: 1_000,
                every_ms: None,
            });
        }
        ToGuest::Event(Event::Timer { .. }) => {
            guest.request(keep(2));
        }
        _ => {}
    })
}

#[test]
fn the_host_is_dropped_before_the_last_flush() {
    let folder = Folder::new("last");
    let (plugins, clock) = (Plugins::default(), ManualClock::new(now()));
    let rests = plugins.rests();
    let start = folder.with(vec![plugin(READER, 1, true)]);
    started_at(&plugins, start, clock.clone(), |runtime| {
        runtime.script(READER, keeps_twice);
    });
    while next_rest(&rests) == Next::Again {}
    clock.pass(1_000, 0);
    asked(&plugins, Message::Show(id(1)));
    // The second value waits for its interval on the thread: the writer knows nothing of it.
    let left = Duration::from_millis(HANDOVER_MS - 1_000);
    assert_eq!(next_rest(&rests), Next::After(left));
    folder.settle();
    assert_eq!(stored(&folder), number(1));
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    assert_eq!(stored(&folder), number(2));
    assert_eq!(plugins.take().over, Some(Over::Ended));
}

/// A host over `folder` with something of each kind left for its end, once it was told what came
/// before: an uninstall that the disk refused twice, and the second value of the reader. From here
/// on the disk refuses every new file.
fn with_writes_left(folder: &Folder) -> Plugins {
    granted(folder);
    let (plugins, clock) = (Plugins::default(), ManualClock::new(now()));
    let rests = plugins.rests();
    let start = folder.with(vec![plugin(READER, 1, true), plugin(STORE, 2, false)]);
    started_at(&plugins, start, clock.clone(), |runtime| {
        runtime.script(READER, keeps_twice);
    });
    while next_rest(&rests) == Next::Again {}
    clock.pass(1_000, 0);
    asked(&plugins, Message::Show(id(1)));
    let left = Duration::from_millis(HANDOVER_MS - 1_000);
    while next_rest(&rests) != Next::After(left) {}
    folder.settle();
    folder.disk.revive();
    for nth in 1..=16 {
        folder.disk.fail(Step::Create, nth);
    }
    let answer = asked(&plugins, Message::Uninstall(id(2), DataChoice::Keep));
    assert!(matches!(answer, Answer::Saved(Saved::NotSaved(_))));
    let delay = Duration::from_millis(RETRY_FIRST_MS);
    while next_rest(&rests) != Next::After(delay) {}
    plugins.take();
    plugins
}

/// Whether `report` says that neither of the writes [`with_writes_left`] leaves reached the disk.
fn both_refused(report: &Report) -> bool {
    let data = StoreProblem {
        installation: id(1),
        error: StoreError::Write,
    };
    let grants = matches!(&report.grant_problems[..], [one]
        if matches!(one.problem, FileProblem::NotSaved(_)));
    grants && report.data_problems == [data]
}

/// The disk refuses what the host hands over as it goes, once nothing of the host is left.
#[test]
fn what_the_disk_refuses_of_the_last_writes_is_told_after_the_flush() {
    let folder = Folder::new("refused");
    let plugins = with_writes_left(&folder);
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    let report = plugins.take();
    assert!(both_refused(&report), "{report:?}");
    assert_eq!((report.over, report.late), (Some(Over::Ended), false));
}

/// The same where the application goes on and starts another host.
#[test]
fn what_the_disk_refused_of_the_last_host_is_told_with_the_next() {
    let folder = Folder::new("next");
    let plugins = with_writes_left(&folder);
    assert!(plugins.end(PATIENCE));
    folder.settle();
    folder.disk.revive();
    started(&plugins, only(vec![plugin(READER, 1, false)]), |_| {});
    let report = until(&plugins, |report| report.started.is_some());
    assert!(both_refused(&report), "{report:?}");
    assert!(plugins.end(PATIENCE));
}

/// Where no host ever ran, a write that is late is no plugin's.
#[test]
fn an_end_without_a_host_says_nothing_of_plugins() {
    let folder = Folder::new("none");
    let (release, held) = channel::<()>();
    folder.writer.submit(ProfileFile::Preferences, move |_| {
        let _ = held.recv();
        Ok(())
    });
    let plugins = Plugins::default();
    assert!(!plugins.leave(Some(&folder.writer), Duration::ZERO));
    assert_eq!(plugins.take(), Report::default());
    drop(release);
}

#[test]
fn a_host_that_does_not_end_does_not_hold_the_exit() {
    let folder = Folder::new("late");
    let plugins = Plugins::default();
    let (hold, script) = hold();
    let one = || vec![plugin(READER, 1, true)];
    started(&plugins, folder.with(one()), move |runtime| {
        script(runtime, READER);
    });
    hold.reached();
    let (wrote, written) = channel();
    folder.writer.submit(ProfileFile::Preferences, move |_| {
        let _ = wrote.send(());
        Ok(())
    });
    let from = Instant::now();
    let within = Duration::from_secs(3);
    assert!(!plugins.leave(Some(&folder.writer), within), "it is late");
    assert!(from.elapsed() >= within / 2, "it had its half");
    assert!(
        from.elapsed() < within,
        "and no more: the writer has the rest"
    );
    assert_eq!(written.try_recv(), Ok(()), "the writer was flushed");
    assert!(plugins.take().late, "which is told");
    // Asked and not over: nothing is sent, nothing waits again, and no other host starts.
    assert!(!plugins.running());
    let refused = plugins.send(Message::Show(id(1)));
    assert_eq!(refused, Err(SendProblem::NotRunning));
    assert!(!plugins.end(PATIENCE));
    assert!(from.elapsed() < PATIENCE);
    let again = plugins.start(Builder::new(), only(one()), || {
        Ok((MemoryRuntime::new(), ManualClock::new(now()).boxed()))
    });
    assert_eq!(again, Err(StartProblem::Running));
    hold.release();
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.over, Some(Over::Ended));
    started(&plugins, only(one()), |_| {});
    assert!(plugins.end(PATIENCE));
}

#[test]
fn the_end_does_not_wait_behind_a_full_inbox() {
    let plugins = Plugins::default();
    let (hold, script) = hold();
    let start = only(vec![plugin(READER, 1, true)]);
    started(&plugins, start, move |runtime| script(runtime, READER));
    hold.reached();
    while plugins.send(Message::Resume(id(1))).is_ok() {}
    assert!(!plugins.end(Duration::ZERO), "asked, not waited for");
    hold.release();
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.over, Some(Over::Ended));
    assert!(report.answers.is_empty(), "none of them was read");
    // What it never answered takes no place of the next host's.
    started(&plugins, only(vec![plugin(READER, 1, false)]), |_| {});
    let shown = asked(&plugins, Message::Show(id(1)));
    assert!(matches!(shown, Answer::Shown(_)));
    assert!(plugins.end(PATIENCE));
}

/// The disk failed twice as the person uninstalled, and the next attempt waits its delay, which
/// the exit does not.
#[test]
fn a_save_that_waits_to_be_tried_again_goes_with_the_host() {
    let folder = Folder::new("again");
    granted(&folder);
    let plugins = Plugins::default();
    let rests = plugins.rests();
    started(&plugins, folder.with(both()), |_| {});
    assert_eq!(next_rest(&rests), Next::Wait);
    folder.disk.revive();
    folder.disk.fail(Step::Create, 1);
    folder.disk.fail(Step::Create, 2);
    let answer = asked(&plugins, Message::Uninstall(id(2), DataChoice::Keep));
    let late = matches!(answer, Answer::Saved(Saved::NotSaved(_)));
    assert!(late, "{answer:?}");
    let delay = Duration::from_millis(RETRY_FIRST_MS);
    while next_rest(&rests) != Next::After(delay) {}
    assert_eq!(on_disk(&folder).grants().count(), 1);
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    assert_eq!(on_disk(&folder).grants().count(), 0);
}

#[test]
fn what_the_person_changed_for_good_is_applied_before_the_end() {
    let folder = Folder::new("lasts");
    granted(&folder);
    assert_eq!(on_disk(&folder).grants().count(), 1);
    let plugins = Plugins::default();
    let (hold, script) = hold();
    let start = folder.with(vec![plugin(READER, 1, true), plugin(STORE, 2, false)]);
    started(&plugins, start, move |runtime| script(runtime, READER));
    hold.reached();
    // The disk is late too, and the end does not wait for it: the exit's bound is not its to use.
    let (release, held) = channel::<()>();
    folder.writer.submit(ProfileFile::Preferences, move |_| {
        let _ = held.recv();
        Ok(())
    });
    plugins.send(Message::Stop(id(1))).unwrap();
    let uninstall = Message::Uninstall(id(2), DataChoice::Keep);
    let no = plugins.send(uninstall).unwrap();
    assert!(!plugins.end(Duration::ZERO));
    hold.release();
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.answers, vec![(no, Answer::Saved(Saved::Queued))]);
    // The writer has it, so the flush of the exit writes it.
    release.send(()).unwrap();
    folder.settle();
    assert_eq!(on_disk(&folder).grants().count(), 0);
}

/// A clock that fails from the moment it is `broken`, as a defect of the host's own code
/// would; `twice` also as the host is dropped.
struct Broken {
    clock: ManualClock,
    broken: Box<dyn Fn() -> bool + Send>,
    twice: bool,
}

impl Broken {
    fn check(&self) {
        assert!(!(self.broken)(), "broken on purpose");
    }
}

impl Clock for Broken {
    fn monotonic_us(&self) -> u64 {
        self.check();
        self.clock.monotonic_us()
    }

    fn wall_ms(&self) -> u64 {
        self.clock.wall_ms()
    }

    fn thread_us(&self) -> Option<u64> {
        self.clock.thread_us()
    }
}

impl Drop for Broken {
    fn drop(&mut self) {
        if self.twice {
            self.check();
        }
    }
}

/// Breaks the host of a started handle; whatever comes after is the test's.
fn broken(twice: bool) -> Plugins {
    let plugins = Plugins::default();
    breaks(&plugins, only(vec![plugin(READER, 1, true)]), twice);
    plugins
}

/// Starts `plugins` over `start`, which has the installation 1, and breaks that host.
pub(super) fn breaks(plugins: &Plugins, start: Start<MemoryDisk>, twice: bool) {
    let told = Arc::new(AtomicBool::new(false));
    let tells = Arc::clone(&told);
    let clock = Broken {
        clock: ManualClock::new(now()),
        broken: Box::new(move || tells.load(Ordering::SeqCst)),
        twice,
    };
    started_at(plugins, start, clock, |_| {});
    asked(plugins, Message::Show(id(1)));
    told.store(true, Ordering::SeqCst);
    // It fails at its next look at the clock: this wakes it, unless that came already.
    let _ = plugins.send(Message::Show(id(1)));
}

#[test]
fn a_host_that_panics_is_reported_and_the_application_goes_on() {
    let plugins = broken(false);
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.over, Some(Over::Panicked));
    assert!(!plugins.running());
    let refused = plugins.send(Message::Show(id(1)));
    assert_eq!(refused, Err(SendProblem::NotRunning));
    assert!(plugins.end(PATIENCE), "over already");
    // Nothing starts it again by itself; the application may.
    started(&plugins, only(vec![plugin(READER, 1, false)]), |_| {});
    let shown = asked(&plugins, Message::Show(id(1)));
    assert!(matches!(shown, Answer::Shown(_)));
    assert!(plugins.end(PATIENCE));
}

/// The disk refuses a permission taken away, and the host breaks before it looks at that: the next
/// start would read the permission again, so it is told with the end.
#[test]
fn what_the_disk_refused_just_before_a_panic_is_told_with_it() {
    let folder = Folder::new("refused-broken");
    granted(&folder);
    let plugins = Plugins::default();
    let armed = Arc::new(AtomicBool::new(false));
    let (tells, disk) = (Arc::clone(&armed), folder.disk.clone());
    let clock = Broken {
        clock: ManualClock::new(now()),
        // The host waits for the save, which reads the file that it finds changed: the host's next
        // look at the clock is after it.
        broken: Box::new(move || tells.load(Ordering::SeqCst) && disk.count(Step::Read) > 0),
        twice: false,
    };
    started_at(&plugins, folder.with(both()), clock, |_| {});
    asked(&plugins, Message::Show(id(1)));
    folder.settle();
    let foreign = b"{}";
    let file = folder.grants_file();
    folder.disk.write_file(&file, foreign).unwrap();
    folder.disk.revive();
    armed.store(true, Ordering::SeqCst);
    let uninstall = Message::Uninstall(id(2), DataChoice::Keep);
    let no = plugins.send(uninstall).unwrap();
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.over, Some(Over::Panicked));
    let [(at, Answer::Saved(Saved::NotSaved(_)))] = &report.answers[..] else {
        panic!("it was done before the panic: {:?}", report.answers);
    };
    assert_eq!(*at, no);
    let unsaved = BTreeMap::from([(OwnFile::Grants, FileState::Unsaved)]);
    assert_eq!(report.files, unsaved);
    assert_eq!(report.grant_problems.len(), 1);
    assert_eq!(folder.disk.file(&file).unwrap(), foreign);
}

#[test]
fn a_second_panic_while_ending_does_not_abort() {
    let plugins = broken(true);
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.over, Some(Over::Panicked));
    assert!(plugins.end(PATIENCE));
}

#[test]
fn the_last_handle_ends_the_host() {
    // Over a data folder, whose files could wake the thread: its inbox stays open.
    let folder = Folder::new("handles");
    let plugins = Plugins::default();
    // Closed once the host is dropped, its scripts with it.
    let (alive, gone) = channel::<()>();
    let start = folder.with(vec![plugin(READER, 1, true)]);
    started(&plugins, start, |runtime| {
        runtime.script(READER, move || {
            let _ = &alive;
            quiet()
        });
    });
    let other = plugins.clone();
    drop(plugins);
    assert!(other.running());
    let shown = asked(&other, Message::Show(id(1)));
    assert!(matches!(shown, Answer::Shown(_)));
    drop(other);
    assert_eq!(
        gone.recv_timeout(PATIENCE),
        Err(RecvTimeoutError::Disconnected)
    );
}
