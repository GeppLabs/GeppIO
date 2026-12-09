//! The root-only copy of the grant ([`RootGrant`]) that search, Quick Open, the terminal and
//! the project reports take: for the root it answers as the whole grant does, through every
//! change of the root on disk, and it refuses any other node as stale.

use geppio_core::explorer::limits::ExplorerError;
use geppio_core::explorer::store::DirectoryStore;
use geppio_core::explorer::{NodeId, NodeKind, RootGrant};

use super::fake::{FakeFs, FakeKind, units};
use crate::common::object;

/// A project `C:\p` with a folder and two files, the root and `src` listed: the grant, the
/// root and every other node it holds, the file `a.txt` first.
fn project() -> (FakeFs, DirectoryStore, NodeId, Vec<NodeId>) {
    let mut fs = FakeFs::new();
    for (path, kind) in [
        (r"C:\p", FakeKind::Directory),
        (r"C:\p\src", FakeKind::Directory),
        (r"C:\p\src\main.rs", FakeKind::File),
        (r"C:\p\a.txt", FakeKind::File),
    ] {
        fs.create(units(path), kind, 1);
    }
    let mut store = DirectoryStore::new();
    let root = store.select(r"C:\p", &mut fs).expect("root").id;
    let listed = store.list(root, root, &mut fs).expect("listing");
    let find = |kind: NodeKind| listed.iter().find(|node| node.kind == kind).expect("entry");
    let (file, folder) = (find(NodeKind::File).id, find(NodeKind::Directory).id);
    let inner = store.list(root, folder, &mut fs).expect("listing");
    let mut held = vec![file, folder];
    held.extend(inner.iter().map(|node| node.id));
    assert_eq!(store.retained(), 4);
    (fs, store, root, held)
}

/// One change of the fake volume (`replace`, `remove`) at `path`.
fn change(fs: &mut FakeFs, op: &str, path: &str) {
    fs.apply(&object([("op", op.into()), ("path", path.into())]));
}

/// The copy and the whole grant give the same answers for `ids`, and the copy's generation is
/// the grant's.
fn same_answers(
    copy: &RootGrant,
    whole: &DirectoryStore,
    ids: &[NodeId],
    fs: &mut FakeFs,
) -> Vec<Result<String, ExplorerError>> {
    assert_eq!(copy.descriptor(), whole.descriptor());
    assert_eq!(copy.generation(), whole.generation());
    ids.iter()
        .map(|&id| {
            let answer = copy.folder(id, fs);
            assert_eq!(answer, whole.folder(id, fs), "{id:?}");
            answer
        })
        .collect()
}

#[test]
fn a_root_grant_revalidates_like_the_whole_grant() {
    let (mut fs, store, root, held) = project();
    let copy = store.root_grant();
    let (file, unknown) = (held[0], NodeId(999));
    // The root revalidates; a held node other than the root, and an id never issued, are
    // stale (the whole grant opens the file, which the copy cannot even ask for).
    assert_eq!(
        same_answers(&copy, &store, &[root, file, unknown], &mut fs),
        [
            Ok(r"C:\p".to_owned()),
            Err(ExplorerError::Stale),
            Err(ExplorerError::Stale)
        ]
    );
    assert!(store.file(root, file, &mut fs).is_ok());
    for &id in &held {
        assert_eq!(copy.folder(id, &mut fs), Err(ExplorerError::Stale));
    }
    assert_eq!(
        copy.descriptor().map(|(path, _)| path),
        Some(r"C:\p"),
        "the root's own path and chain"
    );

    // The root changes on disk: its spelling resolves elsewhere, then it is replaced by
    // another folder of the same name, then it is gone. Each time the copy refuses exactly
    // as the whole grant does.
    fs.canonical.insert(r"C:\p".to_owned(), r"C:\q".to_owned());
    assert_eq!(
        same_answers(&copy, &store, &[root], &mut fs),
        [Err(ExplorerError::Unsupported)]
    );
    fs.canonical.clear();
    assert_eq!(
        same_answers(&copy, &store, &[root], &mut fs)[0].as_deref(),
        Ok(r"C:\p")
    );
    change(&mut fs, "replace", r"C:\p");
    assert_eq!(
        same_answers(&copy, &store, &[root], &mut fs),
        [Err(ExplorerError::Stale)]
    );
    change(&mut fs, "remove", r"C:\p");
    assert_eq!(
        same_answers(&copy, &store, &[root], &mut fs),
        [Err(ExplorerError::Unavailable)]
    );
}

#[test]
fn a_root_grant_refuses_a_link_like_the_whole_grant() {
    // The project `C:\w\p`, below the folder `C:\w`.
    let mut fs = FakeFs::new();
    for path in [r"C:\w", r"C:\w\p", r"C:\w\p\src"] {
        fs.create(units(path), FakeKind::Directory, 1);
    }
    let mut store = DirectoryStore::new();
    let root = store.select(r"C:\w\p", &mut fs).expect("root").id;
    let folder = store.list(root, root, &mut fs).expect("listing")[0].id;
    let copy = store.root_grant();
    let link = |fs: &mut FakeFs, path: &str, kind: FakeKind| {
        fs.entries.get_mut(&units(path)).expect("an entry").kind = kind;
    };
    // The folder above the root, then the root itself, become links (a junction): both
    // grants refuse; once they are folders again with the same identities, both answer.
    for path in [r"C:\w", r"C:\w\p"] {
        link(&mut fs, path, FakeKind::Link);
        assert_eq!(
            same_answers(&copy, &store, &[root, folder], &mut fs),
            [Err(ExplorerError::Unsupported), Err(ExplorerError::Stale)],
            "{path}"
        );
        link(&mut fs, path, FakeKind::Directory);
        assert_eq!(
            same_answers(&copy, &store, &[root], &mut fs)[0].as_deref(),
            Ok(r"C:\w\p")
        );
    }
}

#[test]
fn a_root_grant_follows_the_grant_it_was_taken_from() {
    let (mut fs, mut store, root, _) = project();
    // Taken before a revocation, the copy answers as a whole copy taken then would, with the
    // old generation, which tells its owner it is stale; taken after, it holds no root.
    let (copy, whole) = (store.root_grant(), store.clone());
    store.revoke();
    assert_eq!(
        same_answers(&copy, &whole, &[root], &mut fs)[0].as_deref(),
        Ok(r"C:\p")
    );
    assert_ne!(copy.generation(), store.generation());
    let after = store.root_grant();
    assert_eq!(
        same_answers(&after, &store, &[root], &mut fs),
        [Err(ExplorerError::Stale)]
    );
    assert_eq!(after.descriptor(), None);
    // A grant without a root, and a new root: the copy follows the grant it was taken from.
    let empty = DirectoryStore::new();
    assert_eq!(
        same_answers(&empty.root_grant(), &empty, &[root], &mut fs),
        [Err(ExplorerError::Stale)]
    );
    let again = store.select(r"C:\p", &mut fs).expect("root").id;
    let copy = store.root_grant();
    assert_eq!(
        same_answers(&copy, &store, &[root, again], &mut fs),
        [Err(ExplorerError::Stale), Ok(r"C:\p".to_owned())]
    );
}
