//! Plugins' own data on the in-memory disk: it survives a new store over the same disk; it is
//! written only when it changed; a fault or a kill at any step of a write leaves the old file
//! or the new one; a file this build cannot read is never written over; two installations
//! never see each other's file; a removal is never lost; the file is read once per run and
//! written only on the writer's thread; a write that may pass is tried again later.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use geppio_fs::disk::memory::{MemoryDisk, Step};
use geppio_fs::profile::locate;
use geppio_fs::{Profile, Writer};
use serde_json::json;

use super::*;
use crate::fixtures::{READER, STORE, installation};
use crate::service::{DataStore, StoreError, StoreProblem};
use crate::time::Monotonic;
use crate::wake::Wake;

mod standing;

const APP_DATA: &str = r"C:\Users\x\AppData\Roaming";

fn folder(tag: &str) -> String {
    format!(r"C:\Temp\geppio-test-{tag}")
}

/// A disk with a disposable data folder.
fn disk(tag: &str) -> MemoryDisk {
    let disk = MemoryDisk::new();
    disk.add_folders(&folder(tag)).unwrap();
    disk.add_folders(APP_DATA).unwrap();
    disk
}

fn location(disk: &MemoryDisk, tag: &str) -> geppio_fs::profile::Location {
    locate::test(disk, &folder(tag), Path::new(r"C:\Temp"), Some(APP_DATA)).unwrap()
}

/// The store of the data folder, written from any thread (no writer), as a test drives it.
fn store(disk: &MemoryDisk, tag: &str) -> DataFiles<MemoryDisk> {
    DataFiles::new(
        Profile::unbound(disk.clone(), location(disk, tag)).unwrap(),
        None,
    )
}

/// The store of the data folder, written by its writer.
fn written(disk: &MemoryDisk, tag: &str) -> (DataFiles<MemoryDisk>, Writer<MemoryDisk>) {
    let profile = Profile::new(disk.clone(), location(disk, tag)).unwrap();
    let (writer, _failures) = Writer::start(profile.clone()).unwrap();
    (DataFiles::new(profile, Some(writer.clone())), writer)
}

/// Where `owner`'s file is.
fn path(tag: &str, owner: &Installation) -> String {
    let name = geppio_fs::profile::plugin_data_name(&identity(owner)).unwrap();
    format!(r"{}\plugin-data\{}", folder(tag), name.as_str())
}

fn value(value: serde_json::Value) -> Json {
    Json::from_host_value(value).unwrap()
}

fn at(ms: u64) -> Monotonic {
    Monotonic::from_millis(ms)
}

fn reader() -> Installation {
    installation(READER, 1)
}

/// What a new store over `disk` reads for `owner`.
fn reread(disk: &MemoryDisk, tag: &str, owner: &Installation) -> Result<Vec<String>, StoreError> {
    let mut store = store(disk, tag);
    store.load(owner, at(0))?;
    store.keys(owner)
}

#[test]
fn values_survive_a_new_store_over_the_same_disk() {
    let tag = "survive";
    let disk = disk(tag);
    let mut first = store(&disk, tag);
    let owner = reader();
    first.load(&owner, at(0)).unwrap();
    first.put(&owner, "n", value(json!(1))).unwrap();
    first
        .put(&owner, "notes", value(json!(["a", "b"])))
        .unwrap();
    first.flush(at(0));
    assert!(first.problems().is_empty());
    let mut second = store(&disk, tag);
    second.load(&owner, at(0)).unwrap();
    assert_eq!(second.value(&owner, "n"), Ok(Some(value(json!(1)))));
    assert_eq!(second.usage(&owner), first.usage(&owner), "the same values");
}

#[test]
fn nothing_is_written_when_nothing_changed() {
    let tag = "unchanged";
    let disk = disk(tag);
    let mut store = store(&disk, tag);
    let owner = reader();
    store.load(&owner, at(0)).unwrap();
    store.flush(at(0));
    assert!(!disk.exists(&path(tag, &owner)), "no data, no file");
    // A key set and removed again before the tick: still nothing to keep.
    store.put(&owner, "n", value(json!(1))).unwrap();
    store.remove(&owner, "n").unwrap();
    store.flush(at(1));
    assert!(!disk.exists(&path(tag, &owner)));
    store.put(&owner, "n", value(json!(1))).unwrap();
    store.flush(at(1 + HANDOVER_MS));
    assert!(disk.exists(&path(tag, &owner)));
    let replaced = disk.count(Step::Replace);
    for tick in 10..17 {
        store.flush(at(tick * 1_000));
    }
    // The same value set again changes nothing either.
    store.put(&owner, "n", value(json!(1))).unwrap();
    store.flush(at(20_000));
    assert_eq!(disk.count(Step::Replace), replaced, "never written again");
}

