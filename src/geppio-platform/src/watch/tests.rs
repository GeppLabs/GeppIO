#![cfg(windows)]

use std::collections::HashSet;
use std::os::windows::io::AsHandle as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;

use super::windows::Counts;
use super::*;
use crate::identity::{file_identity, windows as native};
use crate::pin::{RenameOutcome, create_in, pin_folder};
use crate::tests::{Scratch, set_offline};

/// The longest a test waits for an answer. Only a system that never answers reaches it: then
/// the test fails with a message instead of never ending. No result depends on its length.
const BOUND: Duration = Duration::from_secs(60);
/// How long a test gives an answer that must not come. A machine too slow to show it in this
/// time makes the check weaker, never wrong.
const QUIET: Duration = Duration::from_millis(300);
/// The most answers a test reads for one thing: only a system that reports without an end
/// reaches it.
const ANSWERS: usize = 100_000;
/// The pause between answers, in the tests that need a short one.
const PAUSE: Duration = Duration::from_millis(50);

type Opened = Result<(FolderWatch, WatchStop), WatchRefusal>;

/// Opens a watch on a thread that has ended when this returns; the tests then ask the watch
/// from another thread, since it does not depend on the one that opened it.
fn open(path: &str, expected: Identity, reach: Reach, pause: Duration, size: usize) -> Opened {
    let (sender, opened) = channel();
    let path = path.to_owned();
    let thread = thread::spawn(move || {
        let _ = sender.send(watch_with(&path, expected, reach, pause, size));
    });
    let opened = opened.recv_timeout(BOUND).expect("an opening");
    thread.join().expect("the opening thread");
    opened
}

/// Why the folder at `path`, expected to be `expected`, is not watched (`None` when it is).
fn refusal(path: &str, expected: Identity) -> Option<WatchRefusal> {
    let size = Reach::Subtree.buffer();
    open(path, expected, Reach::Subtree, Duration::ZERO, size).err()
}

/// An answer, with names a failed test can print: they are the test's own.
#[derive(Debug, PartialEq, Eq)]
enum Got {
    Changes(Vec<(What, String)>),
    Lost,
    Ended,
    Stopped,
}

impl From<Watched> for Got {
    fn from(answer: Watched) -> Self {
        match answer {
            Watched::Changes(changes) => {
                let owned = |change: Change<'_>| (change.what, change.path.to_owned());
                Self::Changes(changes.iter().map(owned).collect())
            }
            Watched::Lost => Self::Lost,
            Watched::Ended => Self::Ended,
            Watched::Stopped => Self::Stopped,
        }
    }
}

/// A watch on a thread of its own, which asks it once per request of the test: a wait that
/// never ends stays there, and the test goes on to fail.
struct Watcher {
    requests: Option<Sender<()>>,
    answers: Receiver<Got>,
    /// Gets the processor time the thread used, in microseconds, once the watch is dropped.
    released: Receiver<Option<u64>>,
    stop: WatchStop,
    counts: Arc<Counts>,
}

impl Watcher {
    fn over((mut watch, stop): (FolderWatch, WatchStop)) -> Self {
        let counts = watch.inner.counts.clone();
        let (requests, asked) = channel::<()>();
        let (answer, answers) = channel::<Got>();
        let (release, released) = channel();
        thread::spawn(move || {
            while asked.recv().is_ok() {
                if answer.send(watch.wait().into()).is_err() {
                    break;
                }
            }
            drop(watch);
            let _ = release.send(crate::clock::thread_processor_us());
        });
        Self {
            requests: Some(requests),
            answers,
            released,
            stop,
            counts,
        }
    }

    /// Watches the existing folder at `path`, with `pause` after each answer.
    fn paced(path: &str, reach: Reach, pause: Duration) -> Self {
        let expected = file_identity(path).expect("the folder's identity");
        let opened = open(path, expected, reach, pause, reach.buffer());
        Self::over(opened.expect("a watch"))
    }

