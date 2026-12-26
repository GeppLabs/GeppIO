use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

use super::*;
use crate::disk::memory::{MemoryDisk, Step};
use crate::profile::locate;

const APP_DATA: &str = r"C:\Users\x\AppData\Roaming";
const FOLDER: &str = r"C:\Users\x\AppData\Roaming\GeppLabs\GeppIO";
const LIMIT: usize = 1024;
/// How long the writer may take for what these tests give it. None that passes waits for it, so it is
/// long enough for a thread that gets little of the processors, as in a whole run on a busy computer.
const LATE: Duration = Duration::from_secs(600);

/// An owner data folder on a new in-memory disk, bound to whatever writer starts for it.
fn profile() -> (MemoryDisk, Profile<MemoryDisk>) {
    let disk = MemoryDisk::new();
    disk.add_folders(APP_DATA).unwrap();
    let location = locate::owner(&disk, Some(APP_DATA)).unwrap();
    (disk.clone(), Profile::new(disk, location).unwrap())
}

fn file(name: &str) -> String {
    format!(r"{FOLDER}\{name}")
}

/// Holds the writer's thread inside a job until the returned sender is used (or dropped).
fn hold(writer: &Writer<MemoryDisk>) -> mpsc::Sender<()> {
    let (release, wait) = mpsc::channel::<()>();
    let (started, running) = mpsc::channel::<()>();
    writer.submit(ProfileFile::DraftRecoveryStaging, move |_| {
        let _ = started.send(());
        let _ = wait.recv();
        Ok(())
    });
    running.recv().unwrap();
    release
}

/// Polls a future to its end on this thread, parking between wake-ups.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::park();
    }
}

#[test]
fn writes_run_on_the_writer_thread_in_order() {
    let (disk, profile) = profile();
    let (writer, failures) = Writer::start(profile.clone()).unwrap();
    assert!(
        !profile.may_write(),
        "only the writer's thread may write now"
    );
    writer.write(ProfileFile::Preferences, b"p".to_vec(), Expect::Any, LIMIT);
    writer.write(ProfileFile::Workbench, b"w".to_vec(), Expect::Any, LIMIT);
    let flushed = writer.flush(LATE);
    assert_eq!(
        flushed,
        Flushed {
            complete: true,
            failures: vec![]
        }
    );
    assert!(!writer.busy());
    assert_eq!(disk.file(&file("preferences.json")).unwrap(), b"p");
    assert_eq!(disk.file(&file("workbench.json")).unwrap(), b"w");
    let writers = disk.writers();
    assert!(!writers.is_empty());
    assert!(writers.iter().all(|thread| thread == THREAD), "{writers:?}");
    assert_eq!(failures.try_next(), None);
    // A waited job returns its result; from the writer's thread a nested one runs at once.
    let inner = writer.clone();
    let result = writer.run(ProfileFile::WorkspaceSession, move |profile| {
        let nested = inner.run(ProfileFile::WorkspaceSession, |_| 7);
        (profile.may_write(), nested)
    });
    assert_eq!(result, Ok((true, Ok(7))));
}

#[test]
fn a_newer_job_replaces_a_queued_one_but_never_one_in_progress() {
    let (disk, profile) = profile();
    let (writer, _failures) = Writer::start(profile).unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let record = |label: &'static str| {
        let log = Arc::clone(&log);
        move |_: &Profile<MemoryDisk>| {
            log.lock().unwrap().push(label);
            Ok(())
        }
    };
    let release = hold(&writer);
    // The held job is in progress: a newer one for its key queues after it.
    writer.submit(ProfileFile::DraftRecoveryStaging, record("after-held"));
    writer.submit(ProfileFile::Workbench, record("w1"));
    writer.submit(ProfileFile::Preferences, record("p1"));
    writer.submit(ProfileFile::Workbench, record("w2"));
    writer.submit(ProfileFile::Workbench, record("w3"));
    assert!(writer.busy());
    // Held: a bounded flush reports that it is not complete.
    assert!(!writer.flush(Duration::from_millis(20)).complete);
    release.send(()).unwrap();
    assert!(writer.flush(LATE).complete);
    // The last content wins, in the place the first one took.
    assert_eq!(*log.lock().unwrap(), ["after-held", "w3", "p1"]);
    // The real writes coalesce the same way.
    let release = hold(&writer);
    for content in [&b"1"[..], b"2", b"3"] {
        writer.write(ProfileFile::Workbench, content.to_vec(), Expect::Any, LIMIT);
    }
    let before = disk.count(Step::Create);
    release.send(()).unwrap();
    writer.flush(LATE);
    assert_eq!(disk.file(&file("workbench.json")).unwrap(), b"3");
    assert_eq!(disk.count(Step::Create) - before, 1, "one write for three");
}

