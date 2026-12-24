//! The files a project remembers are found again with one listing of each folder on their way,
//! however many of them it has.

use geppio_core::explorer::store::Lists;
use geppio_core::explorer::{ExplorerError, NodeId};

use super::fake::{FakeKind, units};
use super::held::{PROJECT, Watched};

/// Where the file at `path`, below the root, is found with the `lists` of the files before it.
fn find(watched: &mut Watched, lists: &mut Lists, path: &str) -> Result<NodeId, ExplorerError> {
    let names: Vec<String> = path.split('/').map(str::to_owned).collect();
    let Watched {
        fs, store, root, ..
    } = watched;
    store.resolve_file(*root, &names, lists, fs)
}

/// Where each of `files` is found, one after the other.
fn found(watched: &mut Watched, files: &[&str]) -> Vec<Result<NodeId, ExplorerError>> {
    let mut lists = Lists::default();
    let find = |path: &&str| find(watched, &mut lists, path);
    files.iter().map(find).collect()
}

#[test]
fn each_folder_is_listed_once_for_all_its_files() {
    let mut watched = Watched::new(&PROJECT);
    let more = units(r"C:\p\a\more.txt");
    watched.fs.create(more, FakeKind::File, 1);
    let files = [
        "a/one.txt",
        "c.txt",
        "a/inner/deep.txt",
        "A/MORE.TXT",
        "b/two.txt",
    ];
    let nodes = found(&mut watched, &files);
    assert_eq!(watched.fs.opened, 4, "the root, `a`, `inner` and `b`");
    for (file, node) in files.iter().zip(nodes) {
        let (root, node) = (watched.root, node.expect("found"));
        let path = watched.store.file(root, node, &mut watched.fs);
        let expected = format!(r"C:\p\{}", file.replace('/', r"\"));
        let same = path.map(|path| path.eq_ignore_ascii_case(&expected));
        assert_eq!(same, Ok(true), "{file}");
    }
}

/// A folder that cannot be listed is not asked for again, and the files of others are found.
#[test]
fn a_folder_that_cannot_be_listed_is_tried_once() {
    let mut watched = Watched::new(&PROJECT);
    watched.fs.unreadable.insert(units(r"C:\p\a"));
    let nodes = found(
        &mut watched,
        &["a/one.txt", "a/inner/deep.txt", "b/two.txt"],
    );
    assert_eq!(nodes[..2], [Err(ExplorerError::Unavailable); 2]);
    assert!(nodes[2].is_ok());
    assert_eq!(watched.fs.opened, 3, "the root, `a` and `b`");
}

/// The exact name first, else the only one in another letter case, and only of its own kind.
#[test]
fn a_name_in_another_case_is_found_when_it_is_the_only_one() {
    let mut watched = Watched::new(&PROJECT);
    for name in ["Notes.txt", "NOTES.txt"] {
        let path = units(&format!(r"C:\p\{name}"));
        watched.fs.create(path, FakeKind::File, 1);
    }
    let files = [
        "NOTES.txt",
        "notes.txt",
        "C.TXT",
        "a",
        "c.txt/more.txt",
        "gone.txt",
    ];
    let nodes = found(&mut watched, &files);
    let stale = Err(ExplorerError::Stale);
    assert_eq!(nodes[0], Ok(watched_id(&mut watched, "NOTES.txt")));
    assert_eq!(nodes[1], stale, "two match and none is exact");
    assert_eq!(nodes[2], Ok(watched_id(&mut watched, "c.txt")));
    assert_eq!(
        nodes[3..],
        [stale; 3],
        "a folder, a file as a folder, no such name"
    );
}

/// A list is a moment old when the next file is looked for in it. What took the place of its
/// folder, or of the file, since then is never read: the grant refuses the file that the list gave.
#[test]
fn what_was_replaced_since_the_list_is_not_opened() {
    let (folder, file) = (r"C:\p\a", r"C:\p\a\more.txt");
    for replaced in [folder, file] {
        let mut watched = Watched::new(&PROJECT);
        watched.fs.create(units(file), FakeKind::File, 1);
        let mut lists = Lists::default();
        let first = find(&mut watched, &mut lists, "a/one.txt").expect("found");
        watched.fs.renumber(replaced);
        let next = find(&mut watched, &mut lists, "a/more.txt").expect("the list has it");
        assert_eq!(watched.fs.opened, 2, "the root and `a`, once each");
        let Watched {
            fs, store, root, ..
        } = &mut watched;
        let stale = Err(ExplorerError::Stale);
        assert_eq!(
            store.file(*root, next, fs),
            stale,
            "{replaced} was replaced"
        );
        let kept = store.file(*root, first, fs).is_ok();
        assert_eq!(
            kept,
            replaced == file,
            "the file before it, {replaced} replaced"
        );
    }
}

/// The id of the root's child `name`.
fn watched_id(watched: &mut Watched, name: &str) -> NodeId {
    let root = watched.root;
    let listed = watched.store.list(root, root, &mut watched.fs);
    let listed = listed.expect("the root lists");
    let node = listed.iter().find(|node| node.name == *name);
    node.expect("the root has it").id
}
