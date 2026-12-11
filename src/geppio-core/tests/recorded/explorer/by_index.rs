//! The session read by index ([`ExplorerSession::shown_children`] and its siblings) against
//! [`tree::rows`], on every recorded session and on built ones, its revision, and copies of a
//! session sharing their listings.

use geppio_core::explorer::session::{ExplorerSession, find_child};
use geppio_core::explorer::store::DirectoryStore;
use geppio_core::explorer::tree;
use geppio_core::explorer::{ExplorerNode, NodeId, NodeKind};

use super::fake::{Bridge, FakeFs, FakeKind, units};
use crate::common::{Cases, array, get, text};

/// One row as both the walk and [`tree::rows`] describe it: the node, its path, level, parent,
/// position and the number of its siblings.
type Shown = (ExplorerNode, String, usize, Option<NodeId>, usize, usize);

fn rows_of(session: &ExplorerSession) -> Vec<Shown> {
    shown(tree::rows(session))
}

fn shown(rows: Vec<tree::Row<'_>>) -> Vec<Shown> {
    rows.into_iter()
        .map(|row| {
            let node = row.node.clone();
            (
                node,
                row.path,
                row.level,
                row.parent,
                row.position,
                row.count,
            )
        })
        .collect()
}

/// The rows found by walking the index from the root, depth first; each node's own reads
/// (node, parent, path) agree with where the walk found it.
fn walked(session: &ExplorerSession) -> Vec<Shown> {
    fn walk(session: &ExplorerSession, parent: Option<NodeId>, level: usize, out: &mut Vec<Shown>) {
        let count = session.shown_children(parent);
        for index in 0..count {
            let node = session
                .shown_child(parent, index)
                .expect("a child below the count");
            assert_eq!(session.node(node.id), Some(node));
            assert_eq!(session.parent(node.id), parent);
            let path = session.path(node.id).expect("a shown node's path");
            out.push((node.clone(), path, level, parent, index + 1, count));
            walk(session, Some(node.id), level + 1, out);
        }
        assert_eq!(session.shown_child(parent, count), None);
    }
    let mut out = Vec::new();
    walk(session, None, 1, &mut out);
    out
}

/// What the last check saw: the rows and the revision.
struct Seen(Vec<Shown>, u64);

impl Seen {
    fn new(session: &ExplorerSession) -> Self {
        Self(rows_of(session), session.revision())
    }

    /// The walk gives the rows, and the revision moved exactly when they changed.
    fn check(&mut self, session: &ExplorerSession, what: &str) {
        let rows = rows_of(session);
        assert_eq!(walked(session), rows, "{what}: the walk");
        // The first rows alone are the start of the rows.
        for limit in [0, 1, 2, rows.len().saturating_sub(1), rows.len() + 1] {
            let first = shown(tree::rows_up_to(session, limit));
            assert_eq!(first, rows[..limit.min(rows.len())], "{what}: {limit} rows");
        }
        assert_eq!(
            session.revision() != self.1,
            rows != self.0,
            "{what}: the revision moves exactly when the rows change"
        );
        // Every held node, shown or below a collapsed folder, is found again by its id, and
        // the index places nothing else: no node of a listing that went.
        let root = session.root().map(|root| root.id);
        let mut listed = 0;
        for (folder, nodes) in session.listings() {
            assert!(
                Some(folder) == root || session.node(folder).is_some(),
                "{what}: a listing of a folder the session holds"
            );
            for node in nodes {
                assert_eq!(session.node(node.id), Some(node), "{what}");
                assert_eq!(session.parent(node.id), Some(folder), "{what}");
                listed += 1;
            }
        }
        assert_eq!(
            session.indexed(),
            listed,
            "{what}: the index holds the listed nodes"
        );
        *self = Self(rows, session.revision());
    }
}

