use std::time::Instant;

use super::*;

/// The longest a test waits for another thread. Only a system that never answers reaches it:
/// then the test fails. No result depends on its length.
const BOUND: Duration = Duration::from_secs(60);

const MAIN: DocumentId = DocumentId(1);
const NOTES: DocumentId = DocumentId(2);

/// `src\ui\main.rs` and `notes.txt` of a project.
fn files() -> Vec<File> {
    vec![
        (MAIN, r"src\ui\main.rs".to_owned()),
        (NOTES, "notes.txt".to_owned()),
    ]
}

/// The documents that a change of `what` at `path` concerns, with [`files`] open.
fn named(what: What, path: &str) -> Vec<DocumentId> {
    concerned(&Change { what, path }, &places(&files())).collect()
}

/// Of every kind of change, the ones that matter to an open file, and what does not.
#[test]
fn only_an_open_file_and_the_folders_above_it_matter() {
    let all = [
        What::Added,
        What::Removed,
        What::Modified,
        What::RenamedFrom,
        What::RenamedTo,
    ];
    let long = format!(r"src\{}", "x".repeat(200));
    for what in all {
        for (path, documents) in [
            (r"src\ui\main.rs", vec![MAIN]),
            (r"SRC\UI\Main.RS", vec![MAIN]),
            ("notes.txt", vec![NOTES]),
            (r"src\ui\main.r", vec![]),
            (r"src\ui\main.rs2", vec![]),
            (r"src\ui\other.r", vec![]),
            (r"src\ui\main.rs\x", vec![]),
            ("main.rs", vec![]),
            (r"src\notes.txt", vec![]),
            ("target", vec![]),
            (long.as_str(), vec![]),
        ] {
            assert_eq!(named(what, path), documents, "{what:?} {path}");
        }
        // A folder above a file: what was done to the folder matters, a change inside it is
        // another file's.
        for path in ["src", r"src\ui", r"Src\UI"] {
            let documents: &[DocumentId] = if what == What::Modified { &[] } else { &[MAIN] };
            assert_eq!(named(what, path), documents, "{what:?} {path}");
        }
    }
}

/// A reported short name can be any name in its place, and only there.
#[test]
fn a_short_name_can_be_an_open_file() {
    for (path, documents) in [
        // `notes.txt`, or the folder `src` above the other file.
        ("NOTES~1.TXT", vec![MAIN, NOTES]),
        (r"src\ui\MAIN~1.RS", vec![MAIN]),
        (r"SRC~1\ui\main.rs", vec![MAIN]),
        (r"SRC~1\ui", vec![MAIN]),
        (r"SRC~1\other\main.rs", vec![]),
        (r"lib\MAIN~1.RS", vec![]),
        (r"src\ui\~MAIN.RS", vec![]),
        (r"src\ui\a-longer-name~1.rs", vec![]),
    ] {
        assert_eq!(named(What::Removed, path), documents, "{path}");
    }
}

/// A folder that nobody opens, for the rules that need no system.
fn unopened(files: &[File]) -> Watching {
    let identity = Identity {
        volume_serial: 1,
        file_index: 2,
        creation_time: 3,
        links: 1,
    };
    let folder = Folder {
        path: r"C:\project".to_owned(),
        identity,
        reach: Reach::Subtree,
    };
    Watching::new(folder, files, Arc::default())
}

