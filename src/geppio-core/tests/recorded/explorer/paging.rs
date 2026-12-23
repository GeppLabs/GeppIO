//! A listing in pages (`cases/explorer.json`, section `pages`): what the host's page hook is
//! told, and a listing it stops, which changes no held node or id; and the session after a
//! stopped listing: a folder listed for the first time stays collapsed, a refresh keeps the
//! folders it finished, a new root shows collapsed, a write's folder is not listed again.

use std::collections::HashMap;
use std::sync::Arc;

use geppio_core::explorer::listing::Stat;
use geppio_core::explorer::session::{ExplorerBridge, ExplorerSession};
use geppio_core::explorer::store::{DirectoryStore, ExplorerFs, Flow};
use geppio_core::explorer::write::{self, Receipt};
use geppio_core::explorer::{
    Changed, ExplorerError, ExplorerNode, FileId, Listed, Mutation, NodeId, NodeKind,
};
use geppio_fs::name::ListedName;

use super::fake::{Bridge, FakeFs, FakeKind, units};
use super::{agree, grant, listed, node_json, refusal_json, with_bytes};
use crate::common::json::Json;
use crate::common::{Cases, EXACT, array, count, get, object, pt, text};

#[test]
fn explorer_pages_match_the_recorded_results() {
    let cases = Cases::load("explorer");
    let mut golden = cases.golden("pages", EXACT);
    for case in cases.section("pages") {
        let page = get(&case, "page").as_f64().expect("a page size") as usize;
        let (mut fs, mut store) = (FakeFs::new(), grant(&case));
        let mut root: Option<ExplorerNode> = None;
        // Every folder listed so far, by name (the cases' names are unique).
        let mut known: HashMap<String, NodeId> = HashMap::new();
        let mut observed = Vec::new();
        for step in array(&case, "steps") {
            let outcome = match text(step, "op") {
                "fs" => {
                    fs.apply(get(step, "change"));
                    Json::Null
                }
                "select" => {
                    let selected = store.select(text(step, "path"), &mut fs);
                    root = selected.clone().ok();
                    let expected = selected.map_or_else(refusal_json, |root| {
                        object([("ok", true.into()), ("root", node_json(&root))])
                    });
                    object([("expected", expected), ("nodes", count(store.retained()))])
                }
                "list" => {
                    let root = root.as_ref().expect("a selected root").id;
                    let name = text(step, "name");
                    let folder = if name.is_empty() {
                        root
                    } else {
                        *known.get(name).expect("a folder listed before")
                    };
                    fs.pages.clear();
                    fs.stop_at = step
                        .get("stopAt")
                        .and_then(Json::as_f64)
                        .map(|n| n as usize);
                    let result = store.list_in_pages(root, folder, page, &mut fs);
                    if let Ok(children) = &result {
                        known.extend(children.iter().map(|c| (c.name.to_string(), c.id)));
                    }
                    let calls = fs.pages.iter().map(|n| count(*n)).collect();
                    object([
                        ("calls", Json::Array(calls)),
                        ("expected", listed(result)),
                        ("nodes", count(store.retained())),
                    ])
                }
                other => panic!("unknown pages step {other}"),
            };
            let outcome = if outcome.is_null() {
                outcome
            } else {
                with_bytes(&case, &store, outcome)
            };
            observed.push(outcome);
            agree(&store, &case, step);
        }
        golden.record(&case, Json::Array(observed));
    }
    golden.finish();
}

/// The hook is told after each page and after the last shorter one; a stop at any call
/// refuses the listing as stopped, and the grant holds no node more. The page is 512 entries.
#[test]
fn a_listing_tells_every_page_and_a_stop_changes_nothing() {
    assert_eq!(geppio_core::explorer::limits::PAGE, 512);
    for (entries, page, told) in [
        (0, 4, vec![]),
        (3, 4, vec![3]),
        (4, 4, vec![4]),
        (9, 4, vec![4, 8, 9]),
        (5, 1, vec![1, 2, 3, 4, 5]),
        (5, 0, vec![1, 2, 3, 4, 5]),
    ] {
        let mut fs = FakeFs::new();
        fs.create(units(r"C:\p"), FakeKind::Directory, 1);
        for i in 0..entries {
            fs.create(units(&format!(r"C:\p\f{i}")), FakeKind::File, 1);
        }
        let mut store = DirectoryStore::new();
        let root = store.select(r"C:\p", &mut fs).expect("root").id;
        let children = store.list_in_pages(root, root, page, &mut fs);
        assert_eq!(
            children.map(|c| c.len()),
            Ok(entries),
            "{entries} in {page}"
        );
        assert_eq!(fs.pages, told, "{entries} in pages of {page}");
        for stop in 1..=told.len() {
            let mut stopped = DirectoryStore::new();
            let root = stopped.select(r"C:\p", &mut fs).expect("root").id;
            fs.pages.clear();
            fs.stop_at = Some(stop);
            assert_eq!(
                stopped.list_in_pages(root, root, page, &mut fs),
                Err(ExplorerError::Canceled)
            );
            assert_eq!(fs.pages, told[..stop], "told up to the stop");
            assert_eq!(stopped.retained(), 1, "only the root is held");
            fs.stop_at = None;
        }
    }
}