/// A crash at any step of a write leaves the old file or the new one, never a part; up to the
/// rename, the old one. A step that fails leaves the old one and is reported.
#[test]
fn a_fault_or_a_kill_at_any_write_step_leaves_the_old_file_or_the_new_one() {
    let steps = [
        Step::Status,
        Step::Canonical,
        Step::Hold,
        Step::Create,
        Step::Write,
        Step::Flush,
        Step::Replace,
        Step::Read,
    ];
    let owner = reader();
    let mut interrupted = 0;
    for step in steps {
        for nth in 1..=2 {
            for kill in [true, false] {
                let tag = "interrupted";
                let memory = disk(tag);
                let mut store = store(&memory, tag);
                store.load(&owner, at(0)).unwrap();
                store.put(&owner, "old", value(json!(1))).unwrap();
                store.flush(at(0));
                let _ = store.problems();
                memory.revive();
                if kill {
                    memory.kill(step, nth);
                } else {
                    memory.fail(step, nth);
                }
                store.put(&owner, "new", value(json!(2))).unwrap();
                store.flush(at(HANDOVER_MS));
                let killed = memory.killed();
                let problems = store.problems();
                memory.revive();
                let found = reread(&memory, tag, &owner).unwrap_or_else(|error| {
                    panic!("{step:?} {nth} {kill}: a torn file ({error:?})")
                });
                let old = vec!["old".to_owned()];
                let new = vec!["new".to_owned(), "old".to_owned()];
                if problems.is_empty() && !killed {
                    assert_eq!(found, new, "{step:?} {nth} {kill}: nothing went wrong");
                    continue;
                }
                interrupted += 1;
                assert!(found == old || found == new, "{step:?} {nth} {kill}");
                if !matches!(step, Step::Read) && found != new {
                    assert_eq!(found, old, "{step:?} {nth} {kill}: before the rename");
                }
                if !kill {
                    assert_eq!(
                        problems,
                        [StoreProblem {
                            installation: owner.id(),
                            error: StoreError::Write
                        }],
                        "{step:?} {nth}: reported"
                    );
                }
            }
        }
    }
    assert!(interrupted >= steps.len(), "every step was interrupted");
}

#[test]
fn a_file_this_build_cannot_read_is_never_written_over() {
    let tag = "unreadable";
    let disk = disk(tag);
    let owner = reader();
    let later = format!(
        r#"{{"kind":"geppio-plugin-data","version":2,"owner":{{"publisher":"local","id":"{READER}","installation":"{}"}},"values":{{}}}}"#,
        owner.id()
    );
    disk.add_folders(&format!(r"{}\plugin-data", folder(tag)))
        .unwrap();
    disk.add_file(&path(tag, &owner), later.as_bytes()).unwrap();
    let mut store = store(&disk, tag);
    let unreadable = Err(StoreError::Unreadable(DataFault::Version));
    assert_eq!(store.load(&owner, at(0)), unreadable);
    assert_eq!(store.value(&owner, "n"), unreadable.map(|()| None));
    assert_eq!(store.put(&owner, "n", value(json!(1))), unreadable);
    assert_eq!(store.keys(&owner), unreadable.map(|()| Vec::new()));
    store.flush(at(0));
    // Read once: a later start does not read it again, and nothing is written.
    assert_eq!(store.load(&owner, at(0)), Ok(()));
    assert_eq!(store.value(&owner, "n"), unreadable.map(|()| None));
    assert_eq!(disk.file(&path(tag, &owner)).unwrap(), later.as_bytes());
}

#[test]
fn two_installations_never_see_each_others_file() {
    let tag = "apart";
    let disk = disk(tag);
    let mut store = store(&disk, tag);
    let (reader, other) = (reader(), installation(STORE, 2));
    let same_plugin = installation(READER, 9);
    for owner in [&reader, &other, &same_plugin] {
        store.load(owner, at(0)).unwrap();
    }
    store
        .put(&reader, "mine", value(json!("reader's")))
        .unwrap();
    store.flush(at(0));
    for owner in [&other, &same_plugin] {
        assert_eq!(reread(&disk, tag, owner), Ok(Vec::new()));
        assert_ne!(path(tag, owner), path(tag, &reader));
    }
    // A file put under another installation's name is that one's no more: it is refused.
    disk.add_file(&path(tag, &other), &disk.file(&path(tag, &reader)).unwrap())
        .unwrap();
    assert_eq!(
        reread(&disk, tag, &other),
        Err(StoreError::Unreadable(DataFault::Owner))
    );
}