    /// Watches everything below the existing folder at `path`, without a pause.
    fn below(path: &str) -> Self {
        Self::paced(path, Reach::Subtree, Duration::ZERO)
    }

    /// Asks for the next answer, without waiting for it.
    fn ask(&self) {
        let requests = self.requests.as_ref().expect("an open watch");
        requests.send(()).expect("the watch's thread");
    }

    /// The answer to the last [`Watcher::ask`].
    fn answer(&self) -> Got {
        self.answers.recv_timeout(BOUND).expect("an answer")
    }

    /// Whether the last [`Watcher::ask`] is still without an answer after a while.
    fn is_quiet(&self) -> bool {
        self.answers.recv_timeout(QUIET) == Err(RecvTimeoutError::Timeout)
    }

    fn next(&self) -> Got {
        self.ask();
        self.answer()
    }

    /// Asks until every one of `wanted` was reported, and returns all that was. How the system
    /// divides changes into answers, and what else it reports with them, is not checked.
    fn until(&self, wanted: &[(What, &str)]) -> Vec<(What, String)> {
        let mut missing = wanted.to_vec();
        let mut all = Vec::new();
        for _ in 0..ANSWERS {
            match self.next() {
                Got::Changes(changes) => {
                    missing.retain(|(what, path)| {
                        !changes.iter().any(|(w, p)| w == what && p == path)
                    });
                    all.extend(changes);
                }
                other => panic!("{other:?} before {missing:?}"),
            }
            if missing.is_empty() {
                return all;
            }
        }
        panic!("{missing:?} never came");
    }

    /// The final answer, after whatever changes are still reported before it.
    fn end(&self) -> Got {
        for _ in 0..ANSWERS {
            match self.next() {
                Got::Changes(_) | Got::Lost => {}
                end => return end,
            }
        }
        panic!("the watch goes on");
    }

    /// Drops the watch, which owes no answer any more, and waits until its thread did; the
    /// processor time that thread used, in microseconds.
    fn close(&mut self) -> Option<u64> {
        self.requests = None;
        self.released.recv_timeout(BOUND).expect("a dropped watch")
    }

    /// Requests issued, waits returned and requests cancelled so far, the opening's included.
    fn counted(&self) -> [u32; 3] {
        let count = |count: &AtomicU32| count.load(Ordering::SeqCst);
        let counts = &self.counts;
        [&counts.requests, &counts.returns, &counts.cancels].map(count)
    }

    /// How long the last wait that returned could have lasted, in milliseconds.
    fn limit(&self) -> u32 {
        self.counts.limit.load(Ordering::SeqCst)
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // In a test that fails, the thread may still be in a wait: that one ends when `stop` is
        // dropped, after this.
        if !thread::panicking() && self.requests.is_some() {
            self.close();
        }
    }
}

/// A new folder `name` inside the scratch folder.
fn folder(scratch: &Scratch, name: &str) -> String {
    let path = scratch.path(name);
    std::fs::create_dir(&path).unwrap();
    path
}

fn write(scratch: &Scratch, name: &str) {
    std::fs::write(scratch.path(name), b"content").unwrap();
}

/// Creates a folder whose name is not text, with half of a surrogate pair in it.
fn folder_without_text(parent: &std::path::Path) {
    use std::os::windows::ffi::OsStringExt as _;
    let name = std::ffi::OsString::from_wide(&[0x61, 0xD800]);
    std::fs::create_dir(parent.join(name)).unwrap();
}

fn rename(scratch: &Scratch, from: &str, to: &str) -> std::io::Result<()> {
    std::fs::rename(scratch.path(from), scratch.path(to))
}