#[test]
fn failures_come_back_typed_and_the_thread_goes_on() {
    let (disk, profile) = profile();
    let (writer, failures) = Writer::start(profile).unwrap();
    // A link where the file goes: refused, reported with its file.
    disk.add_folders(FOLDER).unwrap();
    disk.add_file(r"C:\elsewhere.json", b"{}").unwrap();
    disk.add_link(&file("preferences.json"), r"C:\elsewhere.json")
        .unwrap();
    writer.write(ProfileFile::Preferences, b"p".to_vec(), Expect::Any, LIMIT);
    // A job that panics is a failure of that job only.
    #[allow(clippy::panic)]
    writer.submit(ProfileFile::Workbench, |_| panic!("a failing job"));
    writer.write(
        ProfileFile::WorkspaceSession,
        b"s".to_vec(),
        Expect::Any,
        LIMIT,
    );
    let flushed = writer.flush(LATE);
    let expected = [
        Failure {
            key: ProfileFile::Preferences.into(),
            error: FsError::Link,
        },
        Failure {
            key: ProfileFile::Workbench.into(),
            error: FsError::Io,
        },
    ];
    // A job may end before the flush is asked for: the flush reports only the failures of
    // the jobs it waited for; the receiver below has them all.
    assert!(flushed.complete);
    assert!(
        flushed
            .failures
            .iter()
            .all(|failure| expected.contains(failure)),
        "{:?}",
        flushed.failures
    );
    assert_eq!(disk.file(&file("workspace-session.json")).unwrap(), b"s");
    assert_eq!(disk.file(r"C:\elsewhere.json").unwrap(), b"{}");
    // The same failures, awaited by the application.
    assert_eq!(block_on(failures.next()), Some(expected[0].clone()));
    assert_eq!(failures.try_next(), Some(expected[1].clone()));
    assert_eq!(failures.try_next(), None);
    // A waited job that panics is an error for its caller.
    #[allow(clippy::panic)]
    let panicked: Result<(), FsError> =
        writer.run(ProfileFile::Workbench, |_| panic!("a failing waited job"));
    assert_eq!(panicked, Err(FsError::Io));
    // Once the writer is gone, the receiver ends.
    drop(writer);
    assert_eq!(block_on(failures.next()), None);
}

#[test]
fn a_failure_is_readable_before_the_writer_is_idle() {
    let (disk, profile) = profile();
    let (writer, failures) = Writer::start(profile).unwrap();
    disk.add_folders(FOLDER).unwrap();
    disk.add_file(r"C:\elsewhere.json", b"{}").unwrap();
    disk.add_link(&file("preferences.json"), r"C:\elsewhere.json")
        .unwrap();
    for _ in 0..50 {
        writer.write(ProfileFile::Preferences, b"p".to_vec(), Expect::Any, LIMIT);
        // Watch the writer without waiting on it: the moment it is idle, the failure of the
        // job it finished is already there.
        while writer.busy() {
            std::thread::yield_now();
        }
        assert_eq!(
            failures.try_next(),
            Some(Failure {
                key: ProfileFile::Preferences.into(),
                error: FsError::Link
            })
        );
    }
}