#[test]
fn a_removal_is_never_lost_even_when_a_write_replaces_it() {
    let tag = "removed";
    let disk = disk(tag);
    let owner = reader();
    {
        let mut first = store(&disk, tag);
        first.load(&owner, at(0)).unwrap();
        first.put(&owner, "old", value(json!(1))).unwrap();
        first.flush(at(0));
    }
    let (mut store, writer) = written(&disk, tag);
    store.load(&owner, at(0)).unwrap();
    // The writer is kept busy, so the removal waits, and the write replaces it there.
    let (hold, release) = std::sync::mpsc::channel::<()>();
    writer.submit(geppio_fs::ProfileFile::Preferences, move |_| {
        let _ = release.recv();
        Ok(())
    });
    store.forget(&owner).unwrap();
    store.load(&owner, at(0)).unwrap();
    assert_eq!(store.keys(&owner), Ok(Vec::new()), "nothing read again");
    store.put(&owner, "new", value(json!(2))).unwrap();
    store.flush(at(1));
    hold.send(()).unwrap();
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(reread(&disk, tag, &owner), Ok(vec!["new".to_owned()]));
    // Removed for good.
    store.forget(&owner).unwrap();
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert!(!disk.exists(&path(tag, &owner)));
    assert!(store.problems().is_empty());
}

#[test]
fn the_file_is_read_once_per_run_and_written_only_on_the_writer() {
    let tag = "once";
    let disk = disk(tag);
    let owner = reader();
    let (mut store, writer) = written(&disk, tag);
    // The writer's first act, clearing what an interrupted process left, is done.
    assert!(writer.flush(Duration::from_secs(30)).complete);
    disk.forget_touched();
    // The folder, or the file in it when there is one.
    let data = format!(r"{}\plugin-data", folder(tag)).to_lowercase();
    let reached = |disk: &MemoryDisk| {
        disk.touched()
            .iter()
            .filter(|touched| touched.to_lowercase().starts_with(&data))
            .count()
    };
    store.load(&owner, at(0)).unwrap();
    let read = reached(&disk);
    assert!(read > 0, "read as the first instance starts");
    for _ in 0..5 {
        store.load(&owner, at(0)).unwrap();
    }
    assert_eq!(reached(&disk), read, "never again in the run");
    for n in 0..100 {
        store.put(&owner, "n", value(json!(n))).unwrap();
        let _ = store.value(&owner, "n");
        let _ = store.keys(&owner);
    }
    assert_eq!(reached(&disk), read, "requests never reach the disk");
    store.flush(at(0));
    assert!(writer.flush(Duration::from_secs(30)).complete);
    let writers = disk.writers();
    assert!(!writers.is_empty());
    assert!(
        writers
            .iter()
            .all(|thread| thread == geppio_fs::writer::THREAD),
        "{writers:?}"
    );
}

#[test]
fn a_write_that_may_pass_is_tried_again_with_a_growing_delay() {
    let tag = "again";
    let disk = disk(tag);
    let owner = reader();
    let (mut store, writer) = written(&disk, tag);
    store.load(&owner, at(0)).unwrap();
    store.put(&owner, "n", value(json!(1))).unwrap();
    disk.fail(Step::Write, 1);
    store.flush(at(0));
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(
        store.problems(),
        [StoreProblem {
            installation: owner.id(),
            error: StoreError::Write
        }]
    );
    assert!(!disk.exists(&path(tag, &owner)));
    // Not within the hand-over interval; the first tick past it only sets the delay; the
    // write goes again a second later.
    store.flush(at(HANDOVER_MS - 1));
    store.flush(at(HANDOVER_MS));
    store.flush(at(HANDOVER_MS + 999));
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert!(!disk.exists(&path(tag, &owner)), "not yet");
    store.flush(at(HANDOVER_MS + 1_000));
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(reread(&disk, tag, &owner), Ok(vec!["n".to_owned()]));
    assert!(store.problems().is_empty());
}