#[test]
fn a_change_in_a_watched_folder_is_reported() {
    let scratch = Scratch::new("watch-change");
    write(&scratch, "before.txt");
    let watch = Watcher::below(&scratch.folder());
    // Written in place with as many bytes as it had, and then with more.
    let mut before = std::fs::File::options();
    let mut before = before.write(true).open(scratch.path("before.txt")).unwrap();
    std::io::Write::write_all(&mut before, b"CONTENT").unwrap();
    drop(before);
    watch.until(&[(What::Modified, "before.txt")]);
    std::fs::write(scratch.path("before.txt"), b"another content").unwrap();
    watch.until(&[(What::Modified, "before.txt")]);
    let longest = "n".repeat(251) + ".txt";
    for name in [
        "plain.txt",
        "a\u{e7}\u{e3}o \u{4e2d} \u{1f600}.txt",
        longest.as_str(),
    ] {
        write(&scratch, name);
        watch.until(&[(What::Added, name)]);
        let new = format!("m{}", &name[1..]);
        rename(&scratch, name, &new).unwrap();
        watch.until(&[(What::RenamedFrom, name), (What::RenamedTo, &new)]);
        std::fs::remove_file(scratch.path(&new)).unwrap();
        watch.until(&[(What::Removed, &new)]);
    }
}

/// The usual order of a watch in use: it waits already when the change comes.
#[test]
fn a_blocked_wait_is_answered_by_a_change_and_by_the_folders_end() {
    let scratch = Scratch::new("watch-blocked");
    let path = folder(&scratch, "project");
    let watch = Watcher::below(&path);
    watch.ask();
    assert!(watch.is_quiet());
    folder(&scratch, r"project\new");
    let added = (What::Added, "new".to_owned());
    assert_eq!(watch.answer(), Got::Changes(vec![added]));
    std::fs::remove_dir(scratch.path(r"project\new")).unwrap();
    watch.until(&[(What::Removed, "new")]);
    watch.ask();
    assert!(watch.is_quiet());
    std::fs::remove_dir(&path).unwrap();
    assert_eq!(watch.answer(), Got::Ended);
}

#[test]
fn a_change_of_attributes_alone_is_not_reported() {
    let scratch = Scratch::new("watch-attributes");
    write(&scratch, "file.txt");
    let watch = Watcher::below(&scratch.folder());
    set_offline(&scratch.plain("file.txt"));
    write(&scratch, "marker.txt");
    // The marker came after it, which would have been reported before the marker.
    let all = watch.until(&[(What::Added, "marker.txt")]);
    let marked = all.iter().any(|(_, path)| path == "file.txt");
    assert!(!marked, "{all:?}");
}

#[test]
fn a_rename_into_the_folder_is_reported() {
    let scratch = Scratch::new("watch-into");
    let project = folder(&scratch, "project");
    write(&scratch, "outside.txt");
    write(&scratch, r"project\target.txt");
    let watch = Watcher::below(&project);
    rename(&scratch, "outside.txt", r"project\moved in.txt").unwrap();
    watch.until(&[(What::Added, "moved in.txt")]);
    // Written aside and renamed over the target, as many programs save.
    write(&scratch, r"project\aside.tmp");
    rename(&scratch, r"project\aside.tmp", r"project\target.txt").unwrap();
    watch.until(&[
        (What::RenamedFrom, "aside.tmp"),
        (What::RenamedTo, "target.txt"),
    ]);
    rename(&scratch, r"project\target.txt", "moved out.txt").unwrap();
    watch.until(&[(What::Removed, "target.txt")]);
}

#[test]
fn a_save_under_a_watch_works_and_is_reported() {
    use std::io::Write as _;
    let scratch = Scratch::new("watch-save");
    let project = folder(&scratch, "project");
    write(&scratch, r"project\target.txt");
    let identity = file_identity(&project).unwrap();
    let watch = Watcher::below(&project);
    // The folder is held for the write while it is watched, and can be watched while it is held.
    let pin = pin_folder(&project, identity).expect("a held folder");
    let second = Watcher::below(&project);
    let mut staged = create_in(&pin, "a.tmp").expect("a new file");
    staged.file().unwrap().write_all(b"saved").unwrap();
    assert_eq!(
        staged.rename_replace(&pin, "target.txt"),
        RenameOutcome::Moved
    );
    staged.close();
    drop(pin);
    let target = scratch.path(r"project\target.txt");
    assert_eq!(std::fs::read(target).unwrap(), b"saved");
    for watch in [watch, second] {
        watch.until(&[(What::Added, "a.tmp"), (What::RenamedTo, "target.txt")]);
    }
}