/// A file opened while the folder is followed is to be looked at: it may have changed after it
/// was read and before its name was known here. Before that, every document is named once the
/// watch is open.
#[test]
fn a_file_named_later_is_looked_at() {
    let [main, notes] = <[File; 2]>::try_from(files()).expect("two files");
    let watching = unopened(std::slice::from_ref(&main));
    assert!(watching.follow(files()).is_empty(), "it opens");
    assert_eq!(watching.take(), BTreeSet::new());
    watching.opens();
    assert_eq!(watching.take(), BTreeSet::from([MAIN, NOTES]));
    assert_eq!(watching.take(), BTreeSet::new(), "taken");
    assert!(watching.follow(vec![notes.clone()]).is_empty());
    watching.hears(&[(What::Modified, &main.1)]);
    assert_eq!(watching.take(), BTreeSet::new(), "closed");
    // Opened again, and the other one renamed.
    let moved = (NOTES, "renamed.txt".to_owned());
    assert_eq!(watching.follow(vec![main, moved]), [MAIN, NOTES]);
    watching.hears(&[(What::Removed, &notes.1)]);
    assert_eq!(watching.take(), BTreeSet::new(), "its old name");
}

/// A watch that ends says so, and names every document: from then on nothing is heard.
#[test]
fn the_end_of_a_watch_names_every_document() {
    let watching = unopened(&files());
    assert!(!watching.is_over());
    watching.opens();
    watching.take();
    watching.ends();
    assert!(watching.is_over());
    assert_eq!(watching.take(), BTreeSet::from([MAIN, NOTES]));
}

/// Nobody wants the folder any more while it is being opened: the thread is told so, and does
/// not follow it.
#[test]
fn a_watch_dropped_while_it_opens_is_not_followed() {
    let watching = unopened(&files());
    let shared = watching.shared.clone();
    drop(watching);
    assert!(!shared.opened(None));
    assert_eq!(shared.lock().heard, BTreeSet::new());
}

/// A folder that cannot be followed, here one that is not there: the watch is over, and no
/// document is named, since nothing is known to have changed.
#[test]
fn a_refused_watch_is_over_and_names_nothing() {
    let refused = unopened(&files());
    refused.run();
    let start = Instant::now();
    while !refused.is_over() {
        assert!(start.elapsed() < BOUND, "it is followed");
        std::thread::yield_now();
    }
    assert_eq!(refused.take(), BTreeSet::new());
}