/// Keeps `writer` busy with another file until the returned sender is used, so what is handed
/// over meanwhile waits in its queue.
fn hold(writer: &Writer<MemoryDisk>) -> std::sync::mpsc::Sender<()> {
    let (release, held) = std::sync::mpsc::channel::<()>();
    writer.submit(geppio_fs::ProfileFile::Preferences, move |_| {
        let _ = held.recv();
        Ok(())
    });
    release
}

/// A file holding `old` under `owner`, written by a store of its own.
fn holding(disk: &MemoryDisk, tag: &str, owner: &Installation, old: &str) {
    let mut first = store(disk, tag);
    first.load(owner, at(0)).unwrap();
    first.put(owner, old, value(json!(1))).unwrap();
    first.flush(at(0));
}

#[test]
fn a_change_undone_while_its_write_waits_is_written_back() {
    // The file holds the old value; the new one is handed over while the writer is busy, then
    // set back to the old one: the waiting write must not stay the last word.
    let tag = "undone";
    let disk = disk(tag);
    let owner = reader();
    let (mut store, writer) = written(&disk, tag);
    store.load(&owner, at(0)).unwrap();
    store.put(&owner, "n", value(json!(1))).unwrap();
    store.flush(at(0));
    assert!(writer.flush(Duration::from_secs(30)).complete);
    let release = hold(&writer);
    store.put(&owner, "n", value(json!(2))).unwrap();
    store.flush(at(HANDOVER_MS));
    store.put(&owner, "n", value(json!(1))).unwrap();
    store.flush(at(2 * HANDOVER_MS));
    release.send(()).unwrap();
    assert!(writer.flush(Duration::from_secs(30)).complete);
    let mut fresh = DataFiles::new(
        Profile::unbound(disk.clone(), location(&disk, tag)).unwrap(),
        None,
    );
    fresh.load(&owner, at(0)).unwrap();
    assert_eq!(fresh.value(&owner, "n"), Ok(Some(value(json!(1)))));
}

#[test]
fn a_key_deleted_while_its_write_waits_stays_deleted() {
    // No file; a key set, handed over while the writer is busy, then deleted.
    let tag = "deleted";
    let disk = disk(tag);
    let owner = reader();
    let (mut store, writer) = written(&disk, tag);
    store.load(&owner, at(0)).unwrap();
    let release = hold(&writer);
    store.put(&owner, "k", value(json!(1))).unwrap();
    store.flush(at(0));
    store.remove(&owner, "k").unwrap();
    store.flush(at(HANDOVER_MS));
    release.send(()).unwrap();
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(
        reread(&disk, tag, &owner),
        Ok(Vec::new()),
        "the deleted key stays deleted"
    );
}

/// The person removed the plugin with its data and installed it again: what it keeps now takes the
/// place, before the removal, of a write that waited, and fails there.
#[test]
fn a_removal_that_ends_after_a_newer_write_does_not_hide_that_it_failed() {
    let tag = "hidden";
    let disk = disk(tag);
    let owner = reader();
    let (mut files, writer) = written(&disk, tag);
    files.load(&owner, at(0)).unwrap();
    files.put(&owner, "old", value(json!(1))).unwrap();
    let release = hold(&writer);
    files.flush(at(0));
    files.forget(&owner).unwrap();
    files.put(&owner, "new", value(json!(2))).unwrap();
    files.flush(at(HANDOVER_MS));
    disk.revive();
    disk.fail(Step::Write, 1);
    drop(release);
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert!(!disk.exists(&path(tag, &owner)));
    assert!(files.retry_pending(&owner));
    files.flush_all();
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(reread(&disk, tag, &owner), Ok(vec!["new".to_owned()]));
}

#[test]
fn a_write_handed_over_before_a_removal_never_undoes_it() {
    // The write of the old values was handed over; the person then removed the data, and the
    // removal ran first: when the write runs, it does nothing.
    let tag = "late-write";
    let disk = disk(tag);
    let owner = reader();
    holding(&disk, tag, &owner, "old");
    let mut files = store(&disk, tag);
    files.load(&owner, at(0)).unwrap();
    files.put(&owner, "more", value(json!(2))).unwrap();
    let write = files.prepared(&owner).unwrap();
    files.forget(&owner).unwrap();
    assert!(!disk.exists(&path(tag, &owner)), "removed");
    let profile = Profile::unbound(disk.clone(), location(&disk, tag)).unwrap();
    assert_eq!(write(&profile), Ok(()));
    assert!(!disk.exists(&path(tag, &owner)), "still removed");
    assert_eq!(reread(&disk, tag, &owner), Ok(Vec::new()));
}