#[test]
fn a_change_right_after_opening_is_reported() {
    let scratch = Scratch::new("watch-first");
    for round in 0..200 {
        let watch = Watcher::paced(&scratch.folder(), Reach::Folder, Duration::ZERO);
        let name = format!("{round}.txt");
        write(&scratch, &name);
        watch.until(&[(What::Added, &name)]);
    }
}

#[test]
fn a_subtree_reports_changes_below_and_a_folder_does_not() {
    let scratch = Scratch::new("watch-reach");
    folder(&scratch, "inner");
    folder(&scratch, r"inner\deeper");
    let subtree = Watcher::below(&scratch.folder());
    let single = Watcher::paced(&scratch.folder(), Reach::Folder, Duration::ZERO);
    write(&scratch, r"inner\deeper\file.txt");
    write(&scratch, "marker.txt");
    subtree.until(&[
        (What::Added, r"inner\deeper\file.txt"),
        (What::Added, "marker.txt"),
    ]);
    // The marker came after the change below, which would have been reported before it.
    let all = single.until(&[(What::Added, "marker.txt")]);
    let below = all.iter().any(|(_, path)| path.contains('\\'));
    assert!(!below, "{all:?}");
}

#[test]
fn a_folder_inside_a_watched_subtree_can_be_renamed_and_deleted() {
    let scratch = Scratch::new("watch-inside");
    folder(&scratch, "inside");
    write(&scratch, r"inside\file.txt");
    let watch = Watcher::below(&scratch.folder());
    rename(&scratch, "inside", "renamed").unwrap();
    watch.until(&[(What::RenamedFrom, "inside"), (What::RenamedTo, "renamed")]);
    std::fs::remove_dir_all(scratch.path("renamed")).unwrap();
    watch.until(&[
        (What::Removed, r"renamed\file.txt"),
        (What::Removed, "renamed"),
    ]);
    // Its name is free: nothing holds it on the watch's account.
    folder(&scratch, "renamed");
    write(&scratch, r"renamed\again.txt");
    watch.until(&[(What::Added, r"renamed\again.txt")]);
}

#[test]
fn a_watched_folder_can_still_be_renamed_and_deleted() {
    let scratch = Scratch::new("watch-moved");
    let watch = Watcher::below(&folder(&scratch, "project"));
    rename(&scratch, "project", "elsewhere").unwrap();
    // The watch follows the folder it opened, and not another one at the old path.
    folder(&scratch, "project");
    write(&scratch, r"project\stranger.txt");
    write(&scratch, r"elsewhere\own.txt");
    let all = watch.until(&[(What::Added, "own.txt")]);
    let strange = all.iter().any(|(_, path)| path == "stranger.txt");
    assert!(!strange, "{all:?}");
    std::fs::remove_dir_all(scratch.path("elsewhere")).unwrap();
    assert_eq!(watch.end(), Got::Ended);
    // It stays ended, a stop afterwards does nothing, and the name is free.
    watch.stop.stop();
    assert_eq!(watch.next(), Got::Ended);
    folder(&scratch, "elsewhere");
}

#[test]
fn an_ended_watch_has_released_the_folder() {
    let scratch = Scratch::new("watch-ended");
    let path = folder(&scratch, "project");
    let watch = Watcher::below(&path);
    // Deleted by marking an open handle, which leaves the name taken until the last handle to
    // the folder closes: the watch's is one.
    let wide = WideString::path(&path).unwrap();
    let delete_right = 0x0001_0000;
    let handle = native::open_as_itself(&wide, delete_right, native::SHARE_ALL).unwrap();
    let marked = crate::pin::dispose(handle.as_handle());
    assert!(marked);
    drop(handle);
    assert!(std::fs::create_dir(&path).is_err(), "the watch holds it");
    assert_eq!(watch.end(), Got::Ended);
    std::fs::create_dir(&path).expect("a free name while the watch's owner lives");
}

