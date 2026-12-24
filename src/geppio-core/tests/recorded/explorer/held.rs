//! What the grant holds: paths and identity chains built when an operation asks, which are
//! the ones that were frozen when each node was listed; ids that answer only while their
//! folder lists the same object; one listing for the grant and the session. [`Watched`] keeps
//! its own table of what the grant should hold, from the volume alone.

use std::collections::BTreeMap;
use std::sync::Arc;

use geppio_core::explorer::limits::NODE_BYTES;
use geppio_core::explorer::session::ExplorerSession;
use geppio_core::explorer::store::DirectoryStore;
use geppio_core::explorer::{ExplorerError, FileId, Listed, Mutation, NodeId, NodeKind};

use super::fake::{Bridge, FakeFs, FakeKind, units};
use crate::common::object;

/// What the test froze of a node when it was listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frozen {
    pub name: String,
    pub path: String,
    pub chain: String,
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
}

/// A grant over a volume, with the test's own table of what it should hold.
pub struct Watched {
    pub fs: FakeFs,
    pub store: DirectoryStore,
    pub root: NodeId,
    pub table: BTreeMap<NodeId, Frozen>,
    /// The last id that a listing gave to something.
    last: NodeId,
}

/// A small project, `C:\p`, for the tests that need some nodes at some depths.
pub const PROJECT: [(&str, FakeKind); 8] = [
    (r"C:\p", FakeKind::Directory),
    (r"C:\p\a", FakeKind::Directory),
    (r"C:\p\a\inner", FakeKind::Directory),
    (r"C:\p\a\inner\deep.txt", FakeKind::File),
    (r"C:\p\a\one.txt", FakeKind::File),
    (r"C:\p\b", FakeKind::Directory),
    (r"C:\p\b\two.txt", FakeKind::File),
    (r"C:\p\c.txt", FakeKind::File),
];

/// The path of the entry `name` of the folder at `folder`.
fn inside(folder: &str, name: &str) -> String {
    format!("{}\\{name}", folder.trim_end_matches('\\'))
}

impl Watched {
    /// The volume's `entries` with `C:\p`, the first of them, selected and nothing listed.
    pub fn new(entries: &[(&str, FakeKind)]) -> Self {
        Self::rooted(r"C:\p", "p", entries)
    }

    /// The volume's `entries` with the folder at `path`, whose own name is `name`, selected and
    /// nothing listed.
    pub fn rooted(path: &str, name: &str, entries: &[(&str, FakeKind)]) -> Self {
        let mut fs = FakeFs::new();
        for (path, kind) in entries {
            fs.create(units(path), *kind, 1);
        }
        let mut store = DirectoryStore::new();
        let root = store.select(path, &mut fs).expect("the root").id;
        let mut watched = Self {
            fs,
            store,
            root,
            table: BTreeMap::new(),
            last: root,
        };
        let volume = watched.identity(r"C:\");
        let chain = if path == r"C:\" {
            volume
        } else {
            format!("{}/{volume}", watched.identity(path))
        };
        let frozen = Frozen {
            name: name.to_owned(),
            path: path.to_owned(),
            chain,
            kind: NodeKind::Directory,
            parent: None,
        };
        watched.table.insert(root, frozen);
        watched.check();
        watched
    }

    /// The identity of the object at `path` now, as a chain records it.
    pub fn identity(&self, path: &str) -> String {
        self.fs.entries[&units(path)].identity().to_string()
    }

    /// Whether something is at `path`.
    pub fn is_there(&self, path: &str) -> bool {
        self.fs.entries.contains_key(&units(path))
    }

    pub fn change(&mut self, op: &str, path: &str) {
        let change = object([("op", op.into()), ("path", path.into())]);
        self.fs.apply(&change);
    }

    /// The held node whose path was frozen as `path`.
    pub fn id(&self, path: &str) -> NodeId {
        let found = self.table.iter().find(|(_, node)| node.path == path);
        *found.expect("a held path").0
    }

