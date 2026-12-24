use geppio_fs::name::ListedName;

use super::super::reading::Limits;
use super::*;
use crate::explorer::listing::Stat;
use crate::explorer::{
    Changed, DirectoryStore, ExplorerError, ExplorerFs, Mutation, WriteRefusal, Written,
};

const ROOT: NodeId = NodeId(1);

/// The identity of the object numbered `n`.
fn identity(n: u64) -> FileId {
    FileId {
        volume: 7,
        index: n,
        created: 1000 * n,
    }
}

fn node(id: u64, name: &str, kind: NodeKind) -> ExplorerNode {
    ExplorerNode {
        id: NodeId(id),
        name: name.into(),
        kind,
    }
}

/// A grant whose root, `C:\p`, lists nothing yet.
fn rooted() -> HeldNodes {
    let at = Evidence {
        path: r"C:\p".to_owned(),
        chain: "7:1:1000/7:0:0".to_owned(),
    };
    HeldNodes::of(node(ROOT.0, "p", NodeKind::Directory), at)
}

/// Holds `nodes` as folder `id`'s listing, each with the identity its id numbers.
fn list(held: &mut HeldNodes, id: u64, nodes: Vec<ExplorerNode>) {
    let with_identity = |node: ExplorerNode| {
        let identity = identity(node.id.0);
        (node, identity)
    };
    let folder = held.folder(nodes.into_iter().map(with_identity).collect(), None);
    held.replace(NodeId(id), folder);
}

/// A grant that holds `held`.
fn grant(held: &HeldNodes) -> DirectoryStore {
    DirectoryStore {
        held: held.clone(),
        ..DirectoryStore::default()
    }
}

/// A disk that fails the test when anything is asked of it.
struct Untouched;

impl ExplorerFs for Untouched {
    type Dir = ();
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        panic!("{path} is inspected")
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        panic!("{path} is resolved")
    }
    fn open_dir(&mut self, path: &str, _: FileId) -> Result<(), ExplorerError> {
        panic!("{path} is opened")
    }
    fn next_entry(&mut self, (): &mut ()) -> Option<Result<ListedName, ExplorerError>> {
        panic!("a folder is enumerated")
    }
    fn changed(&mut self, folder: &str) -> Option<Changed> {
        panic!("{folder} is asked for its change time")
    }
}

/// The fixed part the byte budget counts for each node is what the structures take: its entry
/// in the shared listing and its position by id, its identity, and the counts beside its
/// shared name. A list added to a folder does not compile here until it is counted.
#[test]
fn a_node_s_fixed_cost_is_the_one_the_guard_counts() {
    let mut held = rooted();
    let file = |id: u64| node(id, "main.rs", NodeKind::File);
    list(&mut held, 1, (2..12).map(file).collect());
    let Folder {
        listing,
        identities,
        under,
        // One each for the folder, however many nodes it lists.
        as_of: _,
        again: _,
    } = &held.folders[&ROOT];
    let shared_names = 10 * 2 * size_of::<usize>();
    let fixed = listing.fixed_bytes() + size_of_val(&**identities) + shared_names;
    assert_eq!(fixed, 10 * NODE_BYTES);
    assert_eq!((under.nodes, under.bytes), (10, 10 * node_bytes("main.rs")));
    assert_eq!(node_bytes("main.rs"), 7 + NODE_BYTES);
}