#[test]
fn a_folder_above_a_watched_one_is_renamed_only_after_the_stop() {
    let scratch = Scratch::new("watch-above");
    folder(&scratch, "above");
    let project = folder(&scratch, r"above\project");
    let watch = Watcher::below(&project);
    assert!(rename(&scratch, "above", "renamed").is_err());
    watch.stop.stop();
    assert_eq!(watch.next(), Got::Stopped);
    rename(&scratch, "above", "renamed").expect("a stopped watch has released the folder");
}

#[test]
fn dropping_a_watch_releases_the_folder() {
    let scratch = Scratch::new("watch-drop");
    folder(&scratch, "above");
    let project = folder(&scratch, r"above\project");
    let watch = Watcher::below(&project);
    folder(&scratch, r"above\project\inner");
    watch.until(&[(What::Added, "inner")]);
    assert!(rename(&scratch, "above", "renamed").is_err());
    drop(watch);
    rename(&scratch, "above", "renamed").expect("a dropped watch has released the folder");
}

#[test]
fn a_junction_is_refused() {
    let mut scratch = Scratch::new("watch-link");
    let target = file_identity(&folder(&scratch, "target")).unwrap();
    assert!(scratch.junction("link", "target"), "mklink /J must succeed");
    let link = scratch.path("link");
    let own = file_identity(&link).unwrap();
    // Neither as itself nor as the folder it leads to.
    assert_eq!(refusal(&link, own), Some(WatchRefusal::NotAFolder));
    assert_eq!(refusal(&link, target), Some(WatchRefusal::NotAFolder));
}

/// The folder's identity stays, so the identity alone does not tell.
#[test]
fn a_folder_made_a_junction_in_its_place_is_refused() {
    let mut scratch = Scratch::new("watch-in-place");
    folder(&scratch, "target");
    let path = folder(&scratch, "project");
    let own = file_identity(&path).unwrap();
    assert_eq!(refusal(&path, own), None, "the control: a folder");
    let held = scratch.junction_in_place("project", "target");
    let same = file_identity(&path);
    assert_eq!(same, Some(own), "the control: the same object");
    assert_eq!(refusal(&path, own), Some(WatchRefusal::NotAFolder));
    drop(held);
}

#[test]
fn a_replaced_folder_is_refused() {
    let scratch = Scratch::new("watch-replaced");
    let path = folder(&scratch, "project");
    let first = file_identity(&path).unwrap();
    rename(&scratch, "project", "elsewhere").unwrap();
    folder(&scratch, "project");
    assert_eq!(refusal(&path, first), Some(WatchRefusal::Replaced));
    // The folder itself is found again, whatever number of links was recorded for it.
    let recorded = Identity { links: 7, ..first };
    assert_eq!(refusal(&scratch.path("elsewhere"), recorded), None);
}

/// A folder whose content is kept elsewhere, as a cloud program marks it: it is not listed
/// through its handle, but it is watched, because that opens nothing in it.
#[test]
fn a_folder_kept_elsewhere_is_watched() {
    let scratch = Scratch::new("watch-elsewhere");
    let path = folder(&scratch, "project");
    set_offline(&scratch.plain("project"));
    let identity = file_identity(&path).unwrap();
    let listed = crate::list_folder(&path, identity).err();
    assert_eq!(listed, Some(crate::ListRefusal::Unsupported), "the control");
    let watch = Watcher::below(&path);
    write(&scratch, r"project\file.txt");
    watch.until(&[(What::Added, "file.txt")]);
}

#[test]
fn a_file_or_a_missing_folder_is_refused() {
    let scratch = Scratch::new("watch-file");
    write(&scratch, "file.txt");
    let path = scratch.path("file.txt");
    let file = file_identity(&path).unwrap();
    assert_eq!(refusal(&path, file), Some(WatchRefusal::NotAFolder));
    for missing in ["missing", r"missing\below", r"file.txt\below"] {
        let refused = refusal(&scratch.path(missing), file);
        assert_eq!(refused, Some(WatchRefusal::Unavailable), "{missing}");
    }
}