/// The watches of real folders, each on its thread.
#[cfg(windows)]
mod real {
    use std::path::Path;
    use std::pin::Pin;
    use std::sync::Weak;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Wake, Waker};
    use std::thread::Thread;

    use super::*;
    use crate::testkit::Profile;

    /// The interface's task, which counts how often it is woken.
    struct Woken {
        times: AtomicUsize,
        thread: Thread,
    }

    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.times.fetch_add(1, Ordering::SeqCst);
            self.thread.unpark();
        }
    }

    /// A project folder with `src\ui\main.rs` and `notes.txt`, followed for both.
    struct Followed {
        watching: Watching,
        signal: Arc<Signal>,
        woken: Arc<Woken>,
        project: Profile,
    }

    impl Followed {
        /// Follows the folder, and takes what its start names.
        fn new() -> Self {
            let project = Profile::create();
            let ui = project.0.join("src").join("ui");
            std::fs::create_dir_all(&ui).expect("a folder of the test");
            std::fs::write(ui.join("main.rs"), "fn main() {}\n").expect("a file of the test");
            std::fs::write(project.0.join("notes.txt"), "alpha\n").expect("another one");
            let path = project.0.to_str().map(str::to_owned);
            let path = path.expect("a Unicode folder");
            let identity = geppio_platform::file_identity(&path).expect("the folder");
            let folder = Folder {
                path,
                identity,
                reach: Reach::Subtree,
            };
            let signal = Arc::new(Signal::default());
            let woken = Arc::new(Woken {
                times: AtomicUsize::new(0),
                thread: std::thread::current(),
            });
            let watching = Watching::new(folder, &files(), signal.clone());
            watching.run();
            let followed = Self {
                watching,
                signal,
                woken,
                project,
            };
            // It is open.
            assert_eq!(followed.heard(), BTreeSet::from([MAIN, NOTES]));
            followed
        }

        fn folder(&self) -> &Path {
            &self.project.0
        }

        /// Whether the interface has nothing to take; it is woken by the next thing.
        fn is_quiet(&self) -> bool {
            let waker = Waker::from(self.woken.clone());
            let mut wait = self.signal.wait();
            Pin::new(&mut wait)
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        }

        /// Waits until the interface is woken, and takes what is there.
        fn heard(&self) -> BTreeSet<DocumentId> {
            let start = Instant::now();
            while self.is_quiet() {
                assert!(start.elapsed() < BOUND, "nothing was heard");
                std::thread::park_timeout(BOUND);
            }
            self.watching.take()
        }

        /// Lets go of the folder and waits until its thread ended.
        fn ends(self) {
            let thread = Arc::downgrade(&self.watching.shared);
            let Self {
                watching, project, ..
            } = self;
            drop(watching);
            ends(&thread);
            drop(project);
        }
    }

    fn write(path: &Path, text: &str) {
        std::fs::write(path, text).expect("a file of another program");
    }

    /// A program writes a thousand files in the project, some of them beside an open file, and
    /// then the other open file. Only the last write wakes the interface.
    #[test]
    fn changes_elsewhere_in_the_project_wake_nothing() {
        let followed = Followed::new();
        let woken = || followed.woken.times.load(Ordering::SeqCst);
        assert!(followed.is_quiet());
        let before = woken();
        let out = followed.folder().join("out");
        std::fs::create_dir(&out).expect("a folder of another program");
        let ui = followed.folder().join("src").join("ui");
        for n in 0..1_000 {
            write(&out.join(format!("{n}.o")), "object");
            if n % 10 == 0 {
                write(&ui.join(format!("{n}.tmp")), "beside");
            }
        }
        assert!(followed.is_quiet(), "nothing of it matters");
        // The answers come in order: once this one is heard, all of the above was filtered.
        write(&followed.folder().join("notes.txt"), "beta\n");
        assert_eq!(followed.heard(), BTreeSet::from([NOTES]));
        assert_eq!(woken(), before + 1);
        followed.ends();
    }

    /// While its files are open, a folder of the project is renamed as before, and the file
    /// below it is named.
    #[test]
    fn renaming_a_folder_above_an_open_file_still_works() {
        let followed = Followed::new();
        let (from, to) = (followed.folder().join("src"), followed.folder().join("lib"));
        std::fs::rename(&from, &to).expect("the system lets the folder be renamed");
        assert_eq!(followed.heard(), BTreeSet::from([MAIN]));
        std::fs::rename(&to, &from).expect("and renamed back");
        assert_eq!(followed.heard(), BTreeSet::from([MAIN]));
        followed.ends();
    }

    /// A program that writes another file and moves it over an open one.
    #[test]
    fn a_file_moved_over_an_open_one_is_heard() {
        let followed = Followed::new();
        let incoming = followed.folder().join("notes.incoming");
        write(&incoming, "beta\n");
        std::fs::rename(&incoming, followed.folder().join("notes.txt")).expect("moved over");
        assert_eq!(followed.heard(), BTreeSet::from([NOTES]));
        followed.ends();
    }

    /// The folder itself deleted: the watch is over, every document is named, and no thread is
    /// left.
    #[test]
    fn a_deleted_folder_ends_its_watch() {
        let followed = Followed::new();
        std::fs::remove_dir_all(followed.folder()).expect("the folder of the test");
        let mut heard = BTreeSet::new();
        while !followed.watching.is_over() {
            heard.extend(followed.heard());
        }
        heard.extend(followed.watching.take());
        assert_eq!(heard, BTreeSet::from([MAIN, NOTES]));
        followed.ends();
    }

    /// Dropped, the watch ends its thread and lets go of the folder.
    #[test]
    fn a_watch_nobody_wants_ends_its_thread() {
        Followed::new().ends();
    }

    /// Waits until the thread that shares `state` ended.
    fn ends(state: &Weak<Shared>) {
        let start = Instant::now();
        while state.upgrade().is_some() {
            assert!(start.elapsed() < BOUND, "the thread still runs");
            std::thread::yield_now();
        }
    }
}