#[test]
fn the_hierarchy_by_index_matches_the_rows() {
    let cases = Cases::load("explorer");
    let sessions = cases.section("sessions");
    assert!(!sessions.is_empty());
    for case in &sessions {
        let mut session = ExplorerSession::new();
        let mut bridge = Bridge {
            store: DirectoryStore::new(),
            fs: FakeFs::new(),
            pick: None,
        };
        let mut seen = Seen::new(&session);
        for (index, step) in array(case, "steps").iter().enumerate() {
            if text(step, "op") == "fs" {
                bridge.fs.apply(get(step, "change"));
            } else {
                super::session_step(&mut session, &mut bridge, step);
            }
            seen.check(&session, &format!("{} step {index}", case.label()));
        }
    }
}

/// A project with nested folders, an empty one and an unreadable one.
fn project() -> Bridge {
    let mut fs = FakeFs::new();
    for (path, kind) in [
        (r"C:\p", FakeKind::Directory),
        (r"C:\p\a", FakeKind::Directory),
        (r"C:\p\a\a1", FakeKind::Directory),
        (r"C:\p\a\a1\deep.txt", FakeKind::File),
        (r"C:\p\a\a2.txt", FakeKind::File),
        (r"C:\p\b", FakeKind::Directory),
        (r"C:\p\u", FakeKind::Directory),
        (r"C:\p\c.txt", FakeKind::File),
    ] {
        fs.create(units(path), kind, 1);
    }
    fs.unreadable.insert(units(r"C:\p\u"));
    Bridge {
        store: DirectoryStore::new(),
        fs,
        pick: Some(r"C:\p".to_owned()),
    }
}

/// The held node at the root-relative `path`, shown or not.
fn id_of(session: &ExplorerSession, path: &str) -> NodeId {
    let mut id = session.root().expect("a root").id;
    for name in path.split('/') {
        let children = session.children(id).expect("a listed folder");
        id = find_child(children, name, false).expect("a held name").id;
    }
    assert_eq!(session.path(id).as_deref(), Some(path));
    id
}

fn toggle(session: &mut ExplorerSession, bridge: &mut Bridge, path: &str) {
    let id = id_of(session, path);
    session.toggle(id, NodeKind::Directory, bridge);
}

#[test]
fn the_hierarchy_by_index_matches_the_rows_of_built_sessions() {
    let mut bridge = project();
    let mut session = ExplorerSession::new();
    let mut seen = Seen::new(&session);

    session.select(&mut bridge);
    seen.check(&session, "select");
    for path in ["a", "a/a1", "a", "b", "b", "u"] {
        let before = session.revision();
        toggle(&mut session, &mut bridge, path);
        seen.check(&session, &format!("toggle {path}"));
        // An empty folder and a refused listing show no rows: nothing changed.
        if path == "b" || path == "u" {
            assert_eq!(session.revision(), before, "toggle {path}");
        }
    }
    // `a` is collapsed with `a/a1` still expanded below it: a new listing there shows nothing.
    assert!(!session.is_expanded(id_of(&session, "a")));
    bridge
        .fs
        .create(units(r"C:\p\a\a1\new.txt"), FakeKind::File, 1);
    let before = session.revision();
    session.load(id_of(&session, "a/a1"), &mut bridge);
    seen.check(&session, "a listing below a collapsed folder");
    assert_eq!(session.revision(), before);
    toggle(&mut session, &mut bridge, "a");
    seen.check(&session, "expand a again");
    assert!(seen.0.iter().any(|row| row.1 == "a/a1/new.txt"));

    // A refresh that lists the same entries changes nothing; one that finds more does.
    let before = session.revision();
    session.refresh(&mut bridge);
    seen.check(&session, "an unchanged refresh");
    assert_eq!(session.revision(), before);
    bridge.fs.create(units(r"C:\p\a\a3.txt"), FakeKind::File, 1);
    session.refresh(&mut bridge);
    seen.check(&session, "a refresh with a new file");
    assert_ne!(session.revision(), before);

    // A folder replaced on disk takes a new id, collapsed: what was below it goes.
    bridge.fs.apply(&crate::common::object([
        ("op", "replace".into()),
        ("path", r"C:\p\a\a1".into()),
    ]));
    session.refresh(&mut bridge);
    seen.check(&session, "a replaced folder");
    assert!(seen.0.iter().all(|row| !row.1.starts_with("a/a1/")));

    // Focus, scroll and the active file are not rows.
    let before = session.revision();
    session.set_focus(Some(id_of(&session, "c.txt")));
    session.set_scroll(40.0);
    session.open(id_of(&session, "c.txt"), NodeKind::File, |_, _| Ok(()));
    seen.check(&session, "focus, scroll and the active file");
    assert_eq!(session.revision(), before);

    session.release(&mut bridge);
    seen.check(&session, "release");
    assert_eq!(session.shown_children(None), 0);
    session.select(&mut bridge);
    seen.check(&session, "select again");
}

