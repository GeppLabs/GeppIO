use super::*;
use crate::testkit::{MemoryDisk, memory_profile};

/// A store over a new in-memory data folder written at once (no writer), and the path of
/// its document.
fn store() -> (MemoryDisk, FileStore<MemoryDisk>, String) {
    let (disk, profile) = memory_profile("store");
    let file = profile
        .file_path(ProfileFile::Workbench)
        .unwrap()
        .as_str()
        .to_owned();
    (disk, FileStore::new(Some(profile), None), file)
}

/// [`store`] holding `workbench.json` with `"um"`, read once.
fn read_store() -> (MemoryDisk, FileStore<MemoryDisk>, String) {
    let (disk, store, file) = store();
    disk.add_file(&file, b"\"um\"").unwrap();
    assert_eq!(store.get().unwrap().as_deref(), Some("\"um\""));
    (disk, store, file)
}

#[test]
fn the_document_round_trips_and_is_read_once() {
    let (disk, mut store, file) = store();
    assert_eq!(store.get().unwrap(), None);
    store.set("{\"a\":1}").unwrap();
    assert_eq!(disk.file(&file).unwrap(), b"{\"a\":1}");
    // Replacing an existing document leaves no temporary file behind.
    store.set("{\"a\":2}").unwrap();
    assert_eq!(store.get().unwrap().as_deref(), Some("{\"a\":2}"));
    let folder = file.rsplit_once('\\').unwrap().0;
    assert_eq!(disk.names(folder), ["workbench.json"]);
    // Once read, the store answers with what it knows, not with the disk.
    disk.write_file(&file, b"{\"b\":1}").unwrap();
    assert_eq!(store.get().unwrap().as_deref(), Some("{\"a\":2}"));
    // Another writer since: the write is refused and changes nothing.
    assert!(store.set("{\"a\":3}").is_err());
    assert_eq!(disk.file(&file).unwrap(), b"{\"b\":1}");
    // Without a profile nothing is read and a save is refused, not reported as done.
    let mut none = FileStore::<RealDisk>::new(None, None);
    assert_eq!(none.get().unwrap(), None);
    assert!(none.set("{}").is_err());
}

#[test]
fn an_unreadable_document_is_an_error_until_it_reads() {
    let (disk, store, file) = store();
    // Unreadable documents are errors (kept by recovery), never "no document".
    disk.add_file(&file, &[0x7b, 0xff, 0x7d]).unwrap();
    assert!(store.get().is_err(), "invalid UTF-8");
    disk.write_file(&file, &vec![b' '; LIMIT + 1]).unwrap();
    assert!(store.get().is_err(), "over the format's limit");
    disk.write_file(&file, &vec![b' '; LIMIT]).unwrap();
    assert!(store.get().unwrap().is_some(), "exactly at the limit");
}

#[test]
fn a_document_above_the_limit_stays_on_disk_until_a_saved_preview_replaces_it() {
    let (disk, mut store, file) = store();
    let large = vec![b' '; LIMIT + 1];
    disk.add_file(&file, &large).unwrap();
    // Not read, not "no document": the session opens in recovery without a document.
    assert!(store.get().is_err());
    assert_eq!(disk.file(&file).unwrap(), large);
    assert_eq!(store.holds(None), Ok(true));
    assert_eq!(store.holds(Some("{}")), Ok(false));
    // Another program rewrites it meanwhile: the save is a conflict, and it is kept.
    disk.write_file(&file, &vec![b'x'; LIMIT + 2]).unwrap();
    assert_eq!(store.waited().set("\"um\""), Err(StoreError::Conflict));
    assert_eq!(disk.file(&file).unwrap().len(), LIMIT + 2);
    // Replaced by a small document between the refused read and the lookup of its entry: the
    // store records nothing, and the session's check then finds another content.
    let (disk, store, file) = super::tests::store();
    disk.add_file(&file, &large).unwrap();
    disk.rewrite_after_read(disk.count(geppio_fs::disk::memory::Step::Read) + 1, b"{}");
    assert!(store.get().is_err());
    assert_eq!(store.holds(None), Ok(false));
    assert_eq!(disk.file(&file).unwrap(), b"{}");
    // Found again as it is now, a saved preview replaces it.
    let (disk, mut store, file) = super::tests::store();
    disk.add_file(&file, &large).unwrap();
    assert!(store.get().is_err());
    assert_eq!(store.waited().set("\"um\""), Ok(()));
    assert_eq!(disk.file(&file).unwrap(), b"\"um\"");
    assert_eq!(store.holds(Some("\"um\"")), Ok(true));
}

#[test]
fn a_change_of_the_witness_alone_does_not_refuse_a_save() {
    let (disk, mut store, file) = read_store();
    // Another program rewrites the same content (its change time moves).
    disk.write_file(&file, b"\"um\"").unwrap();
    store.set("\"dois\"").unwrap();
    assert_eq!(disk.file(&file).unwrap(), b"\"dois\"");
    // And again after a write of its own.
    disk.write_file(&file, b"\"dois\"").unwrap();
    store.set("\"tres\"").unwrap();
    assert_eq!(disk.file(&file).unwrap(), b"\"tres\"");
}