/// How many files were written on `disk` (each write creates one staging file).
fn writes(disk: &MemoryDisk) -> u32 {
    disk.count(Step::Create)
}

#[test]
fn a_plugin_changing_its_data_at_every_tick_is_written_once_per_interval() {
    for (large, interval) in [(false, HANDOVER_MS), (true, LARGE_HANDOVER_MS)] {
        let tag = "busy";
        let memory = disk(tag);
        let owner = reader();
        let mut files = store(&memory, tag);
        files.load(&owner, at(0)).unwrap();
        if large {
            let bulk = "x".repeat(60_000);
            for n in 0..3 {
                files
                    .put(&owner, &format!("bulk {n}"), value(json!(bulk)))
                    .unwrap();
            }
        }
        let before = writes(&memory);
        // A change at every one-second tick, for a minute.
        for second in 0..60 {
            files.put(&owner, "n", value(json!(second))).unwrap();
            files.flush(at(second * 1_000));
        }
        let handed = writes(&memory) - before;
        assert_eq!(u64::from(handed), 60_000 / interval, "large {large}");
        // What the last interval changed is not on disk yet; the host's exit hands it over.
        assert_eq!(
            reread_value(&memory, tag, &owner, "n"),
            Some(value(json!((60_000 / interval - 1) * interval / 1_000)))
        );
        files.flush_all();
        assert_eq!(
            reread_value(&memory, tag, &owner, "n"),
            Some(value(json!(59)))
        );
    }
}

/// Finding out that nothing changed encodes everything there is, outside the plugin's share of
/// time: it is done once per interval too, and not at all for a value set to what it was.
#[test]
fn values_that_end_as_they_were_are_encoded_once_per_interval() {
    let tag = "passes";
    let owner = reader();
    let mut files = store(&disk(tag), tag);
    files.load(&owner, at(0)).unwrap();
    let bulk = value(json!("x".repeat(60_000)));
    for key in ["a", "b", "c"] {
        files.put(&owner, key, bulk.clone()).unwrap();
    }
    files.flush(at(0));
    assert_eq!(files.encoded, 1);
    // Sixteen timers of a second, for a minute.
    let ticks = || (0..960_u64).map(|tick| tick * 62);
    for passed in ticks() {
        files.put(&owner, "a", bulk.clone()).unwrap();
        files.remove(&owner, "none").unwrap();
        assert_eq!(files.next_due(at(passed)), None, "nothing changed");
        files.flush(at(passed));
    }
    assert_eq!(files.encoded, 1);
    let from = 2 * LARGE_HANDOVER_MS;
    for passed in ticks() {
        files.put(&owner, "a", value(json!(passed))).unwrap();
        files.put(&owner, "a", bulk.clone()).unwrap();
        files.flush(at(from + passed));
    }
    assert_eq!(files.encoded, 1 + 60_000 / LARGE_HANDOVER_MS);
}

/// What the file holds already the exit does not look at: it has a second for every plugin.
#[test]
fn the_hosts_exit_encodes_only_what_is_not_on_the_disk() {
    let tag = "exit-looks";
    let memory = disk(tag);
    let mut files = store(&memory, tag);
    let owners: Vec<_> = (1..=4).map(|n| installation(READER, n)).collect();
    for owner in &owners {
        files.load(owner, at(0)).unwrap();
        files.put(owner, "n", value(json!(1))).unwrap();
    }
    files.flush(at(0));
    let before = files.encoded;
    files.flush_all();
    assert_eq!(files.encoded, before, "all of it is on the disk");
    // One changed; the write of another was refused, which nothing tries again before the exit.
    files.put(&owners[0], "n", value(json!(2))).unwrap();
    files.put(&owners[1], "n", value(json!(2))).unwrap();
    files.flush(at(HANDOVER_MS));
    memory.revive();
    memory.fail(Step::Replace, 1);
    files.put(&owners[1], "n", value(json!(3))).unwrap();
    files.flush(at(2 * HANDOVER_MS));
    assert!(!files.retry_pending(&owners[1]), "it cannot pass by itself");
    files.put(&owners[0], "n", value(json!(3))).unwrap();
    let before = files.encoded;
    files.flush_all();
    assert_eq!(files.encoded, before + 2);
    for (owner, last) in owners.iter().zip([3, 3, 1, 1]) {
        let kept = reread_value(&memory, tag, owner, "n");
        assert_eq!(kept, Some(value(json!(last))));
    }
}