    /// The entries of the folder at `path`, node `folder`, as they are on the volume now.
    pub fn on_disk(&self, folder: NodeId, path: &str) -> BTreeMap<String, Frozen> {
        let above = &self.table[&folder].chain;
        let entry = |name: &Vec<u16>| {
            let name = String::from_utf16(name).expect("a name");
            let path = inside(path, &name);
            let entry = &self.fs.entries[&units(&path)];
            let refused = self.fs.refused.contains(&units(&path));
            let own = if refused {
                FileId::UNTOLD.to_string()
            } else {
                self.identity(&path)
            };
            let kind = match entry.kind {
                _ if refused => NodeKind::Unavailable,
                FakeKind::Directory => NodeKind::Directory,
                FakeKind::File if entry.links == 1 => NodeKind::File,
                _ => NodeKind::Blocked,
            };
            let frozen = Frozen {
                name: name.clone(),
                chain: format!("{own}/{above}"),
                path,
                kind,
                parent: Some(folder),
            };
            (name, frozen)
        };
        let names = &self.fs.entries[&units(path)].children;
        names.iter().map(entry).collect()
    }

    /// Lists the folder at `path` ([`Self::holds`]).
    pub fn list(&mut self, path: &str) -> Arc<Listed> {
        self.try_list(path).expect("a listing")
    }

    /// Lists the folder at `path` unless the grant refuses, which changes nothing.
    pub fn try_list(&mut self, path: &str) -> Result<Arc<Listed>, ExplorerError> {
        let folder = self.id(path);
        let listed = self.store.list(self.root, folder, &mut self.fs)?;
        self.holds(folder, &listed, &self.on_disk(folder, path));
        Ok(listed)
    }

    /// The grant listed folder `folder`, which held `on_disk` when it was read: the answer is
    /// that, a node keeps its id exactly when it is the same object under the same name, a new one
    /// has an id that nothing had before, and the table is what the grant holds from now on.
    pub fn holds(&mut self, folder: NodeId, listed: &Listed, on_disk: &BTreeMap<String, Frozen>) {
        assert_eq!(listed.len(), on_disk.len(), "{on_disk:?}");
        for (id, held) in self.table.iter().filter(|(_, n)| n.parent == Some(folder)) {
            let same = on_disk.get(&held.name) == Some(held);
            assert_eq!(listed.position(*id).is_some(), same, "{held:?}");
        }
        self.table
            .retain(|id, node| node.parent != Some(folder) || listed.position(*id).is_some());
        loop {
            let held: Vec<NodeId> = self.table.keys().copied().collect();
            let stays = |node: &Frozen| node.parent.is_none_or(|parent| held.contains(&parent));
            self.table.retain(|_, node| stays(node));
            if self.table.len() == held.len() {
                break;
            }
        }
        let last = self.last;
        for node in listed.iter() {
            let frozen = &on_disk[node.name.as_str()];
            assert_eq!(node.kind, frozen.kind, "{frozen:?}");
            let held = self.table.insert(node.id, frozen.clone());
            assert!(
                held.is_some() || node.id > last,
                "{:?} was another's",
                node.id
            );
            self.last = self.last.max(node.id);
        }
        self.check();
    }

    /// Every id up to past the last one issued answers what the table froze, or nothing when
    /// the table does not hold it; the grant's own counts agree, and its bytes are the root's
    /// path and chain and each node's name and fixed part, at any depth.
    pub fn check(&self) {
        assert_eq!(self.store.counts_agree(), Ok(()));
        assert_eq!(self.store.retained(), self.table.len());
        let root = &self.table[&self.root];
        let names = self.table.values().map(|node| node.name.len() + NODE_BYTES);
        let bytes = root.path.len() + root.chain.len() + names.sum::<usize>();
        assert_eq!(self.store.held_bytes(), bytes);
        let last = self.table.keys().next_back().expect("the root").0;
        for id in (0..=last + 3).map(NodeId) {
            assert_eq!(self.answer(id).as_ref(), self.table.get(&id), "{id:?}");
        }
    }