#[test]
fn a_content_of_anyone_else_is_never_written_over() {
    let (disk, mut store, file) = read_store();
    disk.write_file(&file, b"\"outro\"").unwrap();
    assert!(store.set("\"dois\"").is_err());
    assert!(store.set("\"dois\"").is_err(), "nothing was taken from it");
    assert_eq!(disk.file(&file).unwrap(), b"\"outro\"");
    // A file that appeared where none was read is refused too.
    let (disk, profile) = memory_profile("store");
    let mut empty = FileStore::new(Some(profile.clone()), None);
    assert_eq!(empty.get().unwrap(), None);
    let path = profile.file_path(ProfileFile::Workbench).unwrap();
    disk.add_file(path.as_str(), b"\"novo\"").unwrap();
    assert!(empty.set("\"dois\"").is_err());
    // Opened again, the store reads the other content, and a save goes on.
    let mut reopened = FileStore::new(Some(profile), None);
    assert_eq!(reopened.get().unwrap().as_deref(), Some("\"novo\""));
    reopened.set("\"dois\"").unwrap();
}

#[test]
fn a_save_whose_outcome_was_not_confirmed_does_not_block_the_next() {
    use geppio_fs::disk::memory::Step;
    let (disk, mut store, file) = read_store();
    // The read-back after the rename fails: the new content is in place, unconfirmed.
    disk.fail(Step::Read, disk.count(Step::Read) + 1);
    assert!(store.set("\"dois\"").is_err());
    assert_eq!(disk.file(&file).unwrap(), b"\"dois\"");
    store.set("\"tres\"").unwrap();
    assert_eq!(disk.file(&file).unwrap(), b"\"tres\"");
    // Not in place (the rename refused): the next save goes on too.
    disk.fail(Step::Replace, disk.count(Step::Replace) + 1);
    assert!(store.set("\"quatro\"").is_err());
    assert_eq!(disk.file(&file).unwrap(), b"\"tres\"");
    store.set("\"cinco\"").unwrap();
    assert_eq!(disk.file(&file).unwrap(), b"\"cinco\"");
}

/// With a writer, a save issued from any thread is written on the writer's thread, in the
/// background; a refused write comes back as the writer's failure, with its file.
#[test]
fn saves_are_written_on_the_writer_thread() {
    let (disk, unbound) = memory_profile("writer");
    let location = geppio_fs::profile::locate::test(
        &disk,
        unbound.path().as_str(),
        std::path::Path::new(r"C:\Temp"),
        Some(crate::testkit::MEMORY_APP_DATA),
    )
    .unwrap();
    let profile = Profile::new(disk.clone(), location).unwrap();
    let (writer, failures) = Writer::start(profile.clone()).unwrap();
    let mut store = FileStore::new(Some(profile.clone()), Some(writer.clone()));
    assert_eq!(store.get().unwrap(), None);
    // From another thread than this one and the writer's.
    let mut moved = store.clone();
    std::thread::spawn(move || moved.set("\"um\"").unwrap())
        .join()
        .unwrap();
    assert!(writer.flush(std::time::Duration::from_secs(10)).complete);
    let file = profile.file_path(ProfileFile::Workbench).unwrap();
    assert_eq!(disk.file(file.as_str()).unwrap(), b"\"um\"");
    let writers = disk.writers();
    assert!(!writers.is_empty());
    assert!(
        writers
            .iter()
            .all(|thread| thread == geppio_fs::writer::THREAD),
        "{writers:?}"
    );
    // Another program's content: the save returns at once, the failure comes later.
    disk.write_file(file.as_str(), b"\"outro\"").unwrap();
    store.set("\"dois\"").unwrap();
    let flushed = writer.flush(std::time::Duration::from_secs(10));
    let conflict = geppio_fs::Failure {
        key: ProfileFile::Workbench.into(),
        error: FsError::Changed,
    };
    // The job may end before the flush is asked for: the flush then has nothing to report,
    // and the failure is the one already delivered.
    assert!(flushed.complete);
    assert!(flushed.failures.iter().all(|failure| *failure == conflict));
    assert_eq!(failures.try_next(), Some(conflict));
    assert_eq!(disk.file(file.as_str()).unwrap(), b"\"outro\"");
}

#[test]
fn the_session_check_compares_what_the_store_knows() {
    use geppio_core::workbench::WorkbenchStore as _;
    let (disk, mut store, file) = read_store();
    assert_eq!(store.holds(Some("\"um\"")), Ok(true));
    assert_eq!(store.holds(None), Ok(false));
    store.set("\"dois\"").unwrap();
    assert_eq!(store.holds(Some("\"dois\"")), Ok(true));
    // The disk is not read again.
    disk.write_file(&file, b"\"outro\"").unwrap();
    assert_eq!(store.holds(Some("\"dois\"")), Ok(true));
    // Before a first read, it reads.
    let (disk, store, file) = super::tests::store();
    disk.add_file(&file, b"\"um\"").unwrap();
    assert_eq!(store.holds(Some("\"um\"")), Ok(true));
}