/// A view that caches the rows by revision: it never finds a revision it saw with other rows,
/// and the revision it is shown never goes back.
#[derive(Default)]
struct Cache {
    rows: std::collections::BTreeMap<u64, Vec<Shown>>,
    last: u64,
}

impl Cache {
    fn show(&mut self, session: &ExplorerSession, what: &str) {
        let (revision, rows) = (session.revision(), rows_of(session));
        assert!(revision >= self.last, "{what}: the revision went back");
        let cached = self.rows.entry(revision).or_insert_with(|| rows.clone());
        assert_eq!(*cached, rows, "{what}: revision {revision} with other rows");
        self.last = revision;
    }
}

#[test]
fn a_session_that_replaces_another_never_repeats_a_revision() {
    let mut bridge = project();
    bridge.fs.create(units(r"C:\p\b\b1.txt"), FakeKind::File, 1);
    let (mut shown, mut cache) = (ExplorerSession::new(), Cache::default());
    cache.show(&shown, "nothing open");
    shown.select(&mut bridge);
    cache.show(&shown, "select");

    // An operation's copy that changed no rows keeps the revision; one that changed them
    // keeps its later one.
    let mut copy = shown.clone();
    copy.set_focus(None);
    let before = shown.revision();
    shown.replace_with(copy);
    assert_eq!(shown.revision(), before);
    cache.show(&shown, "a copy that changed no rows");
    let mut copy = shown.clone();
    toggle(&mut copy, &mut bridge, "a");
    let later = copy.revision();
    assert!(later > shown.revision());
    shown.replace_with(copy);
    assert_eq!(shown.revision(), later);
    cache.show(&shown, "a copy that changed the rows");

    // Two copies that went apart to one revision with other rows: the one put in place goes
    // on past it.
    let mut other = shown.clone();
    toggle(&mut shown, &mut bridge, "b");
    toggle(&mut other, &mut bridge, "a");
    assert_eq!(shown.revision(), other.revision());
    assert_ne!(rows_of(&shown), rows_of(&other));
    cache.show(&shown, "b expanded");
    shown.replace_with(other);
    cache.show(&shown, "a copy that went apart");

    // An overtaken operation's new session, or a canceled restoration's, twice: the rows go,
    // the revision moves on.
    for what in ["a new session in place", "another new session"] {
        let before = shown.revision();
        shown.replace_with(ExplorerSession::new());
        assert!(shown.revision() > before, "{what}");
        assert_eq!(shown.shown_children(None), 0);
        cache.show(&shown, what);
    }

    // A new select and a release.
    let before = shown.revision();
    shown.select(&mut bridge);
    assert!(shown.revision() > before);
    cache.show(&shown, "select again");
    let before = shown.revision();
    shown.release(&mut bridge);
    assert!(shown.revision() > before);
    cache.show(&shown, "release");
}

