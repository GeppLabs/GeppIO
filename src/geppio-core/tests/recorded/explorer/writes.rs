//! Writes through the grant: a created file takes its place in the listing held, under the
//! conditions that let it join; and a target resolved from held nodes is refused by a grant that
//! changed since, or that never held what it says.

use geppio_core::explorer::limits::NODE_BYTES;
use geppio_core::explorer::store::DirectoryStore;
use geppio_core::explorer::{ExplorerError, Mutation, MutationTarget, NodeId, WriteRefusal};

use super::fake::{FakeFs, FakeKind, units};
use super::held::{PROJECT, Watched};

const STALE: ExplorerError = ExplorerError::Stale;

/// Creates `name` in the folder `parent` through the grant, as a host does; the id it
/// registered.
fn create(
    store: &mut DirectoryStore,
    fs: &mut FakeFs,
    root: NodeId,
    parent: NodeId,
    name: &str,
) -> Option<NodeId> {
    let target = store
        .mutation_target(root, parent, Mutation::CreateFile, name)
        .expect("a target");
    store.authorize(&target, fs).expect("authorized");
    fs.create(units(&target.destination), FakeKind::File, 1);
    let chain = own_chain(fs, &target);
    store.register_file(&target, &chain)
}

/// The chain a host reports of the file it created for `target`.
fn own_chain(fs: &FakeFs, target: &MutationTarget) -> String {
    let ino = fs.entries[&units(&target.destination)].ino;
    format!("7:{ino}:{}/{}", ino * 1000, target.parent_chain)
}

/// A created file joins the held listing where a listing of the folder would put it, so the
/// next one finds nothing changed.
#[test]
fn a_created_file_takes_its_sorted_place_in_the_held_listing() {
    let mut watched = Watched::new(&PROJECT);
    watched.list(r"C:\p");
    let (root, before) = (watched.root, watched.store.retained());
    let names = ["bb.txt", "0.txt", "zz.txt", "C1.txt"];
    let mut made = Vec::new();
    for name in names {
        let id = create(&mut watched.store, &mut watched.fs, root, root, name);
        assert_eq!(watched.store.counts_agree(), Ok(()), "{name}");
        made.push(id.expect("registered"));
    }
    assert_eq!(watched.store.retained(), before + names.len());
    let listed = watched.list(r"C:\p");
    let shown: Vec<&str> = listed.iter().map(|node| node.name.as_str()).collect();
    assert_eq!(
        shown,
        ["a", "b", "0.txt", "bb.txt", "c.txt", "C1.txt", "zz.txt"]
    );
    for (name, id) in names.into_iter().zip(made) {
        let node = listed.iter().find(|node| node.name == name);
        assert_eq!(node.map(|node| node.id), Some(id), "{name} kept its id");
    }
}

/// The paths built for a listing and for a creation are the operation's, not its entries'.
#[test]
fn a_listing_builds_paths_by_operation_not_by_entry() {
    let built = |entries: usize| {
        let mut watched = Watched::new(&PROJECT[..2]);
        for n in 0..entries {
            let path = units(&format!(r"C:\p\a\f{n}"));
            watched.fs.create(path, FakeKind::File, 1);
        }
        let Watched {
            mut fs,
            mut store,
            root,
            ..
        } = watched;
        let folder = store.list(root, root, &mut fs).expect("listed")[0].id;
        assert_eq!(store.take_built(), 0, "the root's path is kept, not built");
        let listed = store.list(root, folder, &mut fs).expect("listed");
        assert_eq!(listed.len(), entries);
        let listing = store.take_built();
        create(&mut store, &mut fs, root, folder, "new.txt").expect("registered");
        (listing, store.take_built())
    };
    // A listing: the folder's, before and after its enumeration. A creation: the target's, the
    // folder's twice in the listing that authorizes it, before and after that listing, and
    // when the file joins it.
    assert_eq!(built(10), (2, 1 + 2 + 2 + 1));
    assert_eq!(built(3_000), built(10));
}

