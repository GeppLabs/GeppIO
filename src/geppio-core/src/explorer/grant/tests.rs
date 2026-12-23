//! What the root-only copy holds: the root's node alone, however much the grant listed.

use std::collections::BTreeMap;

use geppio_fs::name::ListedName;

use super::*;
use crate::explorer::listing::{Stat, StatKind};
use crate::explorer::{FileId, NodeKind};

/// An in-memory volume `C:\`: each path's kind, its identity (fixed at creation) and, for a
/// folder, its names in creation order.
struct Volume(BTreeMap<String, (StatKind, FileId, Vec<String>)>);

/// The identity of the `count`-th entry made.
fn identity(count: u64) -> FileId {
    FileId {
        volume: 7,
        index: count,
        created: 1000 * count,
    }
}

impl Volume {
    fn with(entries: &[(&str, StatKind)]) -> Self {
        let mut volume = BTreeMap::new();
        volume.insert(
            r"C:\".to_owned(),
            (StatKind::Directory, identity(0), Vec::new()),
        );
        for (count, (path, kind)) in (1..).zip(entries) {
            let (parent, name) = path.rsplit_once('\\').expect("a path below the volume");
            let parent = if parent.len() == 2 {
                format!(r"{parent}\")
            } else {
                parent.to_owned()
            };
            let (_, _, names) = volume.get_mut(&parent).expect("the entry's folder");
            names.push(name.to_owned());
            volume.insert((*path).to_owned(), (*kind, identity(count), Vec::new()));
        }
        Self(volume)
    }
}

impl ExplorerFs for Volume {
    type Dir = std::vec::IntoIter<String>;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        let (kind, identity, _) = self.0.get(path).ok_or(ExplorerError::Unavailable)?;
        Ok(Stat {
            kind: *kind,
            links: 1,
            identity: *identity,
        })
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        self.0
            .get(path)
            .map(|_| path.to_owned())
            .ok_or(ExplorerError::Unavailable)
    }
    fn open_dir(&mut self, path: &str, _: FileId) -> Result<Self::Dir, ExplorerError> {
        match self.0.get(path) {
            Some((StatKind::Directory, _, names)) => Ok(names.clone().into_iter()),
            _ => Err(ExplorerError::Unavailable),
        }
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        dir.next().map(|name| Ok(ListedName::Text(name)))
    }
}

#[test]
fn a_root_grant_holds_the_root_alone_however_much_the_grant_listed() {
    let mut volume = Volume::with(&[
        (r"C:\p", StatKind::Directory),
        (r"C:\p\src", StatKind::Directory),
        (r"C:\p\src\main.rs", StatKind::File),
        (r"C:\p\src\lib.rs", StatKind::File),
        (r"C:\p\docs", StatKind::Directory),
        (r"C:\p\docs\a.md", StatKind::File),
        (r"C:\p\a.txt", StatKind::File),
    ]);
    let mut store = DirectoryStore::new();
    assert_eq!(store.root_grant().0.retained(), 0, "no root, no node");
    let root = store.select(r"C:\p", &mut volume).expect("root").id;
    assert_eq!(store.root_grant().0.retained(), 1);
    // Every folder listed, twice: the grant holds the whole tree, the copy its root.
    for _ in 0..2 {
        let listed = store.list(root, root, &mut volume).expect("listing");
        for folder in listed
            .iter()
            .filter(|node| node.kind == NodeKind::Directory)
        {
            store.list(root, folder.id, &mut volume).expect("listing");
        }
    }
    assert_eq!(store.retained(), 7);
    let copy = store.root_grant();
    assert_eq!(copy.0.retained(), 1);
    assert_eq!(copy.0.snapshot().map(|node| node.id), Some(root));
    assert_eq!(copy.folder(root, &mut volume).as_deref(), Ok(r"C:\p"));
    assert_eq!(copy.generation(), store.generation());
    store.revoke();
    assert_eq!(
        store.root_grant().0.retained(),
        0,
        "a revoked grant, no node"
    );
}