#[test]
fn an_explicit_save_reports_its_outcome_and_keeps_what_the_store_knew_on_failure() {
    use geppio_fs::disk::memory::Step;
    // Another program's content: a conflict, and the store still knows its own document.
    let (disk, mut store, file) = read_store();
    disk.write_file(&file, b"\"outro\"").unwrap();
    assert_eq!(store.waited().set("\"dois\""), Err(StoreError::Conflict));
    assert_eq!(store.holds(Some("\"um\"")), Ok(true));
    assert_eq!(disk.file(&file).unwrap(), b"\"outro\"");
    // A write that fails: a failure, not a conflict.
    let (disk, mut store, file) = read_store();
    disk.fail(Step::Create, disk.count(Step::Create) + 1);
    assert!(matches!(
        store.waited().set("\"dois\""),
        Err(StoreError::Failed(_))
    ));
    assert_eq!(store.holds(Some("\"um\"")), Ok(true));
    // Then it succeeds, and the store knows the new document.
    assert_eq!(store.waited().set("\"tres\""), Ok(()));
    assert_eq!(store.holds(Some("\"tres\"")), Ok(true));
    assert_eq!(disk.file(&file).unwrap(), b"\"tres\"");
}

#[test]
fn an_explicit_save_past_its_bound_is_a_failure_and_never_written_late() {
    let (disk, unbound) = memory_profile("bound");
    let location = geppio_fs::profile::locate::test(
        &disk,
        unbound.path().as_str(),
        std::path::Path::new(r"C:\Temp"),
        Some(crate::testkit::MEMORY_APP_DATA),
    )
    .unwrap();
    let profile = Profile::new(disk.clone(), location).unwrap();
    let file = profile.file_path(ProfileFile::Workbench).unwrap();
    disk.add_file(file.as_str(), b"\"um\"").unwrap();
    let (writer, failures) = Writer::start(profile.clone()).unwrap();
    let mut store = FileStore::new(Some(profile), Some(writer.clone()));
    assert_eq!(store.get().unwrap().as_deref(), Some("\"um\""));
    // The writer is busy with another job past the bound.
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (started, running) = std::sync::mpsc::channel::<()>();
    writer.submit(ProfileFile::Preferences, move |_| {
        let _ = started.send(());
        let _ = wait.recv();
        Ok(())
    });
    running.recv().unwrap();
    let mut waited = Waited {
        store: &mut store,
        bound: Some(Duration::from_millis(20)),
    };
    assert!(matches!(waited.set("\"dois\""), Err(StoreError::Failed(_))));
    assert_eq!(store.holds(Some("\"um\"")), Ok(true));
    // Once the writer is free, the cancelled job writes nothing.
    release.send(()).unwrap();
    assert!(writer.flush(Duration::from_secs(10)).complete);
    assert_eq!(disk.file(file.as_str()).unwrap(), b"\"um\"");
    assert_eq!(failures.try_next(), None);
    // The next save goes on.
    assert_eq!(store.waited().set("\"tres\""), Ok(()));
    assert_eq!(disk.file(file.as_str()).unwrap(), b"\"tres\"");
}

#[test]
fn a_file_that_cannot_be_read_again_is_a_failure_and_one_gone_is_written_again() {
    use geppio_fs::disk::memory::Step;
    let (disk, mut store, file) = read_store();
    // The witness moved, and reading the file again fails: a failure, not a conflict.
    disk.write_file(&file, b"\"um\"").unwrap();
    disk.fail(Step::Read, disk.count(Step::Read) + 1);
    assert!(matches!(
        store.waited().set("\"dois\""),
        Err(StoreError::Failed(_))
    ));
    assert_eq!(disk.file(&file).unwrap(), b"\"um\"");
    // The file is gone: written again where none is.
    disk.remove_entry(&file).unwrap();
    assert_eq!(store.waited().set("\"dois\""), Ok(()));
    assert_eq!(disk.file(&file).unwrap(), b"\"dois\"");
}

#[test]
fn the_confirmed_content_stays_the_store_own_after_many_unconfirmed_writes() {
    use geppio_fs::disk::memory::Step;
    let (disk, mut store, file) = read_store();
    // Four writes in place whose read-back fails: more than the unconfirmed ones kept.
    for (index, content) in ["\"a\"", "\"b\"", "\"c\"", "\"d\""].into_iter().enumerate() {
        // The first write's read-back is the next read; each later one reads the file again
        // first (its witness moved), then reads back.
        let skip = if index == 0 { 1 } else { 2 };
        disk.fail(Step::Read, disk.count(Step::Read) + skip);
        assert!(matches!(
            store.waited().set(content),
            Err(StoreError::Failed(_))
        ));
        assert_eq!(disk.file(&file).unwrap(), content.as_bytes());
    }
    // The content last confirmed is back in the file: still the store's own.
    disk.write_file(&file, b"\"um\"").unwrap();
    assert_eq!(store.waited().set("\"e\""), Ok(()));
    assert_eq!(disk.file(&file).unwrap(), b"\"e\"");
}