/// A node is placed in the listing its folder has: a new one where a listing would put it, one
/// already there under its new name and with what is held below it. The other nodes, the folders
/// above and their counts follow; a folder never listed gets no listing of one row.
#[test]
fn a_node_is_placed_only_in_a_listing_its_folder_has() {
    let mut held = rooted();
    let file = |id: u64, name: &str| node(id, name, NodeKind::File);
    assert_eq!(held.place(ROOT, file(9, "x"), identity(9), Some(5)), None);
    assert!(held.listing(ROOT).is_none(), "one row is not a listing");

    let folders = vec![node(2, "a", NodeKind::Directory), file(3, "m.txt")];
    list(&mut held, 1, folders);
    list(&mut held, 2, vec![file(4, "b.txt"), file(5, "y.txt")]);
    let names = |listing: Option<Arc<Listed>>| -> Vec<String> {
        let listing = listing.expect("a listed folder");
        listing.iter().map(|node| node.name.to_string()).collect()
    };
    let counted = |names: &[&str]| {
        let ones = names.iter().map(|name| Holds::one(name));
        ones.fold(Holds::default(), Holds::and)
    };
    let new = held.place(NodeId(2), file(6, "n.txt"), identity(6), Some(7));
    assert_eq!(names(new), ["b.txt", "n.txt", "y.txt"]);
    let as_of = |held: &HeldNodes| held.listed(NodeId(2)).and_then(Folder::as_of);
    assert_eq!(as_of(&held), Some(7));
    let below = ["b.txt", "n.txt", "y.txt", "a", "m.txt"];
    assert_eq!(held.under(NodeId(2)), counted(&below[..3]));
    assert_eq!(held.under(ROOT), counted(&below));
    // Renamed past the others, with another creation time.
    let mut moved = identity(4);
    moved.created = 1;
    let renamed = held.place(NodeId(2), file(4, "zz.txt"), moved, None);
    assert_eq!(names(renamed), ["n.txt", "y.txt", "zz.txt"]);
    assert_eq!(as_of(&held), None);
    let found = held.node(NodeId(4)).expect("still held");
    assert_eq!(found.path, r"C:\p\a\zz.txt");
    assert_eq!(found.chain, "7:4:1/7:2:2000/7:1:1000/7:0:0");
    let below = ["n.txt", "y.txt", "zz.txt", "a", "m.txt"];
    assert_eq!(held.under(ROOT), counted(&below));
    // A folder keeps what is held below it.
    let named = held.place(ROOT, node(2, "qq", NodeKind::Directory), identity(2), None);
    assert_eq!(names(named), ["qq", "m.txt"]);
    let deep = held.node(NodeId(6)).expect("still held below it");
    assert_eq!((deep.path.as_ref(), deep.depth), (r"C:\p\qq\n.txt", 2));
    let below = ["n.txt", "y.txt", "zz.txt", "qq", "m.txt"];
    assert_eq!(held.under(ROOT), counted(&below));
}

/// A rename needs the file listed by a folder the grant holds: a place that names a folder
/// it does not hold, a folder that does not list the file, a listing without the file's
/// identity and a folder that is held as a file are each stale.
#[test]
fn a_rename_whose_folder_is_not_its_held_parent_is_stale() {
    let file = NodeId(2);
    let rename = |held: &HeldNodes| {
        grant(held)
            .mutation_target(ROOT, file, Mutation::RenameFile, "b.txt")
            .map(|target| target.parent_id)
    };
    let mut held = rooted();
    list(&mut held, 1, vec![node(2, "a.txt", NodeKind::File)]);
    // Listed by the root: the root is its folder.
    assert_eq!(rename(&held), Ok(ROOT));

    // Its place names a folder the grant does not hold.
    let mut elsewhere = held.clone();
    elsewhere.places = Places::default();
    let listing = held.listing(ROOT).expect("the root was listed").clone();
    elsewhere.places.insert(NodeId(9), &listing);
    assert_eq!(rename(&elsewhere), Err(ExplorerError::Stale));

    // Its place names a folder that does not list it.
    let mut unlisted = held.clone();
    if let Some(folder) = unlisted.folders.get_mut(&ROOT) {
        folder.listing = Listed::shared(vec![node(3, "a.txt", NodeKind::File)]);
    }
    assert_eq!(rename(&unlisted), Err(ExplorerError::Stale));

    // Its folder lists it without an identity.
    let mut unidentified = held.clone();
    if let Some(folder) = unidentified.folders.get_mut(&ROOT) {
        folder.identities = Arc::default();
    }
    assert_eq!(rename(&unidentified), Err(ExplorerError::Stale));

    // The node that lists it is held as a file.
    let mut below_a_file = rooted();
    list(&mut below_a_file, 1, vec![node(3, "a", NodeKind::File)]);
    list(&mut below_a_file, 3, vec![node(2, "a.txt", NodeKind::File)]);
    assert_eq!(rename(&below_a_file), Err(ExplorerError::Stale));
}