/// Only a file system that does not know the question cannot report changes. This drive never
/// answers so: the codes stand for the drives that do.
#[test]
fn only_an_unknown_question_is_unsupported() {
    use super::windows::first_request_refused as refused;
    for code in [1, 50, 87, 124] {
        assert_eq!(refused(code), Some(WatchRefusal::Unsupported), "{code}");
    }
    for code in [2, 3, 5, 6, 8, 21, 32] {
        assert_eq!(refused(code), Some(WatchRefusal::Unavailable), "{code}");
    }
    // Cancelled at once, or more changed than the buffer holds: it recorded.
    for code in [995, 1022] {
        assert_eq!(refused(code), None, "{code}");
    }
}

#[test]
fn a_path_with_a_nul_is_refused_before_any_call() {
    let scratch = Scratch::new("watch-nul");
    let path = scratch.folder();
    let identity = file_identity(&path).unwrap();
    // Cut at the NUL, this would be the path of the very folder that is expected.
    let cut = format!("{path}\0below");
    assert_eq!(refusal(&cut, identity), Some(WatchRefusal::Unavailable));
    assert_eq!(refusal(&path, identity), None);
}

/// More changes before the first question than the buffer holds: the answer says that names were
/// lost, a listing then finds every file, and what changes from there on is named.
#[test]
fn an_overflow_reports_that_something_changed() {
    let scratch = Scratch::new("watch-overflow");
    let path = scratch.folder();
    let identity = file_identity(&path).unwrap();
    let opened = open(&path, identity, Reach::Subtree, Duration::ZERO, 256);
    let watch = Watcher::over(opened.expect("a watch"));
    folder(&scratch, "burst");
    let names: Vec<String> = (0..100).map(|n| format!(r"burst\file {n}.txt")).collect();
    names.iter().for_each(|name| write(&scratch, name));
    let known = follow(&scratch, &watch, &names[99]);
    assert_eq!((known.lost, known.changes), (1, 0));
    assert!(names.iter().all(|name| known.names.contains(name)));
    write(&scratch, "after.txt");
    watch.until(&[(What::Added, "after.txt")]);
}

/// The names of 150 new files take 78 KB at least and 236 KB at most: more than a watch of one
/// folder keeps between two questions, and less than one of everything below it does.
#[test]
fn a_subtree_keeps_the_names_of_more_changes_than_a_folder() {
    let scratch = Scratch::new("watch-kept");
    let subtree = Watcher::below(&scratch.folder());
    let single = Watcher::paced(&scratch.folder(), Reach::Folder, Duration::ZERO);
    let names: Vec<String> = (0..150).map(|n| format!("{n:0>255}")).collect();
    names.iter().for_each(|name| write(&scratch, name));
    let added: Vec<_> = names.iter().map(|n| (What::Added, n.as_str())).collect();
    subtree.until(&added);
    assert_eq!(single.next(), Got::Lost);
}

#[test]
fn a_name_that_is_not_text_is_lost_and_not_skipped() {
    let scratch = Scratch::new("watch-surrogate");
    let watch = Watcher::below(&scratch.folder());
    folder_without_text(&scratch.root);
    assert_eq!(watch.next(), Got::Lost);
    write(&scratch, "after.txt");
    watch.until(&[(What::Added, "after.txt")]);
}

/// What a follower knows of a folder: the names reported and, after an answer that says that
/// names were lost, those that a listing finds then.
#[derive(Default)]
struct Known {
    names: HashSet<String>,
    /// How many changes were reported, and how many answers said that names were lost.
    changes: usize,
    lost: usize,
}

