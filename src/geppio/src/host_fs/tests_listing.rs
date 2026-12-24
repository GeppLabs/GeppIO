//! How the host lists a folder on the real disk: through the folder's own handle, or one open
//! per entry where that is not possible, with the same answers.
use std::path::Path;
use std::sync::Arc;

use geppio_core::explorer::listing::Stat;
use geppio_core::explorer::{
    DirectoryStore, ExplorerError, ExplorerFs, FileId, Listed, NodeId, NodeKind,
};
use geppio_fs::ListedName;

use super::{HostDir, HostFs, one_open_each, status};
use crate::testkit::in_place::in_place;
use crate::testkit::{Denied, Profile};

/// A new folder `name` in `profile`, with `count` files.
fn folder(profile: &Profile, name: &str, count: usize) -> String {
    let folder = profile.0.join(name);
    std::fs::create_dir(&folder).expect("a folder of the test");
    for i in 0..count {
        write(&folder.join(format!("f{i:04}.txt")));
    }
    folder.to_str().expect("a Unicode path").to_owned()
}

fn write(path: &Path) {
    std::fs::write(path, b"text").expect("a file of the test");
}

/// The identity of the object at `path`.
fn own(path: &str) -> FileId {
    HostFs.lstat(path).expect("an object").identity
}

#[test]
fn a_listing_opens_no_entry() {
    let profile = Profile::create();
    // More than one of the batches a folder names its entries in.
    let folder = folder(&profile, "folder", 600);
    let mut dir = HostFs.open_dir(&folder, own(&folder)).expect("the folder");
    let mut count = 0;
    while let Some(name) = HostFs.next_entry(&mut dir) {
        let name = name.expect("a name");
        let path = format!(r"{folder}\{}", name.as_str().expect("text"));
        let stat = HostFs.lstat_entry(&mut dir, &path);
        assert_eq!(stat, status(&path), "{path}");
        count += 1;
    }
    let HostDir::Held(listing) = dir else {
        panic!("this volume lists a folder through its handle");
    };
    assert_eq!(count, 600);
    assert_eq!(listing.opened(), 1, "the first alone, to compare");
}

/// A listing of `folder` by a new grant, then one more by the same grant, each through the
/// folder's handle or one open per entry.
fn listed_twice(folder: &str, opens: [bool; 2]) -> [Arc<Listed>; 2] {
    let mut store = DirectoryStore::new();
    let root = store.select(folder, &mut HostFs).expect("the folder").id;
    opens.map(|by_opens| {
        let listed = listing(by_opens, || store.list(root, root, &mut HostFs));
        listed.expect("listed whole")
    })
}

/// Changes the attributes of what is at `path`: `O` says that its content is kept elsewhere.
fn mark(path: &str, change: &str) {
    let marked = std::process::Command::new("attrib")
        .args([change, path])
        .status();
    assert!(marked.is_ok_and(|status| status.success()), "attrib");
}

#[test]
fn an_unsupported_folder_lists_one_open_at_a_time() {
    let profile = Profile::create();
    let folder = folder(&profile, "folder", 20);
    let at = Path::new(&folder);
    std::fs::create_dir(at.join("inside")).expect("a folder of the test");
    std::fs::create_dir(at.join(".git")).expect("a folder of the test");
    std::fs::hard_link(at.join("f0007.txt"), at.join("linked.txt")).expect("a second link");
    let dir = one_open_each(|| HostFs.open_dir(&folder, own(&folder)));
    assert!(matches!(dir, Ok(HostDir::Named(..))), "the test's switch");
    // A folder that is not plainly on the volume goes the same way by itself.
    mark(&folder, "+O");
    let dir = HostFs.open_dir(&folder, own(&folder));
    assert!(matches!(dir, Ok(HostDir::Named(..))), "not by its handle");
    mark(&folder, "-O");
    // A listing that finds every name, kind and identity as the last one did is the last one.
    for opens in [[false, true], [true, false]] {
        let [first, second] = listed_twice(&folder, opens);
        assert_eq!(first.len(), 22);
        assert!(Arc::ptr_eq(&first, &second), "both ways list the same");
        let blocked: Vec<&str> = first
            .iter()
            .filter(|node| node.kind == NodeKind::Blocked)
            .map(|node| node.name.as_str())
            .collect();
        assert_eq!(blocked, ["f0007.txt", "linked.txt"]);
    }
}

/// A file that nobody may open takes its place among the others, by its name alone, whichever way
/// the folder lists.
#[test]
fn a_file_that_nobody_may_open_is_listed_by_its_name() {
    let profile = Profile::create();
    let folder = folder(&profile, "folder", 4);
    let path = format!(r"{folder}\f0002.txt");
    let _denied = Denied::new(Path::new(&path));
    for opens in [[false, true], [true, false]] {
        let [first, second] = listed_twice(&folder, opens);
        assert!(Arc::ptr_eq(&first, &second), "both ways list the same");
        let kinds: Vec<(&str, NodeKind)> = first
            .iter()
            .map(|node| (node.name.as_str(), node.kind))
            .collect();
        let expected = [
            ("f0000.txt", NodeKind::File),
            ("f0001.txt", NodeKind::File),
            ("f0002.txt", NodeKind::Unavailable),
            ("f0003.txt", NodeKind::File),
        ];
        assert_eq!(kinds, expected);
    }
}