/// What the writer has already the exit does not encode either.
#[test]
fn the_hosts_exit_leaves_what_the_writer_already_has() {
    let tag = "exit-has";
    let memory = disk(tag);
    let owner = reader();
    let (mut files, writer) = written(&memory, tag);
    files.load(&owner, at(0)).unwrap();
    files.put(&owner, "n", value(json!(1))).unwrap();
    let release = hold(&writer);
    files.flush(at(0));
    let before = files.encoded;
    files.flush_all();
    assert_eq!(files.encoded, before);
    drop(release);
    assert!(writer.flush(Duration::from_secs(30)).complete);
    let kept = reread_value(&memory, tag, &owner, "n");
    assert_eq!(kept, Some(value(json!(1))));
}

/// What a new store over `disk` reads for `owner` under `key`.
fn reread_value(disk: &MemoryDisk, tag: &str, owner: &Installation, key: &str) -> Option<Json> {
    let mut files = store(disk, tag);
    files.load(owner, at(0)).unwrap();
    files.value(owner, key).unwrap()
}

#[test]
fn the_hosts_exit_hands_over_a_write_waiting_for_its_retry() {
    let tag = "exit";
    let disk = disk(tag);
    let owner = reader();
    let (mut store, writer) = written(&disk, tag);
    store.load(&owner, at(0)).unwrap();
    store.put(&owner, "n", value(json!(1))).unwrap();
    disk.fail(Step::Write, 1);
    store.flush(at(0));
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert!(
        !disk.exists(&path(tag, &owner)),
        "failed, waiting for its delay"
    );
    store.flush_all();
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(reread(&disk, tag, &owner), Ok(vec!["n".to_owned()]));
}

#[test]
fn a_read_the_system_failed_waits_its_delay_and_reports_once() {
    let tag = "read-again";
    let disk = disk(tag);
    let owner = reader();
    holding(&disk, tag, &owner, "kept");
    let mut files = store(&disk, tag);
    disk.revive();
    disk.fail(Step::Read, 1);
    assert_eq!(files.load(&owner, at(0)), Err(StoreError::Read));
    let reads = disk.count(Step::Read);
    // Starts a caller causes within the delay read nothing and report nothing.
    for ms in [0, 500, 999] {
        assert_eq!(files.load(&owner, at(ms)), Ok(()));
    }
    assert_eq!(disk.count(Step::Read), reads);
    assert_eq!(
        files.value(&owner, "kept"),
        Err(StoreError::Read),
        "unavailable meanwhile"
    );
    // The next read fails too: the one after waits twice as long.
    disk.fail(Step::Read, 2);
    assert_eq!(files.load(&owner, at(1_000)), Err(StoreError::Read));
    let reads = disk.count(Step::Read);
    for ms in [2_000, 2_999] {
        assert_eq!(files.load(&owner, at(ms)), Ok(()));
    }
    assert_eq!(disk.count(Step::Read), reads, "two seconds, not one");
    assert_eq!(files.load(&owner, at(3_000)), Ok(()));
    assert_eq!(files.value(&owner, "kept"), Ok(Some(value(json!(1)))));
}

#[test]
fn nothing_is_read_or_written_through_a_link() {
    let owner = reader();
    // A link in place of the plugin data folder.
    let tag = "linked-folder";
    let linked = disk(tag);
    linked.add_folders(r"C:\Elsewhere").unwrap();
    linked
        .add_link(&format!(r"{}\plugin-data", folder(tag)), r"C:\Elsewhere")
        .unwrap();
    let mut files = store(&linked, tag);
    assert_eq!(
        files.load(&owner, at(0)),
        Err(StoreError::Unreadable(DataFault::Object))
    );
    assert!(files.put(&owner, "n", value(json!(1))).is_err());
    files.flush_all();
    assert!(
        linked.names(r"C:\Elsewhere").is_empty(),
        "nothing written through it"
    );

    // A link, and a hard link, in place of the data file.
    for hard in [false, true] {
        let tag = "linked-file";
        let linked = disk(tag);
        linked
            .add_folders(&format!(r"{}\plugin-data", folder(tag)))
            .unwrap();
        linked.add_folders(r"C:\Elsewhere").unwrap();
        linked
            .add_file(r"C:\Elsewhere\theirs.json", b"theirs")
            .unwrap();
        if hard {
            linked
                .add_hard_link(r"C:\Elsewhere\theirs.json", &path(tag, &owner))
                .unwrap();
        } else {
            linked
                .add_link(&path(tag, &owner), r"C:\Elsewhere\theirs.json")
                .unwrap();
        }
        let mut files = store(&linked, tag);
        assert_eq!(
            files.load(&owner, at(0)),
            Err(StoreError::Unreadable(DataFault::Object)),
            "hard {hard}"
        );
        files.flush_all();
        assert_eq!(linked.file(r"C:\Elsewhere\theirs.json").unwrap(), b"theirs");
    }
}