/// Follows the scratch folder and its subfolder `burst` until `last` is known.
fn follow(scratch: &Scratch, watch: &Watcher, last: &str) -> Known {
    let mut known = Known::default();
    for _ in 0..ANSWERS {
        match watch.next() {
            Got::Changes(changes) => {
                known.changes += changes.len();
                let added = changes.into_iter().filter(|(what, _)| *what == What::Added);
                known.names.extend(added.map(|(_, path)| path));
            }
            Got::Lost => {
                known.lost += 1;
                // The last file is looked for first: when it is there, so were all the others
                // before their folder is listed.
                for (folder, before) in [(".", ""), ("burst", r"burst\")] {
                    for entry in std::fs::read_dir(scratch.path(folder)).unwrap() {
                        let name = entry.unwrap().file_name().into_string().unwrap();
                        known.names.insert(format!("{before}{name}"));
                    }
                }
            }
            end => panic!("{end:?} before {last}"),
        }
        if known.names.contains(last) {
            return known;
        }
    }
    panic!("{last} never came");
}

/// Writes `count` files into the subfolder `burst` from `writers` threads, and after them
/// `last.txt`, while `watch` is followed; the files that are not known in the end, and what is.
fn burst(scratch: &Scratch, watch: &Watcher, count: usize, writers: usize) -> (Vec<String>, Known) {
    let names: Vec<String> = (0..count).map(|n| format!(r"burst\{n}.o")).collect();
    folder(scratch, "burst");
    let known = thread::scope(|scope| {
        scope.spawn(|| {
            thread::scope(|scope| {
                for part in names.chunks(count.div_ceil(writers)) {
                    scope.spawn(move || part.iter().for_each(|name| write(scratch, name)));
                }
            });
            write(scratch, "last.txt");
        });
        follow(scratch, watch, "last.txt")
    });
    let missing = names.into_iter().filter(|name| !known.names.contains(name));
    (missing.collect(), known)
}

/// While others write, each file is reported, or an answer says that names were lost and a
/// listing made after it finds the file: never neither. With the small buffer names are lost
/// again and again, unless this machine is too slow to write that much during a pause.
#[test]
fn every_file_of_a_burst_is_named_or_found_after_a_loss() {
    for size in [Reach::Subtree.buffer(), 256] {
        let scratch = Scratch::new("watch-burst");
        let path = scratch.folder();
        let identity = file_identity(&path).unwrap();
        let opened = open(&path, identity, Reach::Subtree, PAUSE, size);
        let watch = Watcher::over(opened.expect("a watch"));
        let (missing, _) = burst(&scratch, &watch, 2_000, 2);
        assert!(missing.is_empty(), "{size}: {missing:?}");
        // The opening's cancel is still the only one.
        let [.., cancels] = watch.counted();
        assert_eq!(cancels, 1);
    }
}

#[test]
fn a_request_is_cancelled_only_to_open_or_to_stop() {
    let scratch = Scratch::new("watch-cancel");
    let pause = Duration::from_millis(1);
    let watch = Watcher::paced(&scratch.folder(), Reach::Subtree, pause);
    for round in 0..50 {
        let name = format!("{round}.txt");
        write(&scratch, &name);
        watch.until(&[(What::Added, &name)]);
    }
    // Fifty waits and their pauses cancelled nothing: a cancel is what could lose a change.
    let [requests, _, cancels] = watch.counted();
    assert!(requests > 50, "{requests}");
    assert_eq!(cancels, 1);
}

#[test]
fn nothing_wakes_while_nothing_changes() {
    let scratch = Scratch::new("watch-rest");
    let watch = Watcher::paced(&scratch.folder(), Reach::Subtree, PAUSE);
    // The opening's request, its wait and its cancel.
    assert_eq!(watch.counted(), [1, 1, 1]);
    watch.ask();
    assert!(watch.is_quiet());
    watch.stop.stop();
    assert_eq!(watch.answer(), Got::Stopped);
    // One request and one wait for the whole rest, which nothing but the stop would have ended.
    assert_eq!(watch.counted(), [2, 2, 2]);
    assert_eq!(watch.limit(), u32::MAX, "a wait without a limit");
}

#[test]
fn answers_are_apart_and_a_stop_ends_the_pause() {
    let hour = Duration::from_secs(3_600);
    // Also after an answer without names; and a pause has an end, however long it is given.
    for (pause, limit, named) in [
        (hour, 3_600_000, true),
        (hour, 3_600_000, false),
        (Duration::MAX, u32::MAX - 1, true),
    ] {
        let scratch = Scratch::new("watch-pause");
        folder(&scratch, "above");
        let watch = Watcher::paced(&folder(&scratch, r"above\project"), Reach::Subtree, pause);
        // The first answer comes without a pause, the second not before it is over.
        if named {
            folder(&scratch, r"above\project\first");
            assert!(matches!(watch.next(), Got::Changes(_)));
        } else {
            folder_without_text(&scratch.root.join(r"above\project"));
            assert_eq!(watch.next(), Got::Lost);
        }
        folder(&scratch, r"above\project\second");
        watch.ask();
        assert!(watch.is_quiet());
        watch.stop.stop();
        assert_eq!(watch.answer(), Got::Stopped);
        // The stop ended the pause: no request was issued in it or after it, and the folder is
        // released.
        let [requests, ..] = watch.counted();
        assert_eq!((requests, watch.limit()), (2, limit));
        rename(&scratch, "above", "renamed").expect("a released folder");
    }
}

#[test]
fn a_stop_ends_the_wait_and_a_second_stop_is_harmless() {
    let scratch = Scratch::new("watch-stop");
    let watch = Watcher::below(&scratch.folder());
    watch.ask();
    assert!(watch.is_quiet());
    let stop = &watch.stop;
    thread::scope(|scope| scope.spawn(|| stop.stop()).join().unwrap());
    assert_eq!(watch.answer(), Got::Stopped);
    watch.stop.stop();
    assert_eq!(watch.next(), Got::Stopped);
}

#[test]
fn a_dropped_stop_ends_the_wait() {
    let scratch = Scratch::new("watch-forgotten");
    let path = scratch.folder();
    let identity = file_identity(&path).unwrap();
    let (mut watch, stop) = watch_folder(&path, identity, Reach::Subtree, PAUSE)
        .map_err(|refusal| panic!("{refusal:?}"))
        .unwrap();
    let (answer, answers) = channel::<Got>();
    let waiting = thread::spawn(move || answer.send(watch.wait().into()));
    assert_eq!(answers.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    drop(stop);
    assert_eq!(answers.recv_timeout(BOUND), Ok(Got::Stopped));
    waiting.join().unwrap().unwrap();
}

#[test]
fn a_stop_before_the_first_wait_ends_it() {
    let scratch = Scratch::new("watch-early");
    let watch = Watcher::below(&scratch.folder());
    watch.stop.stop();
    assert_eq!(watch.next(), Got::Stopped);
}

#[test]
fn a_stop_wins_over_a_waiting_change() {
    let scratch = Scratch::new("watch-wins");
    let watch = Watcher::below(&scratch.folder());
    write(&scratch, "file.txt");
    watch.stop.stop();
    assert_eq!(watch.next(), Got::Stopped);
}

#[test]
#[ignore = "a measurement: writes 20,000 files and prints numbers"]
fn measure_a_burst() {
    for writers in [1, 8] {
        let scratch = Scratch::new("watch-measure");
        let mut watch = Watcher::paced(&scratch.folder(), Reach::Subtree, PAUSE);
        let started = std::time::Instant::now();
        let (missing, known) = burst(&scratch, &watch, 10_000, writers);
        let elapsed = started.elapsed().as_millis();
        let [requests, wakes, _] = watch.counted();
        let processor = watch.close().map(|us| us / 1_000);
        println!(
            "10000 files, {writers} writers, {elapsed} ms: {} changes and {} losses in {requests} \
             requests, {wakes} wake-ups, {processor:?} ms of processor time",
            known.changes, known.lost,
        );
        assert!(missing.is_empty(), "{} files are not known", missing.len());
    }
}
