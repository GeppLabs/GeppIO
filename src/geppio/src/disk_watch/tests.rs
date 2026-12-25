use std::pin::Pin;
use std::task::{Context, Waker};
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

const ROOT: NodeId = NodeId(1);
const SRC: NodeId = NodeId(2);
const UI: NodeId = NodeId(5);

/// The project's folder, `src` and `src\ui`, whose entries show.
pub(super) fn folders() -> HashMap<NodeId, String> {
    let shown = [(ROOT, ""), (SRC, "src"), (UI, r"src\ui")];
    shown.map(|(id, path)| (id, path.to_owned())).into()
}

fn names(said: &[(&str, bool)]) -> Names {
    let mut names = Names::default();
    for (name, there) in said {
        names.hear(name, *there);
    }
    names
}

/// What is heard of the folders that show, from `changes`.
fn told(changes: &[(What, &str)]) -> HashMap<NodeId, Names> {
    let watching = unopened(&[]);
    watching.show(&folders());
    watching.hears(changes);
    watching.take_changed()
}

/// An entry that came or went is told of its own folder, with its name. What happens in a folder
/// that does not show, in `.git`, or inside a file is told of none.
#[test]
fn only_the_entries_of_a_folder_that_shows_matter() {
    for (path, folder, name) in [
        ("notes.txt", ROOT, "notes.txt"),
        ("src", ROOT, "src"),
        (r"src\ui", SRC, "ui"),
        (r"src\ui\main.rs", UI, "main.rs"),
        (r"SRC\UI\Main.RS", UI, "Main.RS"),
        (r"src\.gitignore", SRC, ".gitignore"),
    ] {
        for (what, there) in [
            (What::Added, true),
            (What::RenamedTo, true),
            (What::Removed, false),
            (What::RenamedFrom, false),
        ] {
            let expected = HashMap::from([(folder, names(&[(name, there)]))]);
            assert_eq!(told(&[(what, path)]), expected, "{what:?} {path}");
        }
        assert_eq!(told(&[(What::Modified, path)]), HashMap::new(), "{path}");
    }
    for path in [
        r"target\debug\main.o",
        r"src\ux\main.rs",
        r"src\ui\deep\x.rs",
        ".git",
        r".git\index.lock",
        r"src\.GIT",
        r"src\.git\HEAD",
    ] {
        assert_eq!(told(&[(What::Added, path)]), HashMap::new(), "{path}");
    }
}

/// The names of one folder are gathered, each with the last thing said of it, until there are too
/// many.
#[test]
fn the_names_of_a_folder_are_gathered() {
    let heard = told(&[
        (What::Added, r"src\a.tmp"),
        (What::RenamedFrom, r"src\a.tmp"),
        (What::RenamedTo, r"src\a.rs"),
        (What::Added, r"other\b.rs"),
        (What::Removed, r"src\c.rs"),
    ]);
    let all = names(&[("a.tmp", false), ("a.rs", true), ("c.rs", false)]);
    assert_eq!(heard, HashMap::from([(SRC, all)]));
    let burst: Vec<String> = (0..1_000).map(|n| format!(r"src\ui\{n}.o")).collect();
    let burst: Vec<_> = burst.iter().map(|path| (What::Added, &**path)).collect();
    let mut many = names(&[]);
    (0..1_000).for_each(|n| many.hear(&format!("{n}.o"), true));
    assert_eq!(told(&burst), HashMap::from([(UI, many)]));
}

/// A folder reported by its short name is told to every one that it can be, without the name of
/// the entry, which may be another folder's.
#[test]
fn a_folder_by_its_short_name_is_told_without_the_entry_s_name() {
    for (path, folder) in [
        (r"SRC~1\x.rs", SRC),
        // A folded folder's own name.
        (r"gen~1\x.rs", SRC),
        (r"src\UI~1\x.rs", UI),
        (r"SRC~1\ui\x.rs", UI),
    ] {
        let expected = HashMap::from([(folder, names(&[]))]);
        assert_eq!(told(&[(What::Added, path)]), expected, "{path}");
    }
    let both = [(What::Added, r"src\a.rs"), (What::Added, r"SRC~1\b.rs")];
    let expected = HashMap::from([(SRC, names(&[("a.rs", true)]))]);
    assert_eq!(told(&both), expected);
}