/// `node`, `parent` and `path` know nothing of `id`.
fn unknown(session: &ExplorerSession, id: NodeId, what: &str) {
    assert_eq!(session.node(id), None, "{what}: {id:?}");
    assert_eq!(session.parent(id), None, "{what}: {id:?}");
    assert_eq!(session.path(id), None, "{what}: {id:?}");
}

#[test]
fn ids_the_session_no_longer_holds_read_as_nothing() {
    let mut bridge = project();
    let mut session = ExplorerSession::new();
    let never = NodeId(9_999);
    unknown(&session, never, "nothing open");
    session.select(&mut bridge);
    toggle(&mut session, &mut bridge, "a");
    toggle(&mut session, &mut bridge, "a/a1");
    unknown(&session, never, "an id never issued");

    // A folder replaced on disk and a file removed: the old ids go with the listings that
    // held them, the ids below the replaced folder too.
    let old = ["a/a1", "a/a1/deep.txt", "a/a2.txt"].map(|path| id_of(&session, path));
    let change =
        |op: &str, path: &str| crate::common::object([("op", op.into()), ("path", path.into())]);
    bridge.fs.apply(&change("replace", r"C:\p\a\a1"));
    bridge.fs.apply(&change("remove", r"C:\p\a\a2.txt"));
    session.refresh(&mut bridge);
    for id in old {
        unknown(&session, id, "a replaced listing");
    }
    assert_ne!(id_of(&session, "a/a1"), old[0]);

    // Every id of the old root, after a release and after a new select.
    let root = session.root().expect("a root").id;
    let held: Vec<NodeId> = session
        .listings()
        .flat_map(|(_, nodes)| nodes.iter().map(|node| node.id))
        .chain([root])
        .collect();
    session.release(&mut bridge);
    for &id in &held {
        unknown(&session, id, "after a release");
    }
    session.select(&mut bridge);
    toggle(&mut session, &mut bridge, "a");
    for &id in &held {
        unknown(&session, id, "after a new select");
    }
}

/// Whether two listings are one in memory.
fn same_listing(a: &[ExplorerNode], b: &[ExplorerNode]) -> bool {
    std::ptr::eq(a.as_ptr(), b.as_ptr()) && a.len() == b.len()
}

#[test]
fn copying_a_session_shares_its_listings() {
    let mut bridge = project();
    let mut session = ExplorerSession::new();
    session.select(&mut bridge);
    toggle(&mut session, &mut bridge, "a");
    toggle(&mut session, &mut bridge, "a/a1");
    let copy = session.clone();
    let mut listings = 0;
    for (id, nodes) in session.listings() {
        let copied = copy.children(id).expect("the copy holds every listing");
        assert!(
            same_listing(nodes, copied),
            "{id:?}: one listing, not a copy of it"
        );
        listings += 1;
    }
    assert_eq!(listings, 3);
    assert_eq!(copy.revision(), session.revision());
    assert_eq!(walked(&copy), walked(&session));

    // A folder the copy lists again is the copy's own; the session keeps its listing, and
    // every other listing stays shared.
    let mut copy = copy;
    bridge.fs.create(units(r"C:\p\a\a4.txt"), FakeKind::File, 1);
    let a = id_of(&copy, "a");
    copy.load(a, &mut bridge);
    let (mine, theirs) = (
        session.children(a).expect("a"),
        copy.children(a).expect("a"),
    );
    assert_eq!(mine.len() + 1, theirs.len());
    assert_ne!(copy.revision(), session.revision());
    let root = session.root().expect("a root").id;
    let a1 = id_of(&session, "a/a1");
    assert!(!same_listing(mine, theirs));
    for id in [root, a1] {
        let (mine, theirs) = (session.children(id), copy.children(id));
        assert!(same_listing(mine.expect("listed"), theirs.expect("listed")));
    }
    assert_eq!(rows_of(&session).len() + 1, rows_of(&copy).len());
}