/// The chain a host reports for a created file is one identity, as an identity is written,
/// followed by its folder's chain: with anything more, less or different the file does not
/// join the grant.
#[test]
fn a_chain_that_is_not_the_new_file_s_is_not_registered() {
    let mut watched = Watched::new(&PROJECT);
    watched.list(r"C:\p");
    let Watched {
        mut fs,
        mut store,
        root,
        ..
    } = watched;
    let target = store
        .mutation_target(root, root, Mutation::CreateFile, "new.txt")
        .expect("a target");
    store.authorize(&target, &mut fs).expect("authorized");
    let above = target.parent_chain.as_str();
    let held = store.retained();
    for chain in [
        String::new(),
        "7:90:90000".to_owned(),
        above.to_owned(),
        format!("/{above}"),
        format!("7:90:90000{above}"),
        format!("7:90:90000//{above}"),
        format!("7:90:90000/7:91:91000/{above}"),
        format!("07:90:90000/{above}"),
        format!("7:90/{above}"),
        format!("7:90:90000/{above}/7:0:0"),
        "7:90:90000/7:5:5000/7:1:1000".to_owned(),
    ] {
        assert_eq!(store.register_file(&target, &chain), None, "{chain:?}");
        assert_eq!(store.retained(), held, "{chain:?}");
    }
    let whole = format!("7:90:90000/{above}");
    assert!(store.register_file(&target, &whole).is_some());
    assert_eq!(store.retained(), held + 1);
    assert_eq!(store.counts_agree(), Ok(()));
}

/// A target is what the grant held when it was resolved: with any part of it altered, no check
/// passes and no file joins the grant.
#[test]
fn a_target_that_is_not_what_the_grant_holds_is_refused() {
    let mut watched = Watched::new(&PROJECT);
    for path in [r"C:\p", r"C:\p\a", r"C:\p\b"] {
        watched.list(path);
    }
    let (file, folder) = (watched.id(r"C:\p\a\one.txt"), watched.id(r"C:\p\a"));
    let other = watched.id(r"C:\p\b");
    let other_chain = watched.table[&other].chain.clone();
    let Watched {
        mut fs,
        mut store,
        root,
        ..
    } = watched;
    let rename = store
        .mutation_target(root, file, Mutation::RenameFile, "new.txt")
        .expect("a target");
    assert_eq!(store.verify_parent(&rename, &mut fs), Ok(()));
    assert_eq!(store.authorize(&rename, &mut fs), Ok(()));
    let source = rename.source.clone().expect("the file's evidence");
    let folders: [&dyn Fn(&mut MutationTarget); 3] = [
        &|target| target.parent_id = other,
        &|target| target.parent = r"C:\p\b".to_owned(),
        &|target| target.parent_chain.clone_from(&other_chain),
    ];
    for (n, alter) in folders.iter().enumerate() {
        let mut target = rename.clone();
        alter(&mut target);
        assert_eq!(store.verify_parent(&target, &mut fs), Err(STALE), "{n}");
        assert_eq!(store.authorize(&target, &mut fs), Err(STALE.into()), "{n}");
    }
    let mut elsewhere = source.clone();
    elsewhere.path = r"C:\p\b\two.txt".to_owned();
    let mut another = source;
    another.chain = format!("7:90:90000/{}", rename.parent_chain);
    for altered in [elsewhere, another] {
        let mut target = rename.clone();
        target.source = Some(altered);
        assert_eq!(store.verify_parent(&target, &mut fs), Ok(()));
        assert_eq!(store.authorize(&target, &mut fs), Err(STALE.into()));
    }
    // The same for a creation, when the file joins.
    let create = store
        .mutation_target(root, folder, Mutation::CreateFile, "new.txt")
        .expect("a target");
    let held = store.retained();
    for (n, alter) in folders.iter().enumerate() {
        let mut target = create.clone();
        alter(&mut target);
        let chain = format!("7:90:90000/{}", target.parent_chain);
        assert_eq!(store.register_file(&target, &chain), None, "{n}");
    }
    let mut folder_made = create.clone();
    folder_made.operation = Mutation::CreateDirectory;
    let chain = format!("7:90:90000/{}", create.parent_chain);
    assert_eq!(store.register_file(&folder_made, &chain), None);
    assert_eq!(store.retained(), held);
    assert!(store.register_file(&create, &chain).is_some());
}