/// A volume with `C:\p` holding the folders `a`, `b` and `c` and `p.txt`, each folder with
/// `files` files.
fn project(files: usize) -> Bridge {
    let mut fs = FakeFs::new();
    fs.create(units(r"C:\p"), FakeKind::Directory, 1);
    for folder in ["a", "b", "c"] {
        let path = format!(r"C:\p\{folder}");
        fs.create(units(&path), FakeKind::Directory, 1);
        for i in 0..files {
            fs.create(units(&format!(r"{path}\f{i}.txt")), FakeKind::File, 1);
        }
    }
    fs.create(units(r"C:\p\p.txt"), FakeKind::File, 1);
    Bridge {
        store: DirectoryStore::new(),
        fs,
        pick: Some(r"C:\p".to_owned()),
    }
}

fn folder(session: &ExplorerSession, name: &str) -> NodeId {
    let root = session.root().expect("a root").id;
    session
        .children(root)
        .and_then(|nodes| nodes.iter().find(|node| node.name == name))
        .expect("a folder of the root")
        .id
}

/// Whether the panel says that a listing stopped.
fn says_stopped(session: &ExplorerSession) -> bool {
    session.error().map(|error| error.msg()) == Some(ExplorerError::Canceled.message())
}

#[test]
fn a_stopped_first_listing_leaves_the_folder_collapsed() {
    let mut bridge = project(2);
    let mut session = ExplorerSession::new();
    session.select(&mut bridge);
    let a = folder(&session, "a");
    let (revision, disk) = (session.revision(), session.disk_version());
    // The next call of the hook stops: `a`'s listing, at its only page.
    bridge.fs.stop_at = Some(bridge.fs.pages.len() + 1);
    session.toggle(a, NodeKind::Directory, &mut bridge);
    assert!(!session.is_expanded(a));
    assert_eq!(session.children(a), None);
    assert_eq!(session.error_of(a), None, "no refusal shows under it");
    assert!(says_stopped(&session));
    assert_eq!(
        pt(ExplorerError::Canceled.message()),
        "Listagem interrompida."
    );
    assert_eq!(
        (session.revision(), session.disk_version()),
        (revision, disk)
    );
    // Listed again, it opens, and the message that it stopped goes.
    bridge.fs.stop_at = None;
    session.toggle(a, NodeKind::Directory, &mut bridge);
    assert!(session.is_expanded(a));
    assert_eq!(session.children(a).map(<[_]>::len), Some(2));
    assert_eq!(session.error(), None);
}

#[test]
fn a_refresh_ends_at_its_stopped_listing_and_keeps_what_it_finished() {
    let mut bridge = project(1);
    let mut session = ExplorerSession::new();
    session.select(&mut bridge);
    let ids: Vec<NodeId> = ["a", "b", "c"]
        .iter()
        .map(|name| folder(&session, name))
        .collect();
    for id in &ids {
        session.toggle(*id, NodeKind::Directory, &mut bridge);
    }
    // One file more in every folder; the refresh lists the root and `a`, then the hook stops
    // `b`'s listing at its only page.
    for path in [
        r"C:\p\new.txt",
        r"C:\p\a\new.txt",
        r"C:\p\b\new.txt",
        r"C:\p\c\new.txt",
    ] {
        bridge.fs.create(units(path), FakeKind::File, 1);
    }
    bridge.fs.stop_at = Some(bridge.fs.pages.len() + 3);
    session.refresh(&mut bridge);
    let names = |session: &ExplorerSession, id: NodeId| -> Vec<String> {
        let nodes = session.children(id).unwrap_or_default();
        nodes.iter().map(|node| node.name.to_string()).collect()
    };
    let root = session.root().expect("a root").id;
    assert!(names(&session, root).contains(&"new.txt".to_owned()));
    assert_eq!(
        names(&session, ids[0]),
        ["f0.txt", "new.txt"],
        "a was listed"
    );
    assert_eq!(names(&session, ids[1]), ["f0.txt"], "b kept its listing");
    assert_eq!(names(&session, ids[2]), ["f0.txt"], "c was not reached");
    assert!(ids.iter().all(|id| session.is_expanded(*id)));
    assert!(session.errors().next().is_none());
    assert!(says_stopped(&session));
}

