//! Writes on a real folder, by how many times they list it: not at all while it has the change
//! time its listing is known as of, and once before the write when another program changed it.
use std::time::{Duration, Instant};

use geppio_core::explorer::{ExplorerFs, write};

use super::tests::{Scratch, child, children, listed_by, listing, listing_of, select};
use super::writes::run_before_write;
use super::*;
use crate::host_fs::asked::{note, noted};
use crate::i18n::Text;

/// Waits until the folder at `relative` last changed long enough ago for a listing of it to be
/// known as of that time, and for the next write to move it: a tenth of a second at the most.
/// It is the system that keeps that time, so no clock of a test can move it.
fn rest(scratch: &Scratch, relative: &str) {
    settle(&scratch.text(relative));
}

/// [`rest`], for the folder at `path`.
fn settle(path: &str) {
    let started = Instant::now();
    while !HostFs.changed(path).expect("a folder's time").settled {
        assert!(started.elapsed() < Duration::from_secs(10), "{path}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A scratch folder with the files `files`, which rests, then is selected: the root's id.
fn project(tag: &str, files: &[&str]) -> (Scratch, Outcome, NodeId) {
    let scratch = Scratch::new(tag).expect("scratch folder");
    for file in files {
        scratch.file(file);
    }
    rest(&scratch, "");
    let outcome = select(&scratch, scratch.text(""));
    let root = outcome.session.root();
    let root = root.expect("the temp folder is grantable").id;
    (scratch, outcome, root)
}

/// A write asked of node `on`, listed in folder `parent`, with the new name.
fn asked(operation: Mutation, (on, parent): (NodeId, Option<NodeId>), name: &str) -> Op {
    Op::Mutate {
        operation,
        node: on,
        parent,
        name: name.to_owned(),
        bound: Vec::new(),
    }
}

/// `op` on the outcome `from`, and how many folders it listed.
fn counted(scratch: &Scratch, from: Outcome, op: Op) -> (Outcome, usize) {
    let listings = listing(1);
    let outcome = listed_by(scratch, from, op, &listings);
    (outcome, listings.opened())
}

fn notice(outcome: &Outcome) -> Option<Msg> {
    outcome.session.mutation_notice().map(Text::msg)
}

/// The names the session shows in the root.
fn names(outcome: &Outcome) -> Vec<String> {
    children(outcome)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

/// The id of the file `name` as the session shows it in `folder`.
fn listed_in(outcome: &Outcome, folder: NodeId, name: &str) -> NodeId {
    let listed = listing_of(outcome, folder).expect("a listed folder");
    let found = listed.into_iter().find(|(held, _)| held == name);
    found.expect("the file shows").1
}

/// Creations at the start, in the middle and at the end of a folder of 1,000 files, a folder
/// and two renames, each once the one before it is a moment old: none lists the folder. A
/// listing made afterwards finds every row as it is, with the same ids, and one through a grant
/// that never held the folder has the same names, in the same order.
#[test]
fn writes_in_an_unchanged_folder_list_nothing() {
    let files: Vec<String> = (0..1_000).map(|i| format!("f{i:04}.txt")).collect();
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let (scratch, mut o, root) = project("write-in-place", &files);
    for (operation, name) in [
        (Mutation::CreateFile, "a.txt"),
        (Mutation::CreateFile, "f0500 b.txt"),
        (Mutation::CreateFile, "z.txt"),
        (Mutation::CreateDirectory, "docs"),
    ] {
        rest(&scratch, "");
        let (after, listed) = counted(&scratch, o, asked(operation, (root, None), name));
        assert_eq!(listed, 0, "{name}");
        assert_eq!(after.session.focus(), Some(child(&after, name)));
        assert!(scratch.root.join(name).exists());
        o = after;
    }
    let first = child(&o, "f0000.txt");
    for name in ["zz.txt", "0.txt"] {
        rest(&scratch, "");
        let op = asked(Mutation::RenameFile, (first, Some(root)), name);
        let (after, listed) = counted(&scratch, o, op);
        assert_eq!(listed, 0, "{name}");
        assert_eq!(child(&after, name), first, "it keeps its id");
        o = after;
    }
    let shown = listing_of(&o, root).expect("listed");
    assert_eq!(shown.len(), 1_004);
    let (o, listed) = counted(&scratch, o, Op::Refresh);
    assert_eq!((listing_of(&o, root), listed), (Some(shown), 1));
    assert_eq!(names(&o), names(&select(&scratch, scratch.text(""))));
}

/// A folder of the tree that was never opened is listed before the first write in it, not
/// after it.
#[test]
fn a_folder_never_opened_is_listed_once() {
    let scratch = Scratch::new("write-unlisted").expect("scratch folder");
    scratch.dir("sub");
    scratch.file(r"sub\b.txt");
    rest(&scratch, "sub");
    let o = select(&scratch, scratch.text(""));
    let root = o.session.root().expect("the temp folder is grantable").id;
    let sub = child(&o, "sub");
    let op = asked(Mutation::CreateFile, (sub, Some(root)), "a.txt");
    let (o, listed) = counted(&scratch, o, op);
    assert_eq!(listed, 1);
    let shown = listing_of(&o, sub).expect("listed");
    let shown: Vec<&str> = shown.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(shown, ["a.txt", "b.txt"]);
    assert!(o.session.is_expanded(sub));
}

/// A folder above the listed one became a link, which leads to that very folder. No write is made
/// there, and the questions about the way end at the link: what it leads to can be on another
/// computer.
#[test]
fn a_write_below_a_new_link_asks_nothing_below_it() {
    let mut scratch = Scratch::new("write-below-a-link").expect("scratch folder");
    scratch.dir(r"a\b");
    scratch.file(r"a\b\one.txt");
    rest(&scratch, r"a\b");
    let mut o = select(&scratch, scratch.text(""));
    let a = child(&o, "a");
    o = counted(&scratch, o, Op::Toggle(a, NodeKind::Directory)).0;
    let b = listed_in(&o, a, "b");
    o = counted(&scratch, o, Op::Toggle(b, NodeKind::Directory)).0;
    let one = listed_in(&o, b, "one.txt");
    std::fs::rename(scratch.root.join("a"), scratch.root.join("moved")).expect("it moves");
    assert!(scratch.junction("a", "moved"), "mklink /J must succeed");
    let link = scratch.text("a");
    let below = format!(r"{link}\");
    for op in [
        asked(Mutation::CreateFile, (b, Some(a)), "new.txt"),
        asked(Mutation::CreateDirectory, (b, Some(a)), "new"),
        asked(Mutation::RenameFile, (one, Some(b)), "two.txt"),
    ] {
        note();
        o = counted(&scratch, o, op).0;
        let questions = noted();
        assert!(questions.contains(&link), "it asked about the link");
        let further = questions.iter().find(|path| path.starts_with(&below));
        assert_eq!(further, None);
    }
    let left = std::fs::read_dir(scratch.root.join(r"moved\b")).expect("the folder");
    let left: Vec<_> = left
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    assert_eq!(left, ["one.txt"], "nothing was written");
}

/// A write asked in the folder `in`: of the file called so, or of the folder; the new name; how
/// many times the folder is listed, what is said, and the files named for Git.
type Named<'a> = (
    Mutation,
    Option<&'a str>,
    &'a str,
    usize,
    Msg,
    Option<&'a [&'a str]>,
);

/// Git is asked about the files a write names and about no other. A write that changed the disk,
/// or may have, names them with a listing or without one: the new name from the project's folder,
/// and the one a renamed file had until then, which an earlier rename gave it; no file for a new
/// folder. A name that is taken names nothing at all, whatever listing the refusal brings.
#[test]
fn every_write_names_the_files_it_changed() {
    use Mutation::{CreateDirectory, CreateFile, RenameFile};
    let scratch = Scratch::new("write-named").expect("scratch folder");
    scratch.dir("in");
    scratch.file(r"in\a.txt");
    let mut o = select(&scratch, scratch.text(""));
    let root = o.session.root().expect("the temp folder is grantable").id;
    let folder = child(&o, "in");
    let (created, renamed) = (Msg::ExplorerFileCreated, Msg::ExplorerFileRenamed);
    let steps: [Named<'_>; 9] = [
        (CreateFile, None, "b.txt", 1, created, Some(&["in/b.txt"])),
        (CreateFile, None, "c.txt", 0, created, Some(&["in/c.txt"])),
        (
            CreateDirectory,
            None,
            "k",
            0,
            Msg::ExplorerFolderCreated,
            Some(&[]),
        ),
        (
            RenameFile,
            Some("c.txt"),
            "d.txt",
            0,
            renamed,
            Some(&["in/d.txt", "in/c.txt"]),
        ),
        (
            RenameFile,
            Some("d.txt"),
            "e.txt",
            0,
            renamed,
            Some(&["in/e.txt", "in/d.txt"]),
        ),
        (CreateFile, None, "A.txt", 0, write::COLLISION, None),
        (CreateDirectory, None, "A.txt", 0, write::COLLISION, None),
        (
            RenameFile,
            Some("e.txt"),
            "B.txt",
            0,
            write::COLLISION,
            None,
        ),
        // Another file is found there: nobody can tell what came of it, so both are asked about.
        (
            RenameFile,
            Some("e.txt"),
            "f.txt",
            1,
            write::UNCONFIRMED,
            Some(&["in/f.txt", "in/e.txt"]),
        ),
    ];
    for (operation, file, name, lists, said, files) in steps {
        rest(&scratch, "in");
        let on = match file {
            Some(file) => (listed_in(&o, folder, file), Some(folder)),
            None => (folder, Some(root)),
        };
        if said == write::UNCONFIRMED {
            crate::document_fs::swap_after_rename();
        }
        let (after, listed) = counted(&scratch, o, asked(operation, on, name));
        assert_eq!((notice(&after), listed), (Some(said), lists), "{name}");
        let files: Option<Vec<String>> =
            files.map(|files| files.iter().map(|&file| file.to_owned()).collect());
        assert_eq!(after.written, files, "{name}");
        if said == write::UNCONFIRMED {
            let found = listed_in(&after, folder, name);
            assert_ne!(found, on.0, "another file, on another row");
        }
        o = after;
    }
}

/// What the application relies on of the system: a folder's change time moves when an entry of
/// it is made, removed, renamed or replaced, by a program that knows nothing of it. It stays
/// when the bytes of a file change in place, when a file gets a second name elsewhere, and when
/// something changes in a folder below.
#[test]
fn a_folder_s_change_time_moves_with_its_entries() {
    let scratch = Scratch::new("write-times").expect("scratch folder");
    scratch.dir(r"in\below");
    scratch.dir("out");
    scratch.file(r"in\a.txt");
    let at = |relative: &str| scratch.root.join(relative);
    let time = || {
        let found = HostFs.changed(&scratch.text("in"));
        found.expect("a folder's time").at
    };
    type Change<'a> = (&'a str, bool, &'a dyn Fn() -> std::io::Result<()>);
    let changes: [Change<'_>; 11] = [
        ("a file made", true, &|| {
            std::fs::write(at(r"in\b.txt"), "b")
        }),
        ("a folder made", true, &|| std::fs::create_dir(at(r"in\c"))),
        ("a file renamed", true, &|| {
            std::fs::rename(at(r"in\b.txt"), at(r"in\d.txt"))
        }),
        ("a file replaced", true, &|| {
            std::fs::rename(at(r"in\d.txt"), at(r"in\a.txt"))
        }),
        ("a file moved away", true, &|| {
            std::fs::rename(at(r"in\a.txt"), at(r"out\a.txt"))
        }),
        ("a file moved in", true, &|| {
            std::fs::rename(at(r"out\a.txt"), at(r"in\a.txt"))
        }),
        ("a folder removed", true, &|| {
            std::fs::remove_dir(at(r"in\c"))
        }),
        ("bytes written in place", false, &|| {
            std::fs::write(at(r"in\a.txt"), "longer than it was")
        }),
        ("a second name elsewhere", false, &|| {
            std::fs::hard_link(at(r"in\a.txt"), at(r"out\a.txt"))
        }),
        ("a file made below", false, &|| {
            std::fs::write(at(r"in\below\e.txt"), "e")
        }),
        ("a file removed", true, &|| {
            std::fs::remove_file(at(r"in\a.txt"))
        }),
    ];
    for (what, moves, change) in changes {
        rest(&scratch, "in");
        let before = time();
        change().expect(what);
        assert_eq!(time() != before, moves, "{what}");
    }
}

/// Another program added a file: the next write lists the folder first, once, and shows it
/// beside what the write made.
#[test]
fn a_file_made_outside_shows_after_the_next_write() {
    let (scratch, o, root) = project("write-outside", &["m.txt"]);
    scratch.file("a.txt");
    rest(&scratch, "");
    let op = asked(Mutation::CreateFile, (root, None), "z.txt");
    let (o, listed) = counted(&scratch, o, op);
    assert_eq!(listed, 1, "before the write, and not after it");
    assert_eq!(names(&o), ["a.txt", "m.txt", "z.txt"]);
    // The other program's file is recent this time, so the folder may be listed after the write
    // too; it shows the same.
    rest(&scratch, "");
    scratch.file("b.txt");
    let op = asked(Mutation::CreateFile, (root, None), "y.txt");
    let (o, listed) = counted(&scratch, o, op);
    assert!((1..=2).contains(&listed), "{listed}");
    assert_eq!(names(&o), ["a.txt", "b.txt", "m.txt", "y.txt", "z.txt"]);
}

/// A name another program took, in another case, is refused before anything is written, for a
/// new file and for a rename, and the file that has it shows.
#[test]
fn a_name_taken_outside_is_refused_and_shown() {
    let (scratch, o, root) = project("write-taken", &["m.txt"]);
    let (file, version) = (child(&o, "m.txt"), o.session.disk_version());
    scratch.file("NEW.txt");
    let op = asked(Mutation::CreateFile, (root, None), "new.txt");
    let (o, _) = counted(&scratch, o, op);
    assert_eq!(notice(&o), Some(write::COLLISION));
    assert_eq!(names(&o), ["m.txt", "NEW.txt"]);
    assert_eq!(o.written, None);
    scratch.file("OTHER.txt");
    let op = asked(Mutation::RenameFile, (file, Some(root)), "other.txt");
    let (o, _) = counted(&scratch, o, op);
    assert_eq!(notice(&o), Some(write::COLLISION));
    assert_eq!(names(&o), ["m.txt", "NEW.txt", "OTHER.txt"]);
    assert_eq!(o.written, None);
    assert_eq!(child(&o, "m.txt"), file);
    assert_eq!(o.session.disk_version(), version, "nothing was written");
    for name in ["NEW.txt", "OTHER.txt", "m.txt"] {
        let bytes = std::fs::read(scratch.root.join(name)).ok();
        assert_eq!(bytes, Some(b"x".to_vec()), "{name}");
    }
}

/// A write that is refused once its checks listed the folder, here because another program took
/// the file away: what they found shows, as the grant holds it, and the file that has the name by
/// then can be asked for.
#[test]
fn a_refused_write_shows_what_its_checks_found() {
    let (scratch, mut o, root) = project("write-refused", &["m.txt", "n.txt"]);
    let path = |name: &str| scratch.root.join(name);
    for (from, to, expected) in [
        ("n.txt", "m.txt", vec!["m.txt"]),
        ("m.txt", "x.txt", vec!["x.txt"]),
    ] {
        rest(&scratch, "");
        let (known, _) = counted(&scratch, o, Op::Refresh);
        let file = child(&known, "m.txt");
        std::fs::rename(path(from), path(to)).expect("another program's rename");
        let op = asked(Mutation::RenameFile, (file, Some(root)), "new.txt");
        let (after, listed) = counted(&scratch, known, op);
        let stale = ExplorerError::Stale.text().msg();
        assert_eq!((notice(&after), listed), (Some(stale), 1), "{from}");
        assert_eq!(names(&after), expected, "{from}");
        assert_eq!(after.written, None, "{from}");
        assert!(after.session.node(file).is_none(), "{from}: another file");
        let held = after.held.store.listing(root, root).expect("held");
        let shown = after.session.listing(root).expect("shown");
        assert!(
            Arc::ptr_eq(&held, &shown),
            "{from}: one listing for the two"
        );
        o = after;
    }
    let file = child(&o, "x.txt");
    let op = asked(Mutation::RenameFile, (file, Some(root)), "m.txt");
    let (o, _) = counted(&scratch, o, op);
    assert_eq!(names(&o), ["m.txt"]);
}

/// A name another program takes between the checks and the write: only the system can tell. Its
/// refusal is the same collision, and the folder is listed again, once, to show what has the name.
#[test]
fn a_name_taken_right_before_the_write_is_refused_the_same_way() {
    let (scratch, mut o, root) = project("write-raced", &["m.txt"]);
    let file = child(&o, "m.txt");
    for (operation, on, name) in [
        (Mutation::CreateFile, (root, None), "a.txt"),
        (Mutation::CreateDirectory, (root, None), "b.txt"),
        (Mutation::RenameFile, (file, Some(root)), "c.txt"),
    ] {
        rest(&scratch, "");
        let (known, _) = counted(&scratch, o, Op::Refresh);
        let version = known.session.disk_version();
        run_before_write(|path| std::fs::write(path, "x").expect("another program's file"));
        let (after, listed) = counted(&scratch, known, asked(operation, on, name));
        let found = (notice(&after), listed);
        assert_eq!(found, (Some(write::COLLISION), 1), "{name}");
        assert_eq!(after.written, None, "{name}");
        assert_eq!(after.session.disk_version(), version, "nothing was written");
        o = after;
    }
    assert_eq!(names(&o), ["a.txt", "b.txt", "c.txt", "m.txt"]);
    assert_eq!(child(&o, "m.txt"), file, "it keeps its name and its id");
    for name in ["a.txt", "b.txt", "c.txt", "m.txt"] {
        let bytes = std::fs::read(scratch.root.join(name)).ok();
        assert_eq!(bytes, Some(b"x".to_vec()), "{name}");
    }
}

/// The limit accepted: a file that another program removes at the very moment of a write keeps
/// its row, since the time that the write leaves is the only one that can be read. Its name is
/// free all the same: asked for, the folder is listed once, and the file is made.
#[test]
fn a_name_whose_file_went_unseen_can_be_used() {
    let (scratch, o, root) = project("write-stale", &["a.txt", "m.txt"]);
    let (old, gone) = (child(&o, "a.txt"), scratch.root.join("a.txt"));
    run_before_write(move |_| std::fs::remove_file(gone).expect("removed outside"));
    let op = asked(Mutation::CreateFile, (root, None), "z.txt");
    let (o, listed) = counted(&scratch, o, op);
    assert_eq!(listed, 0);
    assert_eq!(names(&o), ["a.txt", "m.txt", "z.txt"]);
    rest(&scratch, "");
    let op = asked(Mutation::CreateFile, (root, None), "a.txt");
    let (o, listed) = counted(&scratch, o, op);
    let made = Some(Msg::ExplorerFileCreated);
    assert_eq!((notice(&o), listed), (made, 1));
    assert_ne!(child(&o, "a.txt"), old, "another file");
    assert_eq!(names(&o), ["a.txt", "m.txt", "z.txt"]);
}

/// The time is read right after the write: a file that another program makes before the write is
/// confirmed moves it again, so the folder is listed after the write, once, and shows both.
#[test]
fn a_file_made_right_after_a_write_shows_with_it() {
    let (scratch, o, root) = project("write-followed", &["a.txt"]);
    let (folder, other) = (scratch.text(""), scratch.root.join("b.txt"));
    crate::document_fs::run_after_rename(move |_| {
        settle(&folder);
        std::fs::write(other, "x").expect("another program's file");
    });
    let op = asked(
        Mutation::RenameFile,
        (child(&o, "a.txt"), Some(root)),
        "c.txt",
    );
    let (o, listed) = counted(&scratch, o, op);
    let renamed = Some(Msg::ExplorerFileRenamed);
    assert_eq!((notice(&o), listed), (renamed, 1));
    assert_eq!(names(&o), ["b.txt", "c.txt"]);
}

/// A file that another program holds for itself alone: the system refuses to rename it, the notice
/// says so, and nothing changes.
#[test]
fn a_file_another_program_holds_is_not_renamed() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let (scratch, o, root) = project("write-held", &["a.txt"]);
    let (file, version) = (child(&o, "a.txt"), o.session.disk_version());
    let mut alone = std::fs::File::options();
    let held = alone.read(true).share_mode(0);
    let held = held.open(scratch.root.join("a.txt")).expect("held");
    let op = asked(Mutation::RenameFile, (file, Some(root)), "b.txt");
    let (o, listed) = counted(&scratch, o, op);
    drop(held);
    assert_eq!((notice(&o), listed), (Some(write::RENAME_DENIED), 0));
    assert_eq!(o.written, None);
    assert_eq!(
        (names(&o), child(&o, "a.txt")),
        (vec!["a.txt".to_owned()], file)
    );
    assert_eq!(o.session.disk_version(), version);
}

/// A name another program freed can be used: the row that had it is gone when the write is
/// checked.
#[test]
fn a_name_free_again_can_be_used() {
    let (scratch, o, root) = project("write-freed", &["a.txt", "b.txt"]);
    let old = child(&o, "a.txt");
    std::fs::remove_file(scratch.root.join("a.txt")).expect("removed outside");
    let op = asked(Mutation::CreateFile, (root, None), "a.txt");
    let (o, _) = counted(&scratch, o, op);
    assert_eq!(notice(&o), Some(Msg::ExplorerFileCreated));
    assert_ne!(child(&o, "a.txt"), old, "another file");
    assert_eq!(names(&o), ["a.txt", "b.txt"]);
}

/// Stop while the folder lists before a write: nothing is written, and the notice says that the
/// listing stopped.
#[test]
fn a_stop_during_the_listing_before_a_write_writes_nothing() {
    let (scratch, o, root) = project("write-stop", &["a.txt", "b.txt"]);
    let before = listing_of(&o, root);
    scratch.file("c.txt");
    let stopping = listing(1).stopping_at(root, 3);
    let op = asked(Mutation::CreateFile, (root, None), "new.txt");
    let o = listed_by(&scratch, o, op, &stopping);
    assert!(!scratch.root.join("new.txt").exists(), "nothing written");
    assert_eq!(notice(&o), Some(ExplorerError::Canceled.message()));
    assert_eq!(o.written, None);
    assert!(stopping.ended_stopped());
    assert_eq!((stopping.opened(), listing_of(&o, root)), (1, before));
}

/// Stopped before a write that needs no listing: the checks hear it, and nothing is written.
#[test]
fn a_stop_before_a_write_that_lists_nothing_writes_nothing() {
    let (scratch, o, root) = project("write-stopping", &["a.txt"]);
    let stopped = listing(1);
    stopped.stop();
    let op = asked(Mutation::CreateFile, (root, None), "new.txt");
    let o = listed_by(&scratch, o, op, &stopped);
    assert!(!scratch.root.join("new.txt").exists(), "nothing written");
    assert_eq!(notice(&o), Some(ExplorerError::Canceled.message()));
    assert_eq!(o.written, None);
    assert!(stopped.ended_stopped());
    assert_eq!(stopped.opened(), 0);
}

/// A renamed file that takes another file's creation time with its new name keeps its id, its
/// row is the file that is there, and it opens: no listing in between.
#[test]
fn a_file_renamed_to_a_name_just_freed_keeps_its_id_and_opens() {
    crate::testkit::until_a_freed_name_gives_its_time(takes_a_freed_name);
}

/// The two renames of the test above, in a folder of their own: whether the second new name gave
/// the file the creation time of the file that had it.
fn takes_a_freed_name() -> bool {
    let scratch = Scratch::new("write-renamed").expect("scratch folder");
    scratch.file("a.txt");
    scratch.file("b.txt");
    crate::testkit::set_created(&scratch.root.join("b.txt"));
    let created = |name: &str| {
        let file = std::fs::metadata(scratch.root.join(name));
        file.and_then(|file| file.created()).expect("a time")
    };
    let other = created("b.txt");
    rest(&scratch, "");
    let o = select(&scratch, scratch.text(""));
    let root = o.session.root().expect("the temp folder is grantable").id;
    let (a, b) = (child(&o, "a.txt"), child(&o, "b.txt"));
    let op = asked(Mutation::RenameFile, (b, Some(root)), "c.txt");
    let (o, first) = counted(&scratch, o, op);
    rest(&scratch, "");
    let op = asked(Mutation::RenameFile, (a, Some(root)), "b.txt");
    let (o, second) = counted(&scratch, o, op);
    assert_eq!((first, second), (0, 0));
    assert_eq!((child(&o, "b.txt"), child(&o, "c.txt")), (a, b));
    let (o, listed) = counted(&scratch, o, Op::OpenFile(a));
    assert_eq!(listed, 0);
    assert!(matches!(&o.opened, Some((id, Ok(_))) if *id == a));
    created("b.txt") == other
}