/// A write resolved before the grant changed never finds its way into the new one: not after its
/// folder became another one, nor after the same project was opened again.
#[test]
fn a_write_resolved_before_the_grant_changed_is_refused() {
    let unauthorized = |watched: &mut Watched, targets: &[MutationTarget; 2]| {
        let (store, fs) = (&mut watched.store, &mut watched.fs);
        for target in targets {
            assert_eq!(store.verify_parent(target, fs), Err(STALE));
            let refusal = store.authorize(target, fs);
            assert_eq!(refusal, Err(WriteRefusal::Explorer(STALE)));
        }
    };
    let refused = |watched: &mut Watched, targets: &[MutationTarget; 2]| {
        unauthorized(watched, targets);
        let store = &mut watched.store;
        let chain = format!("7:90:90000/{}", targets[0].parent_chain);
        assert_eq!(store.register_file(&targets[0], &chain), None);
        assert_eq!(store.counts_agree(), Ok(()));
    };
    let resolved = || {
        let mut watched = Watched::new(&PROJECT);
        watched.list(r"C:\p");
        watched.list(r"C:\p\a");
        let targets = [
            (r"C:\p\a", Mutation::CreateFile),
            (r"C:\p\a\one.txt", Mutation::RenameFile),
        ]
        .map(|(path, operation)| {
            let id = watched.id(path);
            let target = watched
                .store
                .mutation_target(watched.root, id, operation, "new.txt");
            target.expect("a target")
        });
        (watched, targets)
    };
    let (mut watched, targets) = resolved();
    watched.change("replace", r"C:\p\a");
    unauthorized(&mut watched, &targets);
    watched.list(r"C:\p");
    refused(&mut watched, &targets);

    let (mut watched, targets) = resolved();
    watched.store.revoke();
    refused(&mut watched, &targets);
    watched
        .store
        .select(r"C:\p", &mut watched.fs)
        .expect("the same folder");
    refused(&mut watched, &targets);
}

/// A name already held joins only as the very file that is held, and then under its own id: not
/// as another file, nor as a folder.
#[test]
fn a_name_already_held_joins_only_as_the_same_file() {
    let mut watched = Watched::new(&PROJECT);
    watched.list(r"C:\p");
    let folder = watched.identity(r"C:\p\a");
    let Watched {
        mut fs,
        mut store,
        root,
        ..
    } = watched;
    let id = create(&mut store, &mut fs, root, root, "new.txt").expect("registered");
    let held = store.retained();
    let mut target = store
        .mutation_target(root, root, Mutation::CreateFile, "new.txt")
        .expect("a target");
    let chain = own_chain(&fs, &target);
    assert_eq!(store.register_file(&target, &chain), Some(id));
    let another = format!("7:90:90000/{}", target.parent_chain);
    assert_eq!(store.register_file(&target, &another), None);
    target.name = "a".to_owned();
    let chain = format!("{folder}/{}", target.parent_chain);
    assert_eq!(store.register_file(&target, &chain), None, "a folder");
    assert_eq!(store.retained(), held);
    assert_eq!(store.counts_agree(), Ok(()));
}

/// The file that joins is one more node: past the ceiling or the byte budget it does not join,
/// at either of them it does.
#[test]
fn a_file_joins_only_within_the_limits() {
    let joins = |limited: &dyn Fn(DirectoryStore, usize, usize) -> DirectoryStore| {
        let mut watched = Watched::new(&PROJECT);
        watched.list(r"C:\p");
        let store = watched.store;
        let (nodes, bytes) = (store.retained(), store.held_bytes());
        let mut store = limited(store, nodes, bytes + "new.txt".len() + NODE_BYTES);
        let target = store
            .mutation_target(watched.root, watched.root, Mutation::CreateFile, "new.txt")
            .expect("a target");
        let chain = format!("7:90:90000/{}", target.parent_chain);
        let joined = store.register_file(&target, &chain).is_some();
        assert_eq!(store.retained(), nodes + usize::from(joined));
        joined
    };
    assert!(joins(&|store, nodes, _| store.with_ceiling(nodes + 1)));
    assert!(!joins(&|store, nodes, _| store.with_ceiling(nodes)));
    assert!(joins(&|store, _, bytes| store.with_byte_budget(bytes)));
    assert!(!joins(&|store, _, bytes| store.with_byte_budget(bytes - 1)));
}
