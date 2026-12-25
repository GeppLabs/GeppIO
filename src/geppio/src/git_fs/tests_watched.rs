//! What the watch of the project's folder tells for Git ([`crate::disk_watch`]), beside what a
//! status then says, on a real repository where a real Git works as another program does.
use std::collections::HashMap;

use geppio_core::explorer::Names;
use geppio_core::git::config::RefStorage;
use geppio_core::git::left_out::LeftOut;

use super::base::STEERING;
use super::private::{ALTERNATES, ELSEWHERE, REPLACES};
use super::tests::{Fixture, snapshot_of, status_of};
use super::tests_tracked::submodule;
use super::*;
use crate::disk_watch::{Told, Watching};

/// The longest a test waits for the watch's thread. Only a system that never answers reaches it.
const BOUND: Duration = Duration::from_secs(60);

/// A folder in the one that Git ignores; the tree shows it.
const FENCES: NodeId = NodeId(1);

/// Whatever a status reads of the metadata, or refuses the project for, counts for the watch. A
/// name that comes into one of these lists and not into the rule's fails here.
#[test]
fn all_that_steers_a_status_counts() {
    let nothing = LeftOut::default();
    let lists = STEERING.iter().chain(&ELSEWHERE).chain(&REPLACES);
    for name in lists.chain(&ALTERNATES).chain(&REFERENCES) {
        let path = format!(r".git\{}", name.replace('/', r"\"));
        assert!(nothing.tells(&path, false), "{name}");
    }
}

/// `repo-teste` with `target` ignored, followed on the watch's thread, and what its last status
/// said.
struct Followed {
    fixture: Fixture,
    watching: Watching,
    store: GitStore,
    root: Root,
    said: GitStatus,
    fences: usize,
}

/// What was told, and whether a status says something else.
type Heard = (Told, bool);
const NOTHING: Heard = (Told::Nothing, false);
const TOLD: Heard = (Told::Something, true);
/// The status that follows finds the same.
const IN_VAIN: Heard = (Told::Something, false);

impl Followed {
    fn new(tag: &str, format: ObjectFormat, storage: RefStorage) -> Option<Self> {
        let fixture = Fixture::new(tag)?;
        fixture.repo_teste_with(format, storage);
        fixture.write(".gitignore", "target/\n");
        fixture.git(&["add", ".gitignore"], b"");
        fixture.git(&["commit", "-m", "Rules"], b"");
        fixture.write("target/fences/first", "");
        let watching = Watching::real(&fixture.repo, &[], Arc::default());
        let start = Instant::now();
        while watching.is_opening() {
            assert!(start.elapsed() < BOUND, "the folder is not opened");
            std::thread::yield_now();
        }
        watching.show(&HashMap::from([(FENCES, r"target\fences".to_owned())]));
        let mut store = GitStore::new();
        let root = fixture.root();
        let said = status_of(&mut store, &root);
        watching.leave_out(store.left_out());
        let mut followed = Self {
            fixture,
            watching,
            store,
            root,
            said,
            fences: 0,
        };
        followed.reached();
        Some(followed)
    }

    /// Waits until the thread heard all that was done until now: the answers come in order, and an
    /// entry that comes in the folder that the tree shows is told of it.
    fn reached(&mut self) {
        self.fences += 1;
        let name = format!("fence-{}", self.fences);
        self.fixture.write(&format!("target/fences/{name}"), "");
        let mut fence = Names::default();
        fence.hear(&name, true);
        let start = Instant::now();
        while self.watching.take_changed().remove(&FENCES).as_ref() != Some(&fence) {
            assert!(start.elapsed() < BOUND, "the thread heard nothing");
            std::thread::yield_now();
        }
    }

    /// Another program does `act`. The status itself is told of nothing, or it would ask for the
    /// next one.
    fn after(&mut self, act: impl FnOnce(&Fixture)) -> Heard {
        self.watching.status_begins();
        act(&self.fixture);
        self.reached();
        let told = self.watching.told();
        self.watching.status_begins();
        let said = status_of(&mut self.store, &self.root);
        self.watching.leave_out(self.store.left_out());
        self.reached();
        assert_eq!(self.watching.told(), Told::Nothing, "the status wrote here");
        let other = said != self.said;
        self.said = said;
        (told, other)
    }

    /// [`Self::after`] a command of Git.
    fn git(&mut self, args: &[&str]) -> Heard {
        self.after(|fixture| drop(fixture.git(args, b"")))
    }

    fn ends(self) {
        self.watching.lets_go();
    }
}

/// All that a status tells of what another program does is heard, and what no status tells is not,
/// but for what its name does not say.
#[test]
fn what_another_program_does_is_told_when_a_status_says_it() {
    another_program("watched", ObjectFormat::Sha1, RefStorage::Files);
}

/// The same with Git 3.0's defaults.
#[test]
fn what_another_program_does_with_reference_tables_is_told_too() {
    another_program("tables", ObjectFormat::Sha256, RefStorage::Reftable);
}

fn another_program(tag: &str, format: ObjectFormat, storage: RefStorage) {
    let reference = match storage {
        RefStorage::Files => "refs/heads/topic",
        RefStorage::Reftable => "reftable/tables.list",
    };
    let Some(mut followed) = Followed::new(tag, format, storage) else {
        return;
    };
    assert_eq!(followed.after(|_| {}), NOTHING, "nothing");
    let edit = |text: &'static str| move |fixture: &Fixture| fixture.write("outside.txt", text);
    assert_eq!(followed.after(edit("one\n")), TOLD, "a file");
    let build = |fixture: &Fixture| {
        for n in 0..200 {
            fixture.write(&format!("target/debug/{n}.o"), "object");
        }
    };
    assert_eq!(followed.after(build), NOTHING, "a build");
    assert_eq!(followed.git(&["add", "outside.txt"]), TOLD, "a stage");
    assert_eq!(followed.git(&["commit", "-m", "Outside"]), TOLD, "a commit");
    assert_eq!(followed.git(&["switch", "-c", "topic"]), TOLD, "a branch");
    let empty = ["commit", "--allow-empty", "-m", "Empty"];
    assert_eq!(followed.git(&empty), IN_VAIN, "a commit without a file");
    let object = |fixture: &Fixture| {
        fixture.git(&["hash-object", "-w", "--stdin"], b"an object alone\n");
    };
    assert_eq!(followed.after(object), NOTHING, "an object");
    let locks = |fixture: &Fixture| {
        for name in ["index", "HEAD", reference, "packed-refs"] {
            let lock = join(&fixture.repo, &format!(".git/{name}.lock"));
            std::fs::write(&lock, "").expect("another program's lock");
            std::fs::remove_file(&lock).expect("it lets go");
        }
    };
    assert_eq!(followed.after(locks), NOTHING, "locks");
    assert_eq!(followed.after(edit("two\n")), TOLD, "an edit");
    assert_eq!(followed.git(&["stash"]), TOLD, "a stash");
    assert_eq!(followed.git(&["stash", "pop"]), TOLD, "the stash again");
    assert_eq!(followed.git(&["reset", "--hard"]), TOLD, "a reset");
    assert_eq!(followed.git(&["switch", "main"]), TOLD, "the other branch");
    let merge = ["merge", "--ff-only", "topic"];
    assert_eq!(followed.git(&merge), IN_VAIN, "a merge without a file");
    let (_, other) = followed.git(&["pack-refs", "--all"]);
    assert!(!other, "references");
    let messages = |fixture: &Fixture| {
        fixture.write(".git/COMMIT_EDITMSG", "Not committed\n");
        fixture.write(".git/logs/other", "a log\n");
    };
    assert_eq!(followed.after(messages), NOTHING, "a message and a log");
    let rules = |fixture: &Fixture| fixture.write(".gitignore", "target/\nout/\n");
    assert_eq!(followed.after(rules), (Told::Rules, true), "other rules");
    followed.ends();
}

/// A status brings the folders that Git ignores with it: one more, and one less.
#[test]
fn the_ignored_folders_are_the_last_status_s() {
    let (format, storage) = (ObjectFormat::Sha1, RefStorage::Files);
    let Some(mut followed) = Followed::new("ignored", format, storage) else {
        return;
    };
    let first = followed.store.left_out();
    assert_eq!(*first, LeftOut::of(["target"]));
    followed.after(|fixture| fixture.write("outside.txt", "text\n"));
    assert!(
        Arc::ptr_eq(&first, &followed.store.left_out()),
        "the same set stays"
    );
    // A folder in another one comes under the rules.
    followed.after(|fixture| {
        fixture.write("src/out/x.o", "object");
        fixture.write(".gitignore", "target/\nout/\n");
    });
    let both = LeftOut::of(["target", "src/out"]);
    assert_eq!(*followed.store.left_out(), both);
    assert_eq!(
        followed.after(|fixture| fixture.write("src/out/y.o", "")),
        NOTHING
    );
    // It is ignored no more: what happens there counts from then on.
    followed.after(|fixture| fixture.write(".gitignore", "target/\n"));
    assert_eq!(*followed.store.left_out(), LeftOut::of(["target"]));
    let (told, _) = followed.after(|fixture| fixture.write("src/out/z.o", ""));
    assert_eq!(told, Told::Something);
    // Another project may have a folder of the same name.
    drop(followed.store.revoke());
    assert_eq!(*followed.store.left_out(), LeftOut::default());
    followed.ends();
}

/// A folder where Git follows a file is not ignored, whatever the rules say of it; the ones beside
/// that file are.
#[test]
fn a_folder_with_a_tracked_file_is_not_ignored() {
    let (format, storage) = (ObjectFormat::Sha1, RefStorage::Files);
    let Some(mut followed) = Followed::new("tracked", format, storage) else {
        return;
    };
    assert!(followed.store.left_out().ignores("target"), "the control");
    followed.after(|fixture| {
        fixture.write("target/kept/a.txt", "um\n");
        fixture.git(&["add", "-f", "target/kept/a.txt"], b"");
    });
    let left_out = followed.store.left_out();
    let ignored = ["target", "target/kept", "target/fences"].map(|name| left_out.ignores(name));
    assert_eq!(ignored, [false, false, true]);
    followed.ends();
}

/// A status looks at nothing in a submodule's folder, so what happens there is not told; the folder
/// itself is.
#[test]
fn what_happens_in_a_submodule_is_not_told() {
    let (format, storage) = (ObjectFormat::Sha1, RefStorage::Files);
    let Some(mut followed) = Followed::new("module", format, storage) else {
        return;
    };
    followed.after(|fixture| {
        submodule(fixture, "modulo");
        fixture.write("modulo/a.txt", "um\n");
    });
    // The person works there, so the search does not leave it for the end.
    let left_out = followed.store.left_out();
    assert!(left_out.ignores("target") && !left_out.ignores("modulo"));
    for (file, text) in [("modulo/a.txt", "dois\n"), ("modulo/dentro/b.txt", "um\n")] {
        let heard = followed.after(|fixture| fixture.write(file, text));
        assert_eq!(heard, NOTHING, "{file}");
    }
    let place = join(&followed.fixture.repo, "modulo");
    let (told, _) = followed.after(|_| std::fs::remove_dir_all(place).expect("the folder"));
    assert_eq!(told, Told::Something, "its folder");
    followed.ends();
}

/// A status that says the same is the same one, by its address too: nothing is drawn for it. In one
/// that says something else the rows of the last one keep their numbers, so the focus on one stays.
#[test]
fn a_whole_status_keeps_what_it_says_again() {
    let Some(fixture) = Fixture::new("kept") else {
        return;
    };
    fixture.repo_teste();
    let (mut store, root) = (GitStore::new(), fixture.root());
    let mut ask = || snapshot_of(&mut store, &root, Limits::default());
    let first = ask();
    assert!(Arc::ptr_eq(&first, &ask()));
    let numbers = |status: &GitStatus| -> HashMap<(String, char, char), u64> {
        let rows = status.changes.iter();
        rows.map(|row| ((row.name.clone(), row.index, row.working), row.id))
            .collect()
    };
    let before = numbers(first.status());
    assert!(before.len() > 1);
    // A name before all the others moves their places.
    fixture.write("0-outside.txt", "text\n");
    let after = numbers(ask().status());
    assert_eq!(after.len(), before.len() + 1);
    for (row, number) in &before {
        assert_eq!(after.get(row), Some(number), "{row:?}");
    }
    let each: HashSet<u64> = after.values().copied().collect();
    assert_eq!(each.len(), after.len(), "each row has its own");
}