/// Only a refusal of the entry makes it one that the folder lists by its name. A failure that says
/// nothing about an entry, as of a listing that named none yet, stays a failure.
#[test]
fn a_failure_that_says_nothing_about_an_entry_is_no_refusal_of_it() {
    let profile = Profile::create();
    let folder = folder(&profile, "folder", 1);
    let path = format!(r"{folder}\f0000.txt");
    let mut dir = HostFs.open_dir(&folder, own(&folder)).expect("the folder");
    let failed = HostFs.lstat_entry(&mut dir, &path);
    assert_eq!(failed, Err(ExplorerError::Unavailable));
}

/// The host, noting the path of every entry it is asked about.
#[derive(Default)]
struct Noted(Vec<String>);

impl ExplorerFs for Noted {
    type Dir = HostDir;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        HostFs.lstat(path)
    }
    fn lstat_entry(
        &mut self,
        dir: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        self.0.push(path.to_owned());
        HostFs.lstat_entry(dir, path)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        HostFs.realpath(path)
    }
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError> {
        HostFs.open_dir(path, expected)
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        let entry = HostFs.next_entry(dir);
        // Naming an entry asks nothing about it: only the grant, which leaves `.git` out, does.
        if let HostDir::Held(listing) = dir {
            assert!(listing.opened() <= self.0.len());
        }
        entry
    }
}

/// `.git` is the first entry the volume names here, the one a listing would compare first.
#[test]
fn the_git_folder_is_never_inspected() {
    let profile = Profile::create();
    let folder = folder(&profile, "project", 2);
    let git = Path::new(&folder).join(".git");
    std::fs::create_dir(&git).expect("a folder of the test");
    write(&git.join("HEAD"));
    let mut store = DirectoryStore::new();
    let root = store.select(&folder, &mut HostFs).expect("the folder").id;
    let mut fs = Noted::default();
    let listed = store.list(root, root, &mut fs).expect("listed");
    assert_eq!(listed.len(), 2);
    let expected = ["f0000.txt", "f0001.txt"].map(|name| format!(r"{folder}\{name}"));
    assert_eq!(fs.0, expected);
}

#[test]
fn a_folder_that_is_not_the_one_checked_is_stale() {
    let profile = Profile::create();
    let path = folder(&profile, "folder", 1);
    let checked = own(&path);
    let opened = |path: &str, expected| HostFs.open_dir(path, expected).err();
    assert_eq!(opened(&path, checked), None);
    let nowhere = FileId {
        volume: u64::MAX,
        ..checked
    };
    assert_eq!(opened(&path, nowhere), Some(ExplorerError::Stale));
    // Another folder, then a file, then nothing at its path.
    std::fs::rename(&path, profile.0.join("moved")).expect("renamed");
    std::fs::create_dir(&path).expect("another folder");
    assert_eq!(opened(&path, checked), Some(ExplorerError::Stale));
    std::fs::remove_dir(&path).expect("removed");
    write(Path::new(&path));
    assert_eq!(opened(&path, checked), Some(ExplorerError::Stale));
    std::fs::remove_file(&path).expect("removed");
    assert_eq!(opened(&path, checked), Some(ExplorerError::Unavailable));
}

/// What another program does at a moment of a listing.
type Act<'a> = Box<dyn FnOnce() + 'a>;

/// The host, where another program acts between the grant's check of the folder and its opening,
/// or once it is open and before its first entry is asked about.
#[derive(Default)]
struct Raced<'a> {
    before_opening: Option<Act<'a>>,
    once_open: Option<Act<'a>>,
    /// How many names were asked for.
    named: usize,
}

impl ExplorerFs for Raced<'_> {
    type Dir = HostDir;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        HostFs.lstat(path)
    }
    fn lstat_entry(
        &mut self,
        dir: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        if let Some(act) = self.once_open.take() {
            act();
        }
        HostFs.lstat_entry(dir, path)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        HostFs.realpath(path)
    }
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError> {
        if let Some(act) = self.before_opening.take() {
            act();
        }
        HostFs.open_dir(path, expected)
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        self.named += 1;
        HostFs.next_entry(dir)
    }
}

/// `run`, or `run` where every folder lists through the standard library.
fn listing<T>(by_opens: bool, run: impl FnOnce() -> T) -> T {
    if by_opens { one_open_each(run) } else { run() }
}

