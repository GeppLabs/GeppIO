use geppio_core::explorer::limits::ExplorerError;
use geppio_core::explorer::listing::{Stat, StatKind};
use geppio_core::explorer::store::ExplorerFs;
use geppio_core::explorer::{FileId, NodeKind};
use geppio_fs::name::ListedName;

use super::*;

pub(super) const ONE: &str = r"C:\one";
const TWO: &str = r"C:\work\two";

/// The one file of each folder.
const FILE: &str = "a.rs";

/// A disk where each other path is a folder, each with an identity of its own.
struct Folders;

impl ExplorerFs for Folders {
    type Dir = std::iter::Once<ListedName>;

    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        let index = path.bytes().map(u64::from).sum();
        let kind = if path.ends_with(FILE) {
            StatKind::File
        } else {
            StatKind::Directory
        };
        Ok(Stat {
            kind,
            links: 1,
            identity: FileId {
                volume: 1,
                index,
                created: 1,
            },
        })
    }

    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        Ok(path.to_owned())
    }

    fn open_dir(&mut self, _: &str, _: FileId) -> Result<Self::Dir, ExplorerError> {
        let name: Vec<u16> = FILE.encode_utf16().collect();
        Ok(std::iter::once(ListedName::from_utf16(&name)))
    }

    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        dir.next().map(Ok)
    }
}

/// An operation opens the folder at `path`: its id.
pub(super) fn opens(project: &mut Project, path: &str) -> NodeId {
    let mut store = project.lend().expect("no operation has the grant");
    let root = store.select(path, &mut Folders).expect("a folder");
    assert_eq!(root.kind, NodeKind::Directory);
    let _ = project.give_back(store, None, false);
    root.id
}

/// Whose folder a part of the window gets, and where it is; `None`: an operation has the grant.
fn gets(project: &Project) -> Option<Option<(NodeId, String)>> {
    let grant = project.grant()?;
    Some(grant.map(|(root, grant)| {
        let folder = grant.folder(root, &mut Folders).expect("the open folder");
        (root, folder)
    }))
}

fn project_id(last: char) -> ProjectId {
    let text = format!("00000000-0000-4000-8000-00000000000{last}");
    ProjectId::parse(&text).expect("an id")
}

#[test]
fn an_operation_takes_the_grant_with_it() {
    let mut project = Project::default();
    assert_eq!(gets(&project), Some(None), "no folder is open");
    let one = opens(&mut project, ONE);
    assert_eq!(gets(&project), Some(Some((one, ONE.to_owned()))));
    let store = project.lend().expect("no operation has the grant");
    // Nobody gets one, the next operation neither.
    assert!(project.is_lent());
    assert_eq!(gets(&project), None);
    assert!(project.lend().is_none());
    assert!(project.store().is_none() && project.store_mut().is_none());
    assert_eq!(project.descriptor(), None);
    // The folder is still the one that files are inside of.
    let folder = project.folder().expect("the folder that was open");
    assert_eq!((folder.root.id, folder.path), (one, ONE));
    assert_eq!(project.name(), Some("one"));
    let inside = project.inside(r"C:\one\src\a.rs");
    assert_eq!(
        inside,
        Some((one, vec!["src".to_owned(), "a.rs".to_owned()]))
    );
    assert_eq!(project.inside(r"C:\one-two\a.rs"), None);
    let _ = project.give_back(store, None, false);
    assert!(!project.is_lent());
    assert_eq!(gets(&project), Some(Some((one, ONE.to_owned()))));
}

/// A folder has another id each time it is opened, and the grant says which one it is for.
#[test]
fn a_folder_opened_again_is_another_one() {
    let mut project = Project::default();
    let first = opens(&mut project, ONE);
    let second = opens(&mut project, ONE);
    assert_ne!(first, second);
    assert_eq!(gets(&project), Some(Some((second, ONE.to_owned()))));
    let other = opens(&mut project, TWO);
    assert_eq!(gets(&project), Some(Some((other, TWO.to_owned()))));
    assert_eq!(project.name(), Some("two"));
}

/// What an operation wrote and whether it listed the folders again; whether that is a mutation, and
/// what it changed on the disk.
type Ended = (Option<Vec<String>>, bool, bool, Option<DiskChange>);

#[test]
fn settled_carries_mutation_and_disk() {
    let mut project = Project::default();
    opens(&mut project, ONE);
    let written = |names: &[&str]| Some(names.iter().map(|name| (*name).to_owned()).collect());
    let paths = |names: &[&str]| {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        Some(DiskChange::Paths {
            names,
            written: true,
        })
    };
    let ended: [Ended; 5] = [
        (None, false, false, None),
        (None, true, false, Some(DiskChange::Everything)),
        // A new folder: the tree changed, and no file did.
        (written(&[]), false, true, None),
        (written(&["a.rs"]), false, true, paths(&["a.rs"])),
        (
            written(&["a.rs", "b.rs"]),
            false,
            true,
            paths(&["a.rs", "b.rs"]),
        ),
    ];
    for (written, refreshed, mutation, disk) in ended {
        let store = project.lend().expect("no operation has the grant");
        let told = project.give_back(store, written, refreshed);
        assert_eq!(told, Told::Settled { mutation, disk });
    }
}