/// A way up that does not reach the root gives no path at all, never the part of it that is
/// still held, wherever it breaks and however long it goes round.
#[test]
fn a_broken_way_up_gives_no_path_never_a_shorter_one() {
    let mut held = rooted();
    list(&mut held, 1, vec![node(2, "a", NodeKind::Directory)]);
    list(&mut held, 2, vec![node(3, "b", NodeKind::Directory)]);
    list(&mut held, 3, vec![node(4, "c.txt", NodeKind::File)]);
    let whole = held.node(NodeId(4)).expect("held down from the root");
    assert_eq!(whole.path, r"C:\p\a\b\c.txt");
    assert_eq!(whole.chain, "7:4:4000/7:3:3000/7:2:2000/7:1:1000/7:0:0");
    assert_eq!((whole.depth, whole.parent), (3, Some(NodeId(3))));

    // A folder of the way is gone, but what is below it stayed.
    for missing in [ROOT, NodeId(2), NodeId(3)] {
        let mut broken = held.clone();
        broken.folders.remove(&missing);
        assert_eq!(broken.node(NodeId(4)), None, "without {missing:?}");
    }
    // Two folders that list each other never reach the root.
    let mut round = held.clone();
    let listing = Listed::shared(vec![node(2, "a", NodeKind::Directory)]);
    round.places.remove(ROOT, &listing);
    round.places.insert(NodeId(3), &listing);
    if let Some(folder) = round.folders.get_mut(&NodeId(3)) {
        folder.listing = listing;
        folder.identities = Arc::new([identity(2)]);
    }
    assert_eq!(round.node(NodeId(2)), None);
    assert_eq!(round.node(NodeId(3)), None);
    // Without a root nothing is held, whatever the folders say.
    let mut rootless = held.clone();
    rootless.root = None;
    assert_eq!(rootless.node(NodeId(4)), None);
}

/// Every operation on a node whose way up is broken is stale, before anything is asked of the
/// disk, and so is a write resolved while the way was whole.
#[test]
fn an_operation_whose_way_up_is_broken_is_stale_and_touches_no_disk() {
    const STALE: ExplorerError = ExplorerError::Stale;
    let (folder, file) = (NodeId(3), NodeId(4));
    let mut held = rooted();
    list(&mut held, 1, vec![node(2, "a", NodeKind::Directory)]);
    list(&mut held, 2, vec![node(3, "b", NodeKind::Directory)]);
    list(&mut held, 3, vec![node(4, "c.txt", NodeKind::File)]);
    let resolve = |store: &DirectoryStore, id, operation| {
        store.mutation_target(ROOT, id, operation, "new.txt")
    };
    let whole = grant(&held);
    let create = resolve(&whole, folder, Mutation::CreateFile).expect("a target");
    let rename = resolve(&whole, file, Mutation::RenameFile).expect("a target");
    let chain = format!("7:9:9000/{}", create.parent_chain);
    let joined = |store: &mut DirectoryStore| {
        let made = store.register(&create, &chain, Written::default(), &mut Untouched);
        made.map(|made| made.id)
    };
    assert!(joined(&mut whole.clone()).is_some());

    held.folders.remove(&NodeId(2));
    let mut broken = grant(&held);
    let disk = &mut Untouched;
    assert_eq!(broken.file(ROOT, file, disk), Err(STALE));
    assert_eq!(broken.file_evidence(ROOT, file, disk), Err(STALE));
    assert_eq!(broken.list(ROOT, folder, disk), Err(STALE));
    for (id, operation) in [
        (folder, Mutation::CreateFile),
        (folder, Mutation::CreateDirectory),
        (file, Mutation::RenameFile),
    ] {
        assert_eq!(resolve(&broken, id, operation), Err(STALE));
    }
    for target in [&create, &rename] {
        assert_eq!(broken.verify_parent(target, disk), Err(STALE));
        let refused = broken.authorize(target, disk);
        assert_eq!(refused, Err(WriteRefusal::Explorer(STALE)));
    }
    assert_eq!(joined(&mut broken), None);
}

/// A grant that no test narrowed has the Explorer's own limits.
#[test]
fn a_grant_has_the_explorer_s_limits() {
    let Limits { nodes, bytes } = DirectoryStore::new().limits();
    assert_eq!((nodes, bytes), (TOTAL, HELD_BYTES));
}

/// The deepest listed node is held, at [`DEPTH`] below the root; one step more is not.
#[test]
fn a_way_is_at_most_as_long_as_the_depth_listed() {
    let mut held = rooted();
    let deepest = u64::try_from(DEPTH).expect("a small number") + 1;
    // Folder n lists folder n + 1: node `deepest` is [`DEPTH`] below the root.
    for id in 1..=deepest {
        list(&mut held, id, vec![node(id + 1, "d", NodeKind::Directory)]);
    }
    let found = held.node(NodeId(deepest)).expect("a listed node");
    assert_eq!(found.depth, DEPTH);
    assert_eq!(found.path.len(), r"C:\p".len() + 2 * DEPTH);
    assert_eq!(held.node(NodeId(deepest + 1)), None);
}