/// The folder is the same object, with the identity it had, so only what it is now tells: it is
/// refused before its first name, in either way of listing.
#[test]
fn a_folder_made_a_junction_in_its_place_is_refused() {
    let profile = Profile::create();
    let outside = folder(&profile, "outside", 1);
    for by_opens in [false, true] {
        let project = folder(&profile, if by_opens { "opens" } else { "handle" }, 1);
        let path = format!(r"{project}\inside");
        std::fs::create_dir(&path).expect("a folder of the test");
        let checked = own(&path);
        let mut store = DirectoryStore::new();
        let root = store.select(&project, &mut HostFs).expect("the project").id;
        let listed = store.list(root, root, &mut HostFs).expect("listed");
        let (id, NodeKind::Directory) = inside(&listed) else {
            panic!("the control: a folder");
        };
        let nodes = store.retained();
        let mut held = None;
        let mut fs = Raced {
            before_opening: Some(Box::new(|| held = Some(in_place(&path, &outside)))),
            ..Raced::default()
        };
        let refused = listing(by_opens, || store.list(root, id, &mut fs));
        assert_eq!(refused, Err(ExplorerError::Stale));
        assert_eq!((fs.named, store.retained()), (0, nodes), "nothing listed");
        drop(fs);
        assert!(held.is_some(), "the control: it was made one");
        assert_eq!(own(&path), checked, "the control: the same object");
        let led = std::fs::read_dir(&path).expect("a folder").count();
        assert_eq!(led, 1, "the control: its path leads outside");
        drop(held);
        std::fs::remove_dir(&path).expect("removed");
    }
}

/// Another folder with files of the same names takes the path once the folder is open. An entry
/// that is opened is then the other folder's, so the listing is refused at its end, in either
/// way, and nothing held changes.
#[test]
fn a_folder_replaced_while_it_lists_is_refused() {
    let profile = Profile::create();
    for by_opens in [false, true] {
        let name = if by_opens { "opens" } else { "handle" };
        let path = folder(&profile, name, 3);
        let mut store = DirectoryStore::new();
        let root = store.select(&path, &mut HostFs).expect("the folder").id;
        let nodes = store.retained();
        let mut fs = Raced {
            once_open: Some(Box::new(|| {
                std::fs::rename(&path, profile.0.join(format!("{name}-moved"))).expect("renamed");
                folder(&profile, name, 3);
            })),
            ..Raced::default()
        };
        let refused = listing(by_opens, || store.list(root, root, &mut fs));
        assert_eq!(refused, Err(ExplorerError::Stale));
        assert_eq!(fs.named, 4, "the control: it was listed to its end");
        assert_eq!(store.retained(), nodes);
    }
}

/// Half of a surrogate pair is no text: a name with one is refused as it was named, never shown
/// as another name, in either way.
#[test]
fn a_name_that_is_no_text_is_refused() {
    use std::os::windows::ffi::OsStringExt as _;
    let profile = Profile::create();
    let folder = folder(&profile, "folder", 1);
    let name = std::ffi::OsString::from_wide(&[0x61, 0xD800]);
    write(&Path::new(&folder).join(name));
    for by_opens in [false, true] {
        let mut store = DirectoryStore::new();
        let root = store.select(&folder, &mut HostFs).expect("the folder").id;
        let listed = listing(by_opens, || store.list(root, root, &mut HostFs));
        assert_eq!(listed, Err(ExplorerError::Unsupported));
    }
}

/// The entry `inside` of a listing.
fn inside(listed: &Listed) -> (NodeId, NodeKind) {
    let entry = listed.iter().find(|node| node.name == "inside");
    let entry = entry.expect("the folder shows");
    (entry.id, entry.kind)
}

/// What the folder `project` itself says of its entry `inside`.
fn told(project: &str) -> std::fs::FileType {
    let mut entries = std::fs::read_dir(project).expect("a folder");
    let entry = entries.find_map(|entry| entry.ok().filter(|entry| entry.file_name() == "inside"));
    entry.expect("named").file_type().expect("a kind")
}

/// The folder it is in goes on calling it a folder, here until the listing itself opened and
/// closed it, so each way of listing has a folder of its own; each shows it blocked.
#[test]
fn an_entry_made_a_junction_in_its_place_is_blocked() {
    let profile = Profile::create();
    let outside = folder(&profile, "outside", 1);
    for by_opens in [false, true] {
        let project = folder(&profile, if by_opens { "opens" } else { "handle" }, 1);
        let path = format!(r"{project}\inside");
        std::fs::create_dir(&path).expect("a folder of the test");
        let mut store = DirectoryStore::new();
        let root = store.select(&project, &mut HostFs).expect("the project").id;
        let held = in_place(&path, &outside);
        assert!(told(&project).is_dir(), "the control: the listing is late");
        let listed = listing(by_opens, || store.list(root, root, &mut HostFs));
        assert_eq!(inside(&listed.expect("listed")).1, NodeKind::Blocked);
        drop(held);
        std::fs::remove_dir(&path).expect("removed");
    }
}