    /// What the grant answers of `id` through the targets it resolves: a folder's own path
    /// and chain, or a file's with those of its folder, which the table must hold. Of a
    /// node that is neither it answers no path: only that it is held.
    pub fn answer(&self, id: NodeId) -> Option<Frozen> {
        let target = |operation| {
            self.store
                .mutation_target(self.root, id, operation, "another-name.txt")
        };
        let table = self.table.get(&id);
        match (target(Mutation::CreateFile), target(Mutation::RenameFile)) {
            (Ok(folder), Err(ExplorerError::Unsupported)) => Some(Frozen {
                name: table.map(|node| node.name.clone()).unwrap_or_default(),
                path: folder.parent,
                chain: folder.parent_chain,
                kind: NodeKind::Directory,
                parent: table.and_then(|node| node.parent),
            }),
            (Err(ExplorerError::Unsupported), Ok(file)) => {
                let folder = &self.table[&file.parent_id];
                assert_eq!(file.parent, folder.path);
                assert_eq!(file.parent_chain, folder.chain);
                let source = file.source.expect("the file's evidence");
                Some(Frozen {
                    name: table.map(|node| node.name.clone()).unwrap_or_default(),
                    path: source.path,
                    chain: source.chain,
                    kind: NodeKind::File,
                    parent: Some(file.parent_id),
                })
            }
            (Err(ExplorerError::Unsupported), Err(ExplorerError::Unsupported)) => {
                let kind = table.map(|node| node.kind);
                let neither = [NodeKind::Blocked, NodeKind::Unavailable];
                assert!(kind.is_some_and(|kind| neither.contains(&kind)), "{kind:?}");
                table.cloned()
            }
            // The deepest folder that is held takes nothing.
            (Err(ExplorerError::Depth), Err(ExplorerError::Unsupported)) => {
                let kind = table.map(|node| node.kind);
                assert_eq!(kind, Some(NodeKind::Directory), "{id:?}");
                table.cloned()
            }
            (create, rename) => {
                assert_eq!(create.map(|_| ()), Err(ExplorerError::Stale), "{id:?}");
                assert_eq!(rename.map(|_| ()), Err(ExplorerError::Stale), "{id:?}");
                None
            }
        }
    }

    /// The path the grant opens for `path`'s node, or its refusal.
    pub fn file(&mut self, path: &str) -> Result<String, ExplorerError> {
        let id = self.id(path);
        self.store.file(self.root, id, &mut self.fs)
    }
}

/// A folder that goes on, one that does not and a file at each of twelve levels: every path
/// and chain built is the one frozen when the node was listed. What then changes on disk
/// changes none of them, and only refuses.
#[test]
fn a_node_s_path_and_chain_are_built_as_they_were_frozen() {
    // A name with a letter outside ASCII, whose length differs in each encoding.
    let level_name = |level: usize| format!("caf\u{e9} {level}");
    let mut watched = Watched::new(&PROJECT[..1]);
    let mut folder = r"C:\p".to_owned();
    for level in 0..12 {
        for (name, kind) in [
            (level_name(level), FakeKind::Directory),
            (format!("side-{level}"), FakeKind::Directory),
            (format!("f{level}.txt"), FakeKind::File),
        ] {
            watched.fs.create(units(&inside(&folder, &name)), kind, 1);
        }
        watched.list(&folder);
        folder = inside(&folder, &level_name(level));
    }
    assert_eq!(watched.table.len(), 1 + 12 * 3);
    let deepest = watched.id(&folder);
    assert_eq!(watched.table[&deepest].path, folder);
    assert_eq!(watched.table[&deepest].chain.split('/').count(), 1 + 1 + 12);

    // A folder halfway is another one on disk, and an entry is gone; nothing is listed again.
    let first = inside(r"C:\p", &level_name(0));
    let second = inside(&first, &level_name(1));
    let (high, low) = (inside(&first, "f1.txt"), inside(&second, "f2.txt"));
    assert_eq!(watched.file(&high).as_ref(), Ok(&high));
    assert_eq!(watched.file(&low).as_ref(), Ok(&low));
    watched.fs.renumber(&second);
    watched.change("remove", r"C:\p\f0.txt");
    watched.check();
    assert_eq!(watched.file(&high).as_ref(), Ok(&high));
    assert_eq!(watched.file(&low), Err(ExplorerError::Stale));
    assert_eq!(
        watched.file(r"C:\p\f0.txt"),
        Err(ExplorerError::Unavailable)
    );
}