#[test]
fn a_stopped_root_listing_shows_the_new_root_collapsed() {
    let mut bridge = project(1);
    let mut session = ExplorerSession::new();
    bridge.fs.stop_at = Some(1);
    session.select(&mut bridge);
    let root = session.root().expect("the new root").id;
    assert!(!session.is_expanded(root));
    assert_eq!(session.children(root), None);
    assert_eq!(session.focus(), Some(root));
    assert!(says_stopped(&session));
}

/// A bridge whose writes are confirmed and whose listings are stopped once `stopped`.
struct Writes {
    listings: HashMap<NodeId, Vec<ExplorerNode>>,
    stopped: bool,
}

impl ExplorerBridge for Writes {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        let root = ExplorerNode {
            id: NodeId(1),
            name: "p".into(),
            kind: NodeKind::Directory,
        };
        Ok(Some(root))
    }
    fn list(&mut self, _: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        if self.stopped {
            return Err(ExplorerError::Canceled);
        }
        self.listings
            .get(&id)
            .cloned()
            .map(Listed::shared)
            .ok_or(ExplorerError::Unavailable)
    }
    fn release(&mut self, _: NodeId) -> Result<(), ExplorerError> {
        Ok(())
    }
    fn mutate(&mut self, operation: Mutation, _: NodeId, _: NodeId, _: &str) -> Receipt {
        Receipt::confirmed(operation, Some(NodeId(9)))
    }
}

#[test]
fn a_write_whose_new_listing_is_stopped_says_the_tree_was_not_updated() {
    let folder = ExplorerNode {
        id: NodeId(2),
        name: "docs".into(),
        kind: NodeKind::Directory,
    };
    let made = ExplorerNode {
        id: NodeId(9),
        name: "made.txt".into(),
        kind: NodeKind::File,
    };
    let mut bridge = Writes {
        listings: HashMap::from([(NodeId(1), vec![folder]), (NodeId(2), vec![made])]),
        stopped: false,
    };
    let mut session = ExplorerSession::new();
    session.select(&mut bridge);
    let (revision, docs) = (session.revision(), NodeId(2));
    // The file is written; the folder's new listing is stopped.
    bridge.stopped = true;
    let created = session.mutate(
        Mutation::CreateFile,
        docs,
        Some(NodeId(1)),
        "made.txt",
        &mut bridge,
    );
    assert_eq!(created, None, "no file to open");
    let notice = session.mutation_notice().expect("the write's notice");
    assert_eq!(notice.msg(), write::TREE_NOT_UPDATED);
    assert!(!session.is_expanded(docs), "the folder is not expanded");
    assert_eq!(session.children(docs), None, "nor listed");
    assert_eq!(session.revision(), revision);
    assert!(says_stopped(&session));
}

/// The fake volume where named entries are gone between the enumeration and their
/// inspection, or where the host was stopped, which it says at the next inspection.
struct Vanishing {
    fs: FakeFs,
    gone: Vec<&'static str>,
    stopped: bool,
}

impl ExplorerFs for Vanishing {
    type Dir = <FakeFs as ExplorerFs>::Dir;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        self.fs.lstat(path)
    }
    fn lstat_entry(
        &mut self,
        _: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        if self.stopped {
            return Err(ExplorerError::Canceled);
        }
        let name = path.rsplit('\\').next().unwrap_or(path);
        if self.gone.contains(&name) {
            return Ok(None);
        }
        self.fs.lstat(path).map(Some)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        self.fs.realpath(path)
    }
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError> {
        self.fs.open_dir(path, expected)
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        self.fs.next_entry(dir)
    }
    fn page(&mut self, listed: usize) -> Flow {
        self.fs.page(listed)
    }
}

/// An entry gone before its inspection is left out of the listing and takes no id; the
/// pages count only the entries admitted. A stop heard at an inspection ends the listing as
/// stopped, never as an entry gone, and changes nothing.
#[test]
fn an_entry_gone_before_its_inspection_is_skipped_and_a_stop_is_not() {
    let mut fs = FakeFs::new();
    fs.create(units(r"C:\p"), FakeKind::Directory, 1);
    for name in ["a", "b", "c"] {
        fs.create(units(&format!(r"C:\p\{name}")), FakeKind::File, 1);
    }
    let mut host = Vanishing {
        fs,
        gone: vec!["b"],
        stopped: false,
    };
    let mut store = DirectoryStore::new();
    let root = store.select(r"C:\p", &mut host).expect("root").id;
    let listed = store
        .list_in_pages(root, root, 1, &mut host)
        .expect("listed");
    let shown: Vec<(&str, NodeId)> = listed.iter().map(|n| (n.name.as_str(), n.id)).collect();
    assert_eq!(shown, [("a", NodeId(2)), ("c", NodeId(3))]);
    assert_eq!(host.fs.pages, [1, 2]);
    assert_eq!(store.retained(), 3);
    host.stopped = true;
    assert_eq!(
        store.list(root, root, &mut host),
        Err(ExplorerError::Canceled)
    );
    assert_eq!(store.retained(), 3, "a stop changes nothing");
}