#[test]
fn a_superseded_operation_still_settles() {
    let mut project = Project::default();
    opens(&mut project, ONE);
    let store = project.lend().expect("no operation has the grant");
    let settled = Told::Settled {
        mutation: false,
        disk: None,
    };
    let (_, told) = project.give_up(store);
    assert_eq!(told, settled);
    // The grant is back, and is one for nothing.
    assert_eq!(gets(&project), Some(None));
    assert!(project.folder().is_none());
    // The grant of the operation that took its place is here first: it stays.
    let one = opens(&mut project, ONE);
    let mut late = DirectoryStore::new();
    late.select(TWO, &mut Folders).expect("a folder");
    let (_, told) = project.give_up(late);
    assert_eq!(told, settled);
    assert_eq!(gets(&project), Some(Some((one, ONE.to_owned()))));
}

/// A module that made a grant of its own brings it back: nobody lent it, and the window's stays.
#[test]
fn a_grant_that_was_not_lent_does_not_come_back() {
    let mut project = Project::default();
    let one = opens(&mut project, ONE);
    let mut own = DirectoryStore::new();
    own.select(TWO, &mut Folders).expect("a folder");
    let _ = project.give_back(own, None, false);
    assert_eq!(gets(&project), Some(Some((one, ONE.to_owned()))));
}

/// A file is replaced in the folder that was open while an operation opens another one, which has a
/// file of the same name and, here, of the same identities: at another path it is another file.
#[test]
fn a_file_replaced_meanwhile_is_none_of_another_folder() {
    let mut project = Project::default();
    opens(&mut project, ONE);
    let mut store = project.lend().expect("no operation has the grant");
    let two = store.select(TWO, &mut Folders).expect("a folder").id;
    let files = store.list(two, two, &mut Folders).expect("its files");
    let file = files.first().expect("a file").id;
    let held = |store: &DirectoryStore| store.file_evidence(two, file, &mut Folders);
    let own = held(&store).expect("the file as it was listed");
    let (path, before) = own.clone();
    let (_, folder) = before.split_once('/').expect("a file in a folder");
    let now = format!("1:1:1/{folder}");
    let _ = project.file_written(r"C:\one\a.rs", Some(&before), &now);
    let _ = project.give_back(store, None, false);
    let store = project.lend().expect("no operation has the grant");
    assert_eq!(held(&store), Ok(own));
    // At its own path the same words change it: the disk still has the file from before.
    let _ = project.file_written(&path, Some(&before), &now);
    let _ = project.give_back(store, None, false);
    let store = project.lend().expect("no operation has the grant");
    assert_eq!(held(&store), Err(ExplorerError::Stale));
}

/// A file written outside an operation is told by its names from the open folder, also while an
/// operation has the grant, and one outside the folder as nothing.
#[test]
fn a_written_file_is_told_by_its_names_from_the_folder() {
    let mut project = Project::default();
    let file = r"C:\one\src\a.rs";
    assert_eq!(project.disk_changed(file), Told::DiskChanged(None));
    opens(&mut project, ONE);
    let told = Told::DiskChanged(Some(DiskChange::Paths {
        names: vec!["src/a.rs".to_owned()],
        written: false,
    }));
    assert_eq!(project.disk_changed(file), told);
    assert_eq!(project.file_written(file, None, "now"), told);
    assert_eq!(project.file_written(file, Some("before"), "now"), told);
    assert!(project.replaced.is_empty(), "the grant heard at once");
    let store = project.lend().expect("no operation has the grant");
    assert_eq!(project.file_written(file, Some("before"), "now"), told);
    assert_eq!(project.disk_changed(r"C:\a.rs"), Told::DiskChanged(None));
    assert_eq!(
        project.replaced.len(),
        1,
        "it hears before its next operation"
    );
    let _ = project.give_back(store, None, false);
    let _ = project.lend().expect("no operation has the grant");
    assert!(project.replaced.is_empty());
}

/// The project of the list is known after its folder is open, and only while that folder is; what
/// comes too late says nothing of the folder that is open by then.
#[test]
fn a_project_is_known_for_its_own_folder_only() {
    let mut project = Project::default();
    let mut seen = Vec::new();
    let mut see = |project: &Project| {
        let now = project.id().cloned();
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    };
    see(&project);
    let one = opens(&mut project, ONE);
    see(&project);
    project.registered(one, Some(project_id('1')));
    see(&project);
    // A refresh keeps it, also while it runs.
    let store = project.lend().expect("no operation has the grant");
    see(&project);
    let _ = project.give_back(store, None, true);
    see(&project);
    // Another folder: the project before is not its own, and what comes late for it neither.
    let two = opens(&mut project, TWO);
    see(&project);
    project.registered(one, Some(project_id('1')));
    see(&project);
    project.registered(two, Some(project_id('2')));
    see(&project);
    project.registered(one, None);
    see(&project);
    let expected = [None, Some(project_id('1')), None, Some(project_id('2'))];
    assert_eq!(seen, expected);
}