/// The folders are named when the watch opens, when its answer was lost and when it ends, and the
/// documents with them. A folder shown after it opened is to be looked at by whoever shows it.
#[test]
fn every_folder_that_shows_is_named_when_the_names_are_not_known() {
    let watching = unopened(&files());
    assert!(!watching.show(&folders()), "it opens");
    assert_eq!(watching.take_changed(), HashMap::new());
    let all = || {
        folders()
            .into_keys()
            .map(|id| (id, Names::default()))
            .collect()
    };
    watching.opens();
    assert_eq!(watching.take_changed(), all());
    assert_eq!(watching.take_changed(), HashMap::new(), "taken");
    assert!(watching.show(&folders()));
    watching.take();
    watching.loses();
    assert_eq!(watching.take_changed(), all());
    assert_eq!(watching.take(), BTreeSet::from([MAIN, NOTES]));
    assert!(!watching.is_over(), "it goes on");
    watching.hears(&[(What::Added, r"src\x.rs")]);
    watching.ends();
    let mut ended: HashMap<NodeId, Names> = all();
    ended.insert(SRC, names(&[("x.rs", true)]));
    assert_eq!(watching.take_changed(), ended);
}

/// The interface is woken for a folder or a document that does not wait to be taken yet, however
/// much is heard of the ones that do.
#[test]
fn what_waits_to_be_taken_wakes_nobody_again() {
    let watching = unopened(&files());
    let woken = || woken(&watching);
    watching.show(&folders());
    assert!(!woken());
    watching.opens();
    assert!(woken(), "each is to be looked at");
    watching.hears(&[(What::Added, r"src\x.rs"), (What::Modified, "notes.txt")]);
    assert!(!woken(), "they wait already");
    watching.take();
    watching.take_changed();
    for n in 0..3 {
        watching.hears(&[(What::Added, &format!(r"src\{n}.rs"))]);
        assert_eq!(woken(), n == 0, "{n}");
    }
    watching.hears(&[(What::Added, r"src\ui\x.rs")]);
    assert!(woken(), "another folder");
    watching.hears(&[(What::Modified, "notes.txt")]);
    assert!(woken(), "a document");
    let all = [("0.rs", true), ("1.rs", true), ("2.rs", true)];
    let heard = watching.take_changed();
    assert_eq!(heard[&SRC], names(&all), "nothing of it is lost");
}

/// Whether the interface was woken since the last call.
pub(super) fn woken(watching: &Watching) -> bool {
    let mut wait = watching.shared.signal.wait();
    let asked = &mut Context::from_waker(Waker::noop());
    Pin::new(&mut wait).poll(asked).is_ready()
}

