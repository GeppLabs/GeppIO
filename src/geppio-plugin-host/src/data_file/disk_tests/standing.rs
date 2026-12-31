//! How a plugin's data stands as the application tells the person, over a disk that fails.

use super::*;
use crate::own_files::{FileState, OwnFile, OwnFiles};

/// The store of `disk` with `owner`'s data read, its writer, how its files stand, and how many
/// times the host was woken.
struct Kept {
    store: DataFiles<MemoryDisk>,
    writer: Writer<MemoryDisk>,
    own: OwnFiles,
    calls: Arc<AtomicUsize>,
    owner: Installation,
}

impl Kept {
    fn new(disk: &MemoryDisk, tag: &str) -> Kept {
        let (store, writer) = written(disk, tag);
        let (own, calls) = (OwnFiles::default(), Arc::new(AtomicUsize::new(0)));
        let count = Arc::clone(&calls);
        let mut store = store.marking(own.clone()).waking(Wake::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        let owner = reader();
        store.load(&owner, at(0)).unwrap();
        Kept {
            store,
            writer,
            own,
            calls,
            owner,
        }
    }

    fn put(&mut self, n: u32) {
        self.store.put(&self.owner, "n", value(json!(n))).unwrap();
    }

    /// A tick at `ms`, and what it hands over is done.
    fn tick(&mut self, ms: u64) -> Option<FileState> {
        self.store.flush(at(ms));
        assert!(self.writer.flush(Duration::from_secs(30)).complete);
        self.moved()
    }

    /// The ticks of each second in `from..=to`, until one moves how the file stands.
    fn until_it_moves(&mut self, from: u64, to: u64) -> Option<(u64, FileState)> {
        let mut seconds = (from..=to).step_by(1_000);
        seconds.find_map(|ms| Some((ms, self.tick(ms)?)))
    }

    /// How its file stands now, when that moved since the last time.
    fn moved(&self) -> Option<FileState> {
        self.own.take().remove(&OwnFile::Data(self.owner.id()))
    }

    fn woken(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[test]
fn a_file_that_cannot_be_read_stands_so_and_is_kept() {
    let tag = "stands-unread";
    let disk = disk(tag);
    let owner = reader();
    disk.add_folders(&format!(r"{}\plugin-data", folder(tag)))
        .unwrap();
    disk.add_file(&path(tag, &owner), b"{\"kind\":").unwrap();
    let own = OwnFiles::default();
    let mut files = store(&disk, tag).marking(own.clone());
    assert!(files.load(&owner, at(0)).is_err());
    let data = OwnFile::Data(owner.id());
    assert_eq!(own.take().remove(&data), Some(FileState::Unread));
    assert!(files.put(&owner, "n", value(json!(1))).is_err());
    files.flush(at(0));
    files.flush_all();
    assert!(own.take().is_empty());
    assert_eq!(disk.file(&path(tag, &owner)).unwrap(), b"{\"kind\":");
    // The person removes it with its plugin: nothing is left to tell.
    files.forget(&owner).unwrap();
    assert_eq!(own.take().remove(&data), Some(FileState::Well));
    assert!(!disk.exists(&path(tag, &owner)));
}

/// A read that the system failed is told at once, since nothing may read the file again; one that
/// does and finds it ends that.
#[test]
fn a_read_that_goes_through_later_ends_it() {
    let tag = "stands-read";
    let disk = disk(tag);
    let owner = reader();
    holding(&disk, tag, &owner, "kept");
    let own = OwnFiles::default();
    let mut files = store(&disk, tag).marking(own.clone());
    disk.revive();
    disk.fail(Step::Read, 1);
    assert_eq!(files.load(&owner, at(0)), Err(StoreError::Read));
    let data = OwnFile::Data(owner.id());
    assert_eq!(own.take().remove(&data), Some(FileState::Unread));
    assert_eq!(files.load(&owner, at(500)), Ok(()));
    assert!(own.take().is_empty(), "it was not read yet");
    assert_eq!(files.load(&owner, at(1_000)), Ok(()));
    assert_eq!(own.take().remove(&data), Some(FileState::Well));
}

/// Told at the second failure in a row, taken back by the first write that goes through, which
/// alone of the good ones wakes the host.
#[test]
fn a_write_that_may_pass_is_told_when_the_next_fails_too() {
    let tag = "stands-twice";
    let disk = disk(tag);
    let mut kept = Kept::new(&disk, tag);
    disk.revive();
    disk.fail(Step::Write, 2);
    disk.fail(Step::Write, 3);
    kept.put(1);
    assert_eq!((kept.tick(0), kept.woken()), (None, 0));
    kept.put(2);
    assert_eq!((kept.tick(HANDOVER_MS), kept.woken()), (None, 1));
    let from = HANDOVER_MS + 1_000;
    let told = kept.until_it_moves(from, 60_000);
    let (at, state) = told.expect("the second one is told");
    assert_eq!((state, kept.woken()), (FileState::Unsaved, 2));
    assert!(at <= from + HANDOVER_MS + 1_000, "{at} ms");
    let ended = kept.until_it_moves(at + 1_000, 60_000);
    assert_eq!(ended.map(|(_, state)| state), Some(FileState::Well));
    assert_eq!(kept.woken(), 3);
    kept.put(3);
    assert_eq!(kept.until_it_moves(61_000, 90_000), None);
    assert_eq!(kept.woken(), 3);
}

/// What another program wrote stops the write until something changes: told at once.
#[test]
fn a_write_that_another_program_stops_is_told_at_once() {
    let tag = "stands-conflict";
    let disk = disk(tag);
    let mut kept = Kept::new(&disk, tag);
    kept.put(1);
    assert_eq!(kept.tick(0), None);
    let own = disk.file(&path(tag, &kept.owner)).unwrap();
    disk.write_file(&path(tag, &kept.owner), b"{}").unwrap();
    kept.put(2);
    assert_eq!(kept.tick(HANDOVER_MS), Some(FileState::Unsaved));
    assert_eq!(disk.file(&path(tag, &kept.owner)).unwrap(), b"{}");
    // The plugin went back to what the file held, and so did the other program.
    disk.write_file(&path(tag, &kept.owner), &own).unwrap();
    kept.put(1);
    let ended = kept.until_it_moves(2 * HANDOVER_MS, 60_000);
    assert_eq!(ended.map(|(_, state)| state), Some(FileState::Well));
}

/// The data goes with its plugin: that its removal failed is no change that was not saved.
#[test]
fn a_removal_that_failed_is_not_called_a_save() {
    let tag = "stands-removed";
    let disk = disk(tag);
    let mut kept = Kept::new(&disk, tag);
    kept.put(1);
    assert_eq!(kept.tick(0), None);
    disk.revive();
    disk.fail(Step::Remove, 1);
    let owner = kept.owner.clone();
    kept.store.forget(&owner).unwrap();
    assert!(kept.writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(kept.store.problems().len(), 1, "it is in the notes");
    assert_eq!(kept.moved(), None);
}
