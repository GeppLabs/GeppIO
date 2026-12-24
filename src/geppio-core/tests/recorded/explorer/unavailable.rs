//! An entry that the system gives no access to, such as a file that nobody may open: its folder
//! lists, with that entry by its name alone, and nothing is done with it.

use geppio_core::explorer::{ExplorerError, Mutation, NodeKind, WriteRefusal};

use super::fake::{FakeKind, authorize, units};
use super::held::{PROJECT, Watched};

const FOLDER: &str = r"C:\p\a";
const FILE: &str = r"C:\p\a\one.txt";

/// The project with its first level listed. In `a`, `one.txt` is refused, between `inner` and
/// `zz.txt`.
fn project() -> Watched {
    let mut watched = Watched::new(&PROJECT);
    watched
        .fs
        .create(units(r"C:\p\a\zz.txt"), FakeKind::File, 1);
    watched.list(r"C:\p");
    watched.fs.refused.insert(units(FILE));
    watched
}

/// It takes its place among the files, and stays the same item while it is refused. Once the
/// system tells what it is, it is another item, and another one again when it is refused again.
#[test]
fn a_refused_entry_is_listed_by_its_name() {
    let mut watched = project();
    let listed = watched.list(FOLDER);
    let rows: Vec<(&str, NodeKind)> = listed
        .iter()
        .map(|node| (node.name.as_str(), node.kind))
        .collect();
    let expected = [
        ("inner", NodeKind::Directory),
        ("one.txt", NodeKind::Unavailable),
        ("zz.txt", NodeKind::File),
    ];
    assert_eq!(rows, expected);
    let first = watched.id(FILE);
    watched.list(FOLDER);
    assert_eq!(watched.id(FILE), first, "nothing changed");
    watched.fs.refused.clear();
    watched.list(FOLDER);
    let second = watched.id(FILE);
    assert_eq!(watched.table[&second].kind, NodeKind::File);
    watched.fs.refused.insert(units(FILE));
    watched.list(FOLDER);
    let third = watched.id(FILE);
    assert_eq!(watched.table[&third].kind, NodeKind::Unavailable);
    assert!(first != second && second != third && first != third);
}

/// It is not opened, listed or renamed, and nothing is made in it. Its name is taken, in any
/// letter case. Once the system gives access to it, only a new listing says so.
#[test]
fn nothing_is_done_with_a_refused_entry() {
    let mut watched = project();
    watched.list(FOLDER);
    let (root, id) = (watched.root, watched.id(FILE));
    assert_eq!(watched.file(FILE), Err(ExplorerError::Unavailable));
    let listed = watched.store.list(root, id, &mut watched.fs);
    assert_eq!(listed, Err(ExplorerError::Unavailable));
    let made = [Mutation::CreateFile, Mutation::CreateDirectory];
    for operation in made.into_iter().chain([Mutation::RenameFile]) {
        let target = watched.store.mutation_target(root, id, operation, "new");
        assert_eq!(target.map(drop), Err(ExplorerError::Unsupported));
    }
    let (folder, other) = (watched.id(FOLDER), watched.id(r"C:\p\a\zz.txt"));
    let into = made.map(|operation| (operation, folder));
    for (operation, node) in into.into_iter().chain([(Mutation::RenameFile, other)]) {
        let target = watched
            .store
            .mutation_target(root, node, operation, "ONE.txt")
            .expect("a target");
        let refused = authorize(&mut watched.store, &mut watched.fs, &target);
        assert_eq!(refused.err(), Some(WriteRefusal::Exists), "{operation:?}");
    }
    let target = watched
        .store
        .mutation_target(root, folder, Mutation::CreateFile, "beside.txt")
        .expect("a target");
    let beside = authorize(&mut watched.store, &mut watched.fs, &target);
    assert!(beside.is_ok(), "a new name beside it");
    watched.fs.refused.clear();
    assert_eq!(watched.file(FILE), Err(ExplorerError::Unavailable));
}

/// Only a refused entry is listed so. A failure that says nothing about the entry, and a stop, end
/// the listing there, and what the grant holds stays.
#[test]
fn any_other_failure_at_an_entry_ends_the_listing() {
    for failure in [
        ExplorerError::Unavailable,
        ExplorerError::Canceled,
        ExplorerError::Unsupported,
    ] {
        let mut watched = project();
        watched.fs.fails = Some((FILE, failure));
        watched.fs.pages.clear();
        let (root, id) = (watched.root, watched.id(FOLDER));
        let listed = watched.store.list_in_pages(root, id, 1, &mut watched.fs);
        assert_eq!(listed, Err(failure));
        assert_eq!(watched.fs.pages, [1], "only `inner` was listed");
        watched.check();
    }
}