/// A folder that nobody opens, for the rules that need no system.
pub(super) fn unopened(files: &[File]) -> Watching {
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

/// A folder that cannot be followed, here one that is not there: the watch is over, and names
/// nothing, since nothing is known to have changed. Who waits for it to open is told.
#[test]
fn a_refused_watch_is_over_and_names_nothing() {
    let refused = unopened(&files());
    assert!(refused.is_opening());
    refused.run();
    let start = Instant::now();
    while !woken(&refused) {
        assert!(start.elapsed() < BOUND, "nobody is told");
        std::thread::yield_now();
    }
    assert!(refused.is_over() && !refused.is_opening());
    assert_eq!(refused.take(), BTreeSet::new());
    assert_eq!(refused.told(), Told::Nothing);
}

/// The watches of real folders, each on its thread.
#[cfg(windows)]
pub(super) mod real {
    use std::path::Path;
    use std::sync::Weak;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;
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
    pub(in crate::disk_watch) struct Followed {
        pub(in crate::disk_watch) watching: Watching,
        signal: Arc<Signal>,
        woken: Arc<Woken>,
        project: Profile,
    }

    impl Followed {
        /// Follows the folder, and takes what its start names.
        pub(in crate::disk_watch) fn new() -> Self {
            let project = Profile::create();
            let ui = project.0.join("src").join("ui");
            std::fs::create_dir_all(&ui).expect("a folder of the test");
            std::fs::write(ui.join("main.rs"), "fn main() {}\n").expect("a file of the test");
            std::fs::write(project.0.join("notes.txt"), "alpha\n").expect("another one");
            let path = project.0.to_str().map(str::to_owned);
            let path = path.expect("a Unicode folder");
            let signal = Arc::new(Signal::default());
            let woken = Arc::new(Woken {
                times: AtomicUsize::new(0),
                thread: std::thread::current(),
            });
            let watching = Watching::real(&path, &files(), signal.clone());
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

        pub(in crate::disk_watch) fn folder(&self) -> &Path {
            &self.project.0
        }

        /// How often the interface was woken.
        pub(in crate::disk_watch) fn times(&self) -> usize {
            self.woken.times.load(Ordering::SeqCst)
        }

        /// Whether the interface has nothing to take; it is woken by the next thing.
        pub(in crate::disk_watch) fn is_quiet(&self) -> bool {
            let waker = Waker::from(self.woken.clone());
            let mut wait = self.signal.wait();
            Pin::new(&mut wait)
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        }

        /// Waits until the interface is woken, and takes what is there.
        pub(in crate::disk_watch) fn heard(&self) -> BTreeSet<DocumentId> {
            let start = Instant::now();
            while self.is_quiet() {
                assert!(start.elapsed() < BOUND, "nothing was heard");
                std::thread::park_timeout(BOUND);
            }
            self.watching.take()
        }

        /// Lets go of the folder and waits until its thread ended.
        pub(in crate::disk_watch) fn ends(self) {
            let Self {
                watching, project, ..
            } = self;
            watching.lets_go();
            drop(project);
        }
    }

    pub(in crate::disk_watch) fn write(path: &Path, text: &str) {
        std::fs::write(path, text).expect("a file of another program");
    }

    /// A program writes a thousand files in the project, some of them beside an open file, and
    /// then the other open file. Only the last write wakes the interface.
    #[test]
    fn changes_elsewhere_in_the_project_wake_nothing() {
        let followed = Followed::new();
        assert!(followed.is_quiet());
        let before = followed.times();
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
        assert_eq!(followed.times(), before + 1);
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

    /// The entries of the folders that show, and no other ones: a build that fills a folded folder
    /// and commits, and writes inside the files that show, wakes nothing.
    #[test]
    fn a_change_in_a_folder_that_does_not_show_wakes_nothing() {
        let followed = Followed::new();
        let (out, git) = (
            followed.folder().join("out"),
            followed.folder().join(".git"),
        );
        std::fs::create_dir(&out).expect("a folder of another program");
        std::fs::create_dir(&git).expect("another one");
        followed.watching.show(&folders());
        // What was made until now is heard, or not, by the time this is.
        let deep = followed.folder().join("src").join("ui");
        let fence = |name: &str| {
            write(&deep.join(name), "");
            let mut heard = HashMap::new();
            while !heard.contains_key(&UI) {
                assert!(followed.heard().is_empty(), "no open file changed");
                heard.extend(followed.watching.take_changed());
            }
            heard
        };
        fence("first.txt");
        assert!(followed.is_quiet());
        let before = followed.times();
        for n in 0..1_000 {
            write(&out.join(format!("{n}.o")), "object");
            if n % 10 == 0 {
                write(&git.join(format!("{n}.lock")), "lock");
                write(&deep.join("first.txt"), &"text ".repeat(n));
            }
        }
        assert!(followed.is_quiet(), "nothing of it matters");
        let heard = fence("last.txt");
        assert_eq!(heard, HashMap::from([(UI, names(&[("last.txt", true)]))]));
        assert_eq!(followed.times(), before + 1);
        followed.ends();
    }

    /// What the system says of an entry that is made, moved to another folder, renamed, replaced and
    /// removed is told of the folders it was and is in.
    #[test]
    fn what_is_done_to_an_entry_is_told_of_its_folders() {
        let followed = Followed::new();
        followed.watching.show(&folders());
        let (root, src) = (followed.folder().to_owned(), followed.folder().join("src"));
        // Waits until all that was told since the last call is `expected`.
        let told = |expected: &[(NodeId, &[(&str, bool)])]| {
            let expected = expected.iter().map(|(folder, said)| (*folder, names(said)));
            let expected: HashMap<NodeId, Names> = expected.collect();
            let start = Instant::now();
            let mut all: HashMap<NodeId, Names> = HashMap::new();
            // The answers may split what one thing did.
            while all != expected {
                assert!(start.elapsed() < BOUND, "{all:?}, not {expected:?}");
                followed.heard();
                for (id, names) in followed.watching.take_changed() {
                    all.entry(id).or_default().extend(names);
                }
            }
        };
        write(&root.join("a.txt"), "alpha");
        told(&[(ROOT, &[("a.txt", true)])]);
        std::fs::rename(root.join("a.txt"), src.join("a.txt")).expect("moved");
        told(&[(ROOT, &[("a.txt", false)]), (SRC, &[("a.txt", true)])]);
        std::fs::rename(src.join("a.txt"), src.join("b.txt")).expect("renamed");
        told(&[(SRC, &[("a.txt", false), ("b.txt", true)])]);
        write(&src.join("c.txt"), "another");
        told(&[(SRC, &[("c.txt", true)])]);
        std::fs::rename(src.join("c.txt"), src.join("b.txt")).expect("moved over it");
        told(&[(SRC, &[("b.txt", true), ("c.txt", false)])]);
        std::fs::create_dir(src.join("lib")).expect("a folder");
        told(&[(SRC, &[("lib", true)])]);
        std::fs::remove_file(src.join("b.txt")).expect("removed");
        told(&[(SRC, &[("b.txt", false)])]);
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
    pub(in crate::disk_watch) fn ends(state: &Weak<Shared>) {
        let start = Instant::now();
        while state.upgrade().is_some() {
            assert!(start.elapsed() < BOUND, "the thread still runs");
            std::thread::yield_now();
        }
    }
}