/// The fake volume, where another folder takes the path of a checked folder at the first
/// question after the check (when the folder last changed), and the right one is back once the
/// path was opened to list.
struct Swapped {
    fs: FakeFs,
    /// The number of the right one, while another stands there.
    own: Option<u64>,
}

impl ExplorerFs for Swapped {
    type Dir = <FakeFs as ExplorerFs>::Dir;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        self.fs.lstat(path)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        self.fs.realpath(path)
    }
    fn changed(&mut self, folder: &str) -> Option<Changed> {
        if self.own.is_none() {
            self.own = Some(self.fs.entries[&units(folder)].ino);
            self.fs.renumber(folder);
        }
        None
    }
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError> {
        let opened = self.fs.open_dir(path, expected);
        let own = self.own.take().expect("another folder stands there");
        let entry = self.fs.entries.get_mut(&units(path));
        entry.expect("the folder").renumber(own);
        opened
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        self.fs.next_entry(dir)
    }
}

/// The host is told which folder to list, the root and one below it: the one that was checked,
/// not what its path leads to by then. So a folder that stands at the path only until it is
/// opened, which no check of the path before or after can see, is refused, and nothing held
/// changes.
#[test]
fn another_folder_at_the_path_while_it_is_opened_is_refused() {
    let Bridge { mut fs, .. } = project(2);
    let mut store = DirectoryStore::new();
    let root = store.select(r"C:\p", &mut fs).expect("root").id;
    let listed = store.list(root, root, &mut fs).expect("listed");
    let a = listed.iter().find(|n| n.name == "a").expect("a").id;
    let held = store.list(root, a, &mut fs).expect("a listed");
    let nodes = store.retained();
    let mut host = Swapped { fs, own: None };
    for folder in [root, a] {
        let refused = store.list(root, folder, &mut host);
        assert_eq!(refused, Err(ExplorerError::Stale));
        assert_eq!(store.retained(), nodes, "a refusal changes nothing");
    }
    let again = store.list(root, a, &mut host.fs).expect("the right folder");
    assert!(Arc::ptr_eq(&again, &held), "the listing held before");
}

/// A listing that names an entry twice (a share or a file system of another program can) is
/// refused as unsupported and changes nothing: on a first listing, and on a listing of a
/// folder whose children and grandchildren are held.
#[test]
fn a_listing_that_names_an_entry_twice_is_refused() {
    let mut fs = FakeFs::new();
    fs.create(units(r"C:\p"), FakeKind::Directory, 1);
    fs.create(units(r"C:\p\a"), FakeKind::File, 1);
    fs.create(units(r"C:\p\sub"), FakeKind::Directory, 1);
    fs.create(units(r"C:\p\sub\x"), FakeKind::File, 1);
    let mut store = DirectoryStore::new();
    let root = store.select(r"C:\p", &mut fs).expect("root").id;
    let listed = store.list(root, root, &mut fs).expect("listed");
    let sub = listed.iter().find(|n| n.name == "sub").expect("sub").id;
    store.list(root, sub, &mut fs).expect("sub listed");
    assert_eq!(store.retained(), 4);
    // The volume now names `a` twice, and `sub` twice.
    let folder = fs.entries.get_mut(&units(r"C:\p")).expect("the folder");
    folder.children.push(units("a"));
    assert_eq!(
        store.list(root, root, &mut fs),
        Err(ExplorerError::Unsupported)
    );
    assert_eq!(store.retained(), 4, "a refusal changes nothing");
    let folder = fs.entries.get_mut(&units(r"C:\p")).expect("the folder");
    folder.children.pop();
    folder.children.push(units("sub"));
    assert_eq!(
        store.list(root, root, &mut fs),
        Err(ExplorerError::Unsupported)
    );
    assert_eq!(store.retained(), 4);
    assert_eq!(
        store.list(root, sub, &mut fs).map(|nodes| nodes.len()),
        Ok(1),
        "the grant still holds sub"
    );
    let mut fresh = DirectoryStore::new();
    let root = fresh.select(r"C:\p", &mut fs).expect("root").id;
    assert_eq!(
        fresh.list(root, root, &mut fs),
        Err(ExplorerError::Unsupported)
    );
    assert_eq!(fresh.retained(), 1);
}