#[test]
fn a_bounded_wait_cancels_a_job_that_has_not_started() {
    let (disk, profile) = profile();
    let (writer, failures) = Writer::start(profile).unwrap();
    // Within the bound: the result.
    assert_eq!(
        writer.run_within(ProfileFile::Workbench, LATE, |_| 7),
        Ok(7)
    );
    // Past it, with the writer held: unconfirmed, and the job never runs.
    let release = hold(&writer);
    let late = writer.run_within(
        ProfileFile::Workbench,
        Duration::from_millis(20),
        |profile| profile.write(ProfileFile::Workbench, b"late", &Expect::Any, LIMIT),
    );
    assert_eq!(late.err(), Some(FsError::Unconfirmed));
    release.send(()).unwrap();
    assert!(writer.flush(LATE).complete);
    assert_eq!(disk.file(&file("workbench.json")), None);
    assert_eq!(failures.try_next(), None);
    // A job that had started when the bound passed runs to its end.
    let (go, wait) = mpsc::channel::<()>();
    let (started, running) = mpsc::channel::<()>();
    let late = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            writer.run_within(
                ProfileFile::Workbench,
                Duration::from_millis(20),
                move |profile| {
                    let _ = started.send(());
                    let _ = wait.recv();
                    profile.write(ProfileFile::Workbench, b"late", &Expect::Any, LIMIT)
                },
            )
        });
        running.recv().unwrap();
        let late = waiting.join().unwrap();
        go.send(()).unwrap();
        late
    });
    assert_eq!(late.err(), Some(FsError::Unconfirmed));
    assert!(writer.flush(LATE).complete);
    assert_eq!(disk.file(&file("workbench.json")).unwrap(), b"late");
}

#[test]
fn a_crash_flush_never_waits_on_a_held_lock() {
    let (_disk, profile) = profile();
    let (writer, _failures) = Writer::start(profile).unwrap();
    let flushed = writer.try_flush(LATE);
    assert_eq!(flushed.map(|flushed| flushed.complete), Some(true));
    // The queue's lock held (here by this very thread, as a failing thread would): no wait.
    writer.inner.shared.while_locked(|| {
        assert_eq!(writer.try_flush(LATE), None);
    });
}

#[test]
fn a_process_killed_during_a_write_leaves_the_old_content_and_the_next_one_cleans_up() {
    let (disk, profile) = profile();
    let (writer, failures) = Writer::start(profile).unwrap();
    writer.write(ProfileFile::Workbench, b"old".to_vec(), Expect::Any, LIMIT);
    writer.flush(LATE);
    // The process ends while the new content is staged, before the rename.
    disk.kill(Step::Replace, disk.count(Step::Replace) + 1);
    writer.write(ProfileFile::Workbench, b"new".to_vec(), Expect::Any, LIMIT);
    writer.flush(LATE);
    assert!(disk.killed());
    assert!(failures.try_next().is_some());
    drop(writer);
    assert_eq!(disk.file(&file("workbench.json")).unwrap(), b"old");
    let staged = || {
        disk.names(FOLDER)
            .into_iter()
            .filter(|name| crate::atomic::is_unique_staging(name))
            .count()
    };
    assert_eq!(staged(), 1, "the killed write left its staging file");
    // The next process: a new profile and writer on the same disk.
    disk.revive();
    let location = locate::owner(&disk, Some(APP_DATA)).unwrap();
    let (writer, _failures) = Writer::start(Profile::new(disk.clone(), location).unwrap()).unwrap();
    assert!(writer.flush(LATE).complete);
    assert_eq!(staged(), 0, "the writer cleared it first");
    writer.write(ProfileFile::Workbench, b"new".to_vec(), Expect::Any, LIMIT);
    assert!(writer.flush(LATE).complete);
    assert_eq!(disk.file(&file("workbench.json")).unwrap(), b"new");
}

#[test]
fn dropping_the_last_handle_finishes_the_queue() {
    let (disk, profile) = profile();
    let (writer, _failures) = Writer::start(profile.clone()).unwrap();
    let clone = writer.clone();
    writer.write(ProfileFile::Preferences, b"1".to_vec(), Expect::Any, LIMIT);
    drop(writer);
    clone.write(ProfileFile::Workbench, b"2".to_vec(), Expect::Any, LIMIT);
    drop(clone);
    assert_eq!(disk.file(&file("preferences.json")).unwrap(), b"1");
    assert_eq!(disk.file(&file("workbench.json")).unwrap(), b"2");
    // One writer per data folder: a second one is refused.
    assert_eq!(Writer::start(profile).err(), Some(FsError::Refused));
}

/// Profile writes run on the writer's thread only: elsewhere they are an assertion failure.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a profile write ran outside the writer's thread")]
fn a_profile_write_outside_the_writer_thread_is_an_assertion_failure() {
    let (_disk, profile) = profile();
    let (_writer, _failures) = Writer::start(profile.clone()).unwrap();
    let _ = profile.write(ProfileFile::Preferences, b"p", &Expect::Any, LIMIT);
}