/// A volume's root already ends with the separator: what it holds has one, not two.
#[test]
fn a_node_below_a_volume_s_root_has_its_path() {
    let entries = [
        (r"C:\d", FakeKind::Directory),
        (r"C:\d\y.txt", FakeKind::File),
        (r"C:\x.txt", FakeKind::File),
    ];
    let mut watched = Watched::rooted(r"C:\", "", &entries);
    watched.list(r"C:\");
    watched.list(r"C:\d");
    for path in [r"C:\x.txt", r"C:\d\y.txt"] {
        assert_eq!(watched.file(path).as_deref(), Ok(path));
    }
    let target = watched
        .store
        .mutation_target(watched.root, watched.root, Mutation::CreateFile, "new.txt")
        .expect("a target");
    assert_eq!(target.destination, r"C:\new.txt");
}

/// A folder of the same names costs the same bytes at any depth, so a budget that one takes
/// whole the other takes too; a byte less refuses both.
#[test]
fn a_node_s_bytes_do_not_grow_with_its_depth() {
    let levels: Vec<String> = (0..10).map(|n| format!("a-long-folder-name-{n}")).collect();
    let bytes_at = |depth: usize, room: Option<usize>| {
        let mut watched = Watched::new(&PROJECT[..1]);
        let mut folder = r"C:\p".to_owned();
        for name in &levels[..depth] {
            let below = inside(&folder, name);
            watched.fs.create(units(&below), FakeKind::Directory, 1);
            watched.list(&folder);
            folder = below;
        }
        for n in 0..50 {
            let path = units(&inside(&folder, &format!("f{n:02}.txt")));
            watched.fs.create(path, FakeKind::File, 1);
        }
        let before = watched.store.held_bytes();
        if let Some(room) = room {
            watched.store = watched.store.with_byte_budget(before + room);
        }
        let id = watched.id(&folder);
        let listed = watched.store.list(watched.root, id, &mut watched.fs);
        listed.map(|_| watched.store.held_bytes() - before)
    };
    let shallow = bytes_at(0, None).expect("listed");
    assert_eq!(shallow, 50 * ("f00.txt".len() + NODE_BYTES));
    for depth in [0, 10] {
        assert_eq!(bytes_at(depth, Some(shallow)), Ok(shallow));
        let refused = bytes_at(depth, Some(shallow - 1));
        assert_eq!(refused, Err(ExplorerError::Size));
    }
}

/// Folders listed in turn, whose ids alternate, that lose entries from the middle, the end and
/// the start of what they listed first: each id answers while the folder that got it lists it,
/// and never again after, whatever the neighbouring ids belong to.
#[test]
fn an_id_is_answered_only_while_its_folder_lists_it() {
    let mut watched = Watched::new(&PROJECT);
    let create = |watched: &mut Watched, folder: &str, name: &str| {
        let path = units(&format!(r"C:\p\{folder}\{name}"));
        watched.fs.create(path, FakeKind::File, 1);
    };
    for folder in ["a", "b"] {
        for n in 0..5 {
            create(&mut watched, folder, &format!("m{n}.txt"));
        }
    }
    for path in [r"C:\p", r"C:\p\a", r"C:\p\b", r"C:\p\a\inner"] {
        watched.list(path);
    }
    for round in 0..4 {
        for folder in ["a", "b"] {
            create(&mut watched, folder, &format!("new-{round}.txt"));
            watched.list(&format!(r"C:\p\{folder}"));
        }
    }
    // `m0` to `m4` took consecutive ids: a middle one goes, then the ends. Others take their
    // names, and their neighbours keep their ids (`Watched::list`).
    for name in ["m2.txt", "m4.txt", "m0.txt", "new-1.txt", "new-3.txt"] {
        for folder in [r"C:\p\a", r"C:\p\b"] {
            let path = inside(folder, name);
            let id = watched.id(&path);
            watched.change("remove", &path);
            watched.list(folder);
            watched.change("file", &path);
            watched.list(folder);
            assert_ne!(watched.id(&path), id, "another file, another id");
        }
    }
    // A revocation ends every id; a new selection reuses none.
    let last = watched.table.keys().next_back().copied();
    let root = watched
        .store
        .select(r"C:\p", &mut watched.fs)
        .expect("the root");
    assert!(Some(root.id) > last);
    for &id in watched.table.keys() {
        let old = watched.store.file(root.id, id, &mut watched.fs);
        assert_eq!(old, Err(ExplorerError::Stale));
    }
}

/// A file the application replaced is held as the one there now, under the same id: it opens,
/// the listing is still the one shared, and its folder listed again finds it unchanged. Twice:
/// the second write replaces the file the first one left.
#[test]
fn a_file_the_application_replaced_opens_under_the_same_id() {
    let mut watched = Watched::new(&PROJECT);
    watched.list(r"C:\p");
    let listed = watched.list(r"C:\p\a");
    let path = r"C:\p\a\one.txt";
    let id = watched.id(path);
    let above = watched.table[&watched.id(r"C:\p\a")].chain.clone();
    for _ in 0..2 {
        let before = watched.table[&id].chain.clone();
        watched.change("replace", path);
        let refused = watched.store.file(watched.root, id, &mut watched.fs);
        assert_eq!(refused, Err(ExplorerError::Stale), "nobody told it yet");
        let after = format!("{}/{above}", watched.identity(path));
        assert!(watched.store.file_replaced(path, &before, &after));
        watched.table.get_mut(&id).expect("held").chain = after;
        watched.check();
        let opens = watched.store.file(watched.root, id, &mut watched.fs);
        assert_eq!(opens.as_deref(), Ok(path));
    }
    assert!(Arc::ptr_eq(&listed, &watched.list(r"C:\p\a")), "unchanged");
}

/// What is told of anything but the file held, in its folder and under its name, changes
/// nothing: neither the path alone nor the identity alone is enough.
#[test]
fn only_the_very_file_that_was_replaced_takes_a_new_identity() {
    let mut watched = Watched::new(&PROJECT);
    // Listed as a blocked entry, which never opens.
    watched
        .fs
        .create(units(r"C:\p\b\linked.txt"), FakeKind::File, 2);
    for path in [r"C:\p", r"C:\p\a", r"C:\p\a\inner"] {
        watched.list(path);
    }
    let chain = |path: &str| watched.table[&watched.id(path)].chain.clone();
    let one = r"C:\p\a\one.txt";
    let (before, folder, other) = (chain(one), chain(r"C:\p\a"), chain(r"C:\p\b"));
    let (root, own) = (chain(r"C:\p"), "7:99:99000");
    let after = format!("{own}/{folder}");
    let file = before.split('/').next().expect("the file's own identity");
    let same_index = format!("{file}1/{folder}");
    let another = format!("7:98:98000/{folder}");
    let elsewhere = format!("{file}/{other}");
    let above = folder.split('/').next().expect("the folder's own identity");
    let old_root = format!("{file}/{above}/7:98:98000/7:1:1000");
    let told: [(&str, &str, &str, String); 15] = [
        ("another file was replaced", one, &another, after.clone()),
        (
            "only its creation time differs",
            one,
            &same_index,
            after.clone(),
        ),
        (
            "another name in the folder",
            r"C:\p\a\two.txt",
            &before,
            after.clone(),
        ),
        (
            "the same name elsewhere",
            r"C:\p\b\one.txt",
            &before,
            after.clone(),
        ),
        (
            "a file of another folder",
            one,
            &before,
            format!("{own}/{other}"),
        ),
        (
            "its folder was replaced",
            one,
            &elsewhere,
            format!("{own}/{other}"),
        ),
        (
            "the same file under another root",
            r"D:\p\a\one.txt",
            &before,
            after.clone(),
        ),
        (
            "the project's folder was replaced",
            one,
            &old_root,
            format!("{own}/{above}/7:98:98000/7:1:1000"),
        ),
        ("no folder", one, &before, own.to_owned()),
        (
            "one more folder",
            one,
            &before,
            format!("{own}/{own}/{folder}"),
        ),
        (
            "a second spelling",
            one,
            &before,
            format!("7:099:99000/{folder}"),
        ),
        ("a folder", r"C:\p\a", &folder, format!("{own}/{root}")),
        ("the root", r"C:\p", &root, format!("{own}/7:1:1000")),
        ("no file before", one, "", after.clone()),
        ("no file now", one, &before, String::new()),
    ];
    for (why, path, before, after) in &told {
        assert!(!watched.store.file_replaced(path, before, after), "{why}");
        watched.check();
    }
    // A blocked entry stays blocked: only a file with one link is ever opened.
    let b = watched.id(r"C:\p\b");
    let listed = watched.store.list(watched.root, b, &mut watched.fs);
    let linked = listed
        .expect("b lists")
        .iter()
        .find(|node| node.name == "linked.txt")
        .cloned();
    assert_eq!(linked.map(|node| node.kind), Some(NodeKind::Blocked));
    let blocked = format!("{}/{other}", watched.identity(r"C:\p\b\linked.txt"));
    let path = r"C:\p\b\linked.txt";
    assert!(
        !watched
            .store
            .file_replaced(path, &blocked, &format!("{own}/{other}"))
    );
    // The control: the same file, told in another case, which names the same file.
    assert!(
        watched
            .store
            .file_replaced(r"C:\P\A\ONE.TXT", &before, &after)
    );
    assert!(
        !watched.store.file_replaced(one, &before, &after),
        "told once"
    );
    // A revoked grant holds nothing to change.
    watched.store.revoke();
    assert!(!watched.store.file_replaced(one, &after, &before));
}

/// A file moved to another folder is held in both until the first is listed again. When the
/// application replaces it, only the node in the folder it was replaced in follows.
#[test]
fn a_file_held_in_two_folders_changes_only_where_it_was_replaced() {
    let mut watched = Watched::new(&PROJECT);
    for path in [r"C:\p", r"C:\p\a"] {
        watched.list(path);
    }
    let (from, to) = (r"C:\p\a\one.txt", r"C:\p\b\one.txt");
    let ino = watched.fs.entries[&units(from)].ino;
    watched.change("remove", from);
    watched.change("file", to);
    let moved = watched.fs.entries.get_mut(&units(to));
    moved.expect("the moved file").renumber(ino);
    watched.list(r"C:\p\b");
    let folder = watched.table[&watched.id(r"C:\p\b")].chain.clone();
    let id = watched.id(to);
    let before = watched.table[&id].chain.clone();
    watched.change("replace", to);
    let after = format!("{}/{folder}", watched.identity(to));
    assert!(watched.store.file_replaced(to, &before, &after));
    watched.table.get_mut(&id).expect("held").chain = after;
    // The node in the first folder is still the file it was, which is not there any more.
    watched.check();
}

/// A volume that has no numbers for its files may give one identity to several of a folder: the
/// replaced one is known among them by its name.
#[test]
fn a_replaced_file_is_known_by_its_name_where_identities_tie() {
    let mut watched = Watched::new(&PROJECT);
    for name in ["first.txt", "second.txt"] {
        let path = units(&format!(r"C:\p\a\{name}"));
        watched.fs.create(path.clone(), FakeKind::File, 1);
        let made = watched.fs.entries.get_mut(&path);
        made.expect("created").renumber(0);
    }
    for path in [r"C:\p", r"C:\p\a"] {
        watched.list(path);
    }
    let path = r"C:\p\a\second.txt";
    let id = watched.id(path);
    let before = watched.table[&id].chain.clone();
    let first = &watched.table[&watched.id(r"C:\p\a\first.txt")];
    assert_eq!(first.chain, before, "nothing but the name tells them apart");
    let (_, folder) = before.split_once('/').expect("a chain");
    let after = format!("7:99:99000/{folder}");
    assert!(watched.store.file_replaced(path, &before, &after));
    watched.table.get_mut(&id).expect("held").chain = after;
    watched.check();
}

/// The replaced file is looked for in the folders on its way alone, whatever else is held.
#[test]
fn a_replaced_file_is_looked_for_on_its_way_alone() {
    let looked = |others: usize| {
        let mut watched = Watched::new(&PROJECT);
        for n in 0..others {
            let path = units(&format!(r"C:\p\b\f{n}"));
            watched.fs.create(path, FakeKind::File, 1);
        }
        for path in [r"C:\p", r"C:\p\b", r"C:\p\a", r"C:\p\a\inner"] {
            watched.list(path);
        }
        let path = r"C:\p\a\inner\deep.txt";
        let before = watched.table[&watched.id(path)].chain.clone();
        let (_, folder) = before.split_once('/').expect("a chain");
        watched.store.take_visited();
        let after = format!("7:99:99000/{folder}");
        assert!(watched.store.file_replaced(path, &before, &after));
        watched.store.take_visited()
    };
    // `a` is the first entry of the root, `inner` the first of `a` and the file the only one of
    // `inner`: folders come before files, in the order of their names.
    assert_eq!(looked(0), 1 + 1 + 1);
    assert_eq!(looked(1_000), looked(0));
}

/// A folder replaced on disk is another node: the old one goes, with its listing, the ones
/// below it and all their ids.
#[test]
fn a_replaced_folder_takes_its_subtree_and_its_ids_with_it() {
    let mut watched = Watched::new(&PROJECT);
    for path in [r"C:\p", r"C:\p\a", r"C:\p\a\inner", r"C:\p\b"] {
        watched.list(path);
    }
    let below = [
        r"C:\p\a",
        r"C:\p\a\one.txt",
        r"C:\p\a\inner",
        r"C:\p\a\inner\deep.txt",
    ]
    .map(|path| watched.id(path));
    let beside = [r"C:\p\b", r"C:\p\b\two.txt", r"C:\p\c.txt"].map(|path| watched.id(path));
    assert_eq!(watched.store.retained(), 8);
    watched.change("replace", r"C:\p\a");
    watched.list(r"C:\p");
    assert_eq!(watched.store.retained(), 5, "p, a, b, two.txt, c.txt");
    assert!(below.iter().all(|id| watched.answer(*id).is_none()));
    assert!(beside.iter().all(|id| watched.answer(*id).is_some()));
    assert!(!below.contains(&watched.id(r"C:\p\a")));
}

/// A folder that another program renamed is another node, though the object is the same: a path
/// is built from the names held, so nothing may stay below the old name. Two folders that
/// exchange their names are two other nodes, and until they are listed again a file held in one
/// is never the other's file of that name.
#[test]
fn a_folder_renamed_on_disk_is_another_node_and_takes_its_subtree() {
    let mut watched = Watched::new(&PROJECT);
    for folder in ["a", "b"] {
        let path = units(&format!(r"C:\p\{folder}\same.txt"));
        watched.fs.create(path, FakeKind::File, 1);
    }
    for path in [r"C:\p", r"C:\p\a", r"C:\p\a\inner", r"C:\p\b"] {
        watched.list(path);
    }
    assert_eq!(watched.store.retained(), 10);
    watched.fs.rename(r"C:\p\a", "between");
    watched.fs.rename(r"C:\p\b", "a");
    watched.fs.rename(r"C:\p\between", "b");
    for folder in ["a", "b"] {
        let path = format!(r"C:\p\{folder}\same.txt");
        assert_eq!(watched.file(&path), Err(ExplorerError::Stale), "{path}");
    }
    let one = watched.file(r"C:\p\a\one.txt");
    assert_eq!(one, Err(ExplorerError::Unavailable));
    let old = [r"C:\p\a", r"C:\p\b", r"C:\p\a\inner\deep.txt"].map(|path| watched.id(path));
    watched.list(r"C:\p");
    assert_eq!(watched.store.retained(), 4, "p, a, b, c.txt");
    assert!(old.iter().all(|id| watched.answer(*id).is_none()));
    watched.list(r"C:\p\b");
    let one = r"C:\p\b\one.txt";
    assert_eq!(watched.file(one).as_deref(), Ok(one));
}

/// A file that gains a second name on disk is the same object but may not be opened any more:
/// it is another, blocked node, and another one again when it loses it.
#[test]
fn an_entry_whose_kind_changes_is_another_node() {
    let mut watched = Watched::new(&PROJECT);
    let path = r"C:\p\c.txt";
    watched.list(r"C:\p");
    let mut ids = vec![watched.id(path)];
    for (links, kind) in [(2, NodeKind::Blocked), (1, NodeKind::File)] {
        let entry = watched.fs.entries.get_mut(&units(path)).expect("the file");
        entry.links = links;
        watched.list(r"C:\p");
        let id = watched.id(path);
        assert_eq!(watched.table[&id].kind, kind);
        assert!(!ids.contains(&id), "{ids:?}");
        ids.push(id);
    }
}

/// A folder that becomes another one while it is listed, partway or at the end, is stale: what
/// was read of it joins nothing, and everything held stays as it was.
#[test]
fn a_folder_replaced_while_it_lists_is_stale_and_changes_nothing() {
    let folder = r"C:\p\a";
    for call in [1, 3] {
        let mut watched = Watched::new(&PROJECT);
        for path in [r"C:\p", folder, r"C:\p\a\inner"] {
            watched.list(path);
        }
        let held = watched.list(folder);
        watched
            .fs
            .create(units(r"C:\p\a\zz.txt"), FakeKind::File, 1);
        watched.fs.pages.clear();
        watched.fs.replace_at = Some((call, folder));
        let (id, own) = (watched.id(folder), watched.fs.entries[&units(folder)].ino);
        let listed = watched
            .store
            .list_in_pages(watched.root, id, 1, &mut watched.fs);
        assert_eq!(listed, Err(ExplorerError::Stale));
        assert_eq!(watched.fs.pages, [1, 2, 3], "it was read to its end");
        watched.check();
        // The folder that was held is back, without the new file: its listing is the one held.
        watched.change("remove", r"C:\p\a\zz.txt");
        let entry = watched.fs.entries.get_mut(&units(folder));
        entry.expect("the folder").renumber(own);
        assert!(Arc::ptr_eq(&held, &watched.list(folder)));
    }
}

/// A folder listed again with a difference elsewhere keeps its unchanged children's ids and
/// everything held below them, though its listing is another one.
#[test]
fn a_kept_child_keeps_its_id_and_what_is_held_below_it() {
    let mut watched = Watched::new(&PROJECT);
    let first = watched.list(r"C:\p");
    watched.list(r"C:\p\a");
    let inner = watched.list(r"C:\p\a\inner");
    let before = watched.table.clone();
    watched.change("file", r"C:\p\aa.txt");
    watched.change("remove", r"C:\p\c.txt");
    let second = watched.list(r"C:\p");
    assert!(!Arc::ptr_eq(&first, &second));
    let gone: Vec<&str> = before
        .iter()
        .filter(|(id, _)| !watched.table.contains_key(*id))
        .map(|(_, node)| node.path.as_str())
        .collect();
    assert_eq!(gone, [r"C:\p\c.txt"]);
    assert!(Arc::ptr_eq(&inner, &watched.list(r"C:\p\a\inner")));
}

/// The session shows the very listing the grant holds, after a first listing, an unchanged
/// refresh, which keeps it, and a changed one.
#[test]
fn the_grant_and_the_session_share_one_listing() {
    let mut fs = FakeFs::new();
    for (path, kind) in PROJECT {
        fs.create(units(path), kind, 1);
    }
    let mut bridge = Bridge {
        store: DirectoryStore::new(),
        fs,
        pick: Some(r"C:\p".to_owned()),
    };
    let mut session = ExplorerSession::new();
    session.select(&mut bridge);
    let root = session.root().expect("the root").id;
    let a = session.children(root).expect("listed")[0].id;
    session.toggle(a, NodeKind::Directory, &mut bridge);
    let shared = |session: &ExplorerSession, bridge: &mut Bridge| {
        [root, a].map(|folder| {
            let shown = session.listing(folder).expect("listed");
            let held = bridge.store.list(root, folder, &mut bridge.fs);
            assert!(Arc::ptr_eq(&shown, &held.expect("listed")), "{folder:?}");
            shown
        })
    };
    let first = shared(&session, &mut bridge);
    session.refresh(&mut bridge);
    let second = shared(&session, &mut bridge);
    assert!(Arc::ptr_eq(&first[0], &second[0]) && Arc::ptr_eq(&first[1], &second[1]));
    bridge
        .fs
        .create(units(r"C:\p\a\three.txt"), FakeKind::File, 1);
    session.refresh(&mut bridge);
    let third = shared(&session, &mut bridge);
    assert!(Arc::ptr_eq(&first[0], &third[0]) && !Arc::ptr_eq(&first[1], &third[1]));
}
