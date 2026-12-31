//! How the grants file stands as the application tells the person, over a disk that fails.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::own_files::{FileState, OwnFile, OwnFiles};
use crate::wake::Wake;

const BOUND: Duration = Duration::from_secs(30);

/// The file of `disk`, read, and how it stands.
fn loaded(disk: &MemoryDisk, tag: &str) -> (GrantsFile<MemoryDisk>, OwnFiles) {
    let own = OwnFiles::default();
    let file = grants(disk, tag).marking(own.clone());
    file.load(&installed(), &Policy::open(), now()).unwrap();
    (file, own)
}

/// How it stands now, when that moved since the last time.
fn moved(own: &OwnFiles) -> Option<FileState> {
    own.take().remove(&OwnFile::Grants)
}

#[test]
fn a_file_that_cannot_be_read_stands_so_whatever_is_saved() {
    let tag = "stands-unread";
    let disk = disk(tag);
    disk.add_file(&file(tag), b"{\"kind\":").unwrap();
    let own = OwnFiles::default();
    let file_ = grants(&disk, tag).marking(own.clone());
    assert!(file_.load(&installed(), &Policy::open(), now()).is_err());
    assert_eq!(moved(&own), Some(FileState::Unread));
    assert_eq!(file_.save(&sample()), Err(HostError::NotLoaded));
    let waited = file_.save_waited(&sample(), BOUND);
    assert_eq!(waited, Err(HostError::NotLoaded));
    assert_eq!(moved(&own), None, "one cause is told once");
    assert_eq!(disk.file(&file(tag)).unwrap(), b"{\"kind\":");
}

#[test]
fn a_save_that_may_pass_is_told_when_the_next_fails_too() {
    let tag = "stands-twice";
    let disk = disk(tag);
    let (file_, own) = loaded(&disk, tag);
    disk.revive();
    disk.fail(Step::Write, 1);
    // One that the person waited for counts like the queued ones.
    assert!(file_.save_waited(&smaller(), BOUND).is_err());
    assert_eq!(moved(&own), None);
    file_.save(&smaller()).unwrap();
    assert_eq!(moved(&own), None, "nobody was told");
    disk.revive();
    disk.fail(Step::Write, 1);
    disk.fail(Step::Write, 2);
    assert!(file_.save(&sample()).is_err());
    assert_eq!(moved(&own), None, "the first one again");
    assert!(file_.save_waited(&sample(), BOUND).is_err());
    assert_eq!(moved(&own), Some(FileState::Unsaved));
    file_.save_waited(&sample(), BOUND).unwrap();
    assert_eq!(moved(&own), Some(FileState::Well));
}

#[test]
fn a_save_that_another_program_stops_is_told_at_once() {
    let tag = "stands-conflict";
    let disk = disk(tag);
    let (file_, own) = loaded(&disk, tag);
    file_.save(&smaller()).unwrap();
    disk.write_file(&file(tag), b"{}").unwrap();
    assert!(file_.save(&sample()).is_err());
    assert_eq!(moved(&own), Some(FileState::Unsaved));
    assert_eq!(disk.file(&file(tag)).unwrap(), b"{}", "it is kept");
}

/// On the writer's thread the host is woken by what fails, and by the one save that ends what was
/// told; the others wake nobody.
#[test]
fn the_save_that_ends_a_failure_wakes_the_host_once() {
    let tag = "stands-writer";
    let disk = disk(tag);
    let profile = Profile::new(disk.clone(), location(&disk, tag)).unwrap();
    let (writer, _failures) = Writer::start(profile.clone()).unwrap();
    let (own, calls) = (OwnFiles::default(), Arc::new(AtomicUsize::new(0)));
    let count = Arc::clone(&calls);
    let file_ = GrantsFile::new(profile, Some(writer.clone()))
        .marking(own.clone())
        .waking(Wake::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
    file_.load(&installed(), &Policy::open(), now()).unwrap();
    disk.revive();
    disk.fail(Step::Write, 2);
    disk.fail(Step::Write, 3);
    let save = |store: &GrantStore| {
        file_.save(store).unwrap();
        assert!(writer.flush(BOUND).complete);
        (moved(&own), calls.load(Ordering::SeqCst))
    };
    assert_eq!(save(&smaller()), (None, 0));
    assert_eq!(save(&sample()), (None, 1));
    assert_eq!(save(&sample()), (Some(FileState::Unsaved), 2));
    assert_eq!(save(&sample()), (Some(FileState::Well), 3));
    assert_eq!(save(&smaller()), (None, 3));
}