#[test]
fn a_write_whose_outcome_is_unknown_is_never_taken_for_the_old_content() {
    // The new bytes reach the file but their read-back fails, and so does the read that would
    // tell: the file holds what was written, which the store does not know. Set back to the
    // old values, the file is written again, not taken as holding them.
    let tag = "unknown";
    let disk = disk(tag);
    let owner = reader();
    holding(&disk, tag, &owner, "n");
    let mut files = store(&disk, tag);
    files.load(&owner, at(0)).unwrap();
    disk.revive();
    disk.fail(Step::Read, 1);
    disk.fail(Step::Read, 2);
    files.put(&owner, "n", value(json!(2))).unwrap();
    files.flush(at(0));
    assert_eq!(reread_value(&disk, tag, &owner, "n"), Some(value(json!(2))));
    assert!(files.retry_pending(&owner));
    files.put(&owner, "n", value(json!(1))).unwrap();
    files.flush_all();
    assert_eq!(reread_value(&disk, tag, &owner, "n"), Some(value(json!(1))));
    assert!(!files.retry_pending(&owner));
}

#[test]
fn a_retry_with_nothing_left_to_write_is_dropped() {
    // A write fails before it reaches the file; the plugin then sets its data back to what the
    // file holds: nothing waits to be written any more.
    let tag = "nothing-left";
    let disk = disk(tag);
    let owner = reader();
    holding(&disk, tag, &owner, "n");
    let mut files = store(&disk, tag);
    files.load(&owner, at(0)).unwrap();
    disk.revive();
    disk.fail(Step::Write, 1);
    files.put(&owner, "n", value(json!(2))).unwrap();
    files.flush(at(0));
    assert!(files.retry_pending(&owner));
    files.put(&owner, "n", value(json!(1))).unwrap();
    files.flush(at(HANDOVER_MS));
    assert!(!files.retry_pending(&owner), "nothing to write again");
    assert_eq!(reread_value(&disk, tag, &owner, "n"), Some(value(json!(1))));
}

#[test]
fn what_waits_says_when_it_goes_and_a_failure_wakes_the_host() {
    let tag = "due";
    let disk = disk(tag);
    let owner = reader();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&calls);
    let mut files = store(&disk, tag).waking(Wake::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    files.load(&owner, at(0)).unwrap();
    assert_eq!(files.next_due(at(0)), None, "nothing changed");
    // The first change after a quiet period goes at once, the next one waits its interval.
    files.put(&owner, "n", value(json!(1))).unwrap();
    assert_eq!(files.next_due(at(100)), Some(at(100)));
    files.flush(at(100));
    assert_eq!(files.next_due(at(100)), None);
    files.put(&owner, "n", value(json!(2))).unwrap();
    let second = 100 + HANDOVER_MS;
    assert_eq!(files.next_due(at(200)), Some(at(second)));
    files.flush(at(second - 1));
    assert_eq!(
        files.next_due(at(second)),
        Some(at(second)),
        "still waiting"
    );
    // Its write fails: the host is woken, and sees when it goes again.
    disk.revive();
    disk.fail(Step::Write, 1);
    files.flush(at(second));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let ready = second + HANDOVER_MS;
    assert_eq!(files.next_due(at(second)), Some(at(ready)));
    files.flush(at(ready));
    let again = ready + crate::broker::RETRY_FIRST_MS;
    assert_eq!(
        files.next_due(at(ready)),
        Some(at(again)),
        "after its delay"
    );
    files.flush(at(again));
    assert_eq!(files.next_due(at(again)), None);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(reread_value(&disk, tag, &owner, "n"), Some(value(json!(2))));
}
