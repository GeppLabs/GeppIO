//! How a file and the folders on the way to it are read ([`read_plain`], [`settled`]), the
//! metadata and the rule files that a status takes, and which writes it offers.
#![cfg(windows)]

use geppio_core::git::config::RefStorage;
use geppio_core::git::limits::{METADATA, TEXT};

use super::authority::OUT_OF_BOUNDS;
use super::private::FOLDERS;
use super::scratch::scratch_base;
use super::tests::{Fixture, probe, rows, status_of};
use super::tests_in_place::{
    change, edit_at, edited, in_place, junction, metadata, redirect, restore,
};
use super::tests_places::below;
use super::tests_scoped::programs;
use super::*;
use crate::host_fs::asked::note;

const SHA1: ObjectFormat = ObjectFormat::Sha1;

/// A file is read whole or refused: one over the bound, with another name, that is no plain
/// file, or that is another one than the look found, whatever says so.
#[test]
fn a_file_is_read_as_the_look_found_it() {
    let Some(fixture) = Fixture::new("read-plain") else {
        return;
    };
    fixture.write("a.txt", "um\n");
    let path = join(&fixture.repo, "a.txt");
    let meta = lstat(&path).unwrap();
    assert_eq!(read_plain(&path, &meta, 3), Ok(b"um\n".to_vec()));
    assert_eq!(read_plain(&path, &meta, 2), Err(GitFailure::limit()));
    let stale = Err(GitFailure::stale());
    let others: [fn(&mut Meta); 5] = [
        |meta| meta.size += 1,
        |meta| meta.size -= 1,
        |meta| meta.modified += 1,
        |meta| meta.stamp.change_time += 1,
        |meta| meta.stamp.identity.file_index += 1,
    ];
    for change in others {
        let mut other = meta;
        change(&mut other);
        assert_eq!(read_plain(&path, &other, TEXT), stale, "{other:?}");
    }
    let unsupported = Err(GitFailure::unsupported());
    let folder = lstat(&fixture.repo).unwrap();
    assert_eq!(read_plain(&fixture.repo, &folder, TEXT), unsupported);
    std::fs::hard_link(&path, join(&fixture.repo, "b.txt")).unwrap();
    let twice = lstat(&path).unwrap();
    assert_eq!(read_plain(&path, &twice, TEXT), unsupported);
}

/// What is read in a folder counts while the folder is the same plain one, in the same chain,
/// from before the reading to its end. For a folder right inside a settled one, only the folder
/// itself is compared.
#[test]
fn a_folder_that_is_replaced_settles_nothing() {
    let Some(fixture) = Fixture::new("read-settled") else {
        return;
    };
    fixture.write("pasta/dentro/a.txt", "um\n");
    let at = |name: &str| join(&fixture.repo, name);
    let (above, folder, elsewhere) = (at("pasta"), at("pasta/dentro"), at("longe"));
    let another = || {
        std::fs::rename(&folder, &elsewhere).unwrap();
        std::fs::create_dir(&folder).unwrap();
        Ok(1)
    };
    let back = || {
        std::fs::remove_dir(&folder).unwrap();
        std::fs::rename(&elsewhere, &folder).unwrap();
    };
    let stale = Err(GitFailure::stale());
    assert_eq!(settled(&folder, |_| Ok(1)), Ok(1), "the control");
    assert_eq!(settled(&folder, |_| another()), stale);
    back();
    assert_eq!(settled_inside(&folder, |_| Ok(1)), Ok(1), "the control");
    assert_eq!(settled_inside(&folder, |_| another()), stale);
    back();
    let unread = |_: &str| -> R<()> { panic!("read") };
    for path in [&above, &folder] {
        redirect(path, &elsewhere);
        assert!(settled(&folder, unread).is_err(), "{path}");
        restore(path, &elsewhere);
    }
    redirect(&folder, &elsewhere);
    let inside = settled_inside(&folder, |_| -> R<()> { panic!("read") });
    assert_eq!(inside, Err(GitFailure::unsupported()));
    restore(&folder, &elsewhere);
    // An empty one that becomes a junction in its place is still the same object.
    std::fs::remove_file(at("pasta/dentro/a.txt")).unwrap();
    std::fs::create_dir(&elsewhere).unwrap();
    for inside in [false, true] {
        let before = lstat(&folder).unwrap();
        let linked = || {
            drop(in_place(&folder, &elsewhere));
            Ok(1)
        };
        let read = if inside {
            settled_inside(&folder, |_| linked())
        } else {
            settled(&folder, |_| linked())
        };
        assert!(read.is_err(), "{inside}: {read:?}");
        let after = lstat(&folder).unwrap();
        assert_eq!(after.kind, Kind::Link, "the control");
        assert_eq!(after.stamp.identity, before.stamp.identity, "the control");
        std::fs::remove_dir(&folder).unwrap();
        std::fs::create_dir(&folder).unwrap();
    }
}

/// The rules of any folder must be plain files with no other name and at most the size of a
/// text: Git would read them as they are, through a link too. Otherwise the status refuses with
/// its own reason.
#[test]
fn rules_that_are_no_plain_file_refuse() {
    let Some(fixture) = Fixture::new("read-rules") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    fixture.write("pasta/a.txt", "um\n");
    fixture.write("nova/a.txt", "um\n");
    fixture.git(&["add", "--", "pasta"], b"");
    let root = fixture.root();
    let status = || {
        let cancel = AtomicBool::new(false);
        run(&mut GitStore::new(), Request::Status, &root, &cancel).map(|_| ())
    };
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let text = |bytes: usize| "#".repeat(bytes);
    let twin = paths::join(&fixture.base, "twin");
    std::fs::write(&twin, "*.b\n").unwrap();
    let refused = GitFailure::with(GitError::Unsupported, GitReason::WorktreeRules);
    for name in ["pasta/.gitignore", "nova/.gitattributes", ".gitattributes"] {
        let path = join(&fixture.repo, name);
        fixture.write(name, &text(TEXT));
        assert_eq!(status(), Ok(()), "the control: {name}");
        fixture.write(name, &text(TEXT + 1));
        assert_eq!(status(), Err(refused), "{name}: too long");
        std::fs::remove_file(&path).unwrap();
        std::fs::hard_link(&twin, &path).unwrap();
        assert_eq!(status(), Err(refused), "{name}: another name");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(status(), Err(refused), "{name}: a folder");
        std::fs::remove_dir(&path).unwrap();
        junction(&path, &elsewhere);
        assert_eq!(status(), Err(refused), "{name}: a link");
        std::fs::remove_dir(&path).unwrap();
    }
    assert_eq!(status(), Ok(()), "the control");
}

/// A changed file that cannot be read as a write needs it, too long here, offers no action and
/// says why; the ones beside it, and the ones of other folders, keep theirs.
#[test]
fn a_file_that_is_refused_withholds_its_own_action() {
    let Some(fixture) = Fixture::new("read-authority") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    for name in ["pasta/a.txt", "pasta/b.txt", "pasta/c.txt", "d.txt"] {
        fixture.write(name, "um\n");
    }
    fixture.git(&["add", "--all"], b"");
    for name in ["pasta/a.txt", "pasta/c.txt", "d.txt"] {
        fixture.write(name, "dois\n");
    }
    fixture.write("pasta/b.txt", &"b".repeat(TEXT + 1));
    let mut store = GitStore::new();
    let status = status_of(&mut store, &fixture.root());
    assert_eq!(rows(&status).len(), 4);
    let long = change(&status, "pasta/b.txt");
    assert_eq!((long.stage, long.unstage), (false, false));
    assert_eq!(long.action_reason, Some(OUT_OF_BOUNDS));
    for name in ["pasta/a.txt", "pasta/c.txt", "d.txt"] {
        let change = change(&status, name);
        assert_eq!((change.stage, change.unstage), (true, true), "{name}");
        assert_eq!(change.action_reason, None, "{name}");
    }
    let files = &store.authority.as_ref().unwrap().files;
    assert!(files.len() == 3 && !files.contains_key(&long.id));
}

/// A folder of the metadata that is a link is refused before anything is looked for in it, as it
/// can lead to another computer.
#[test]
fn the_metadata_is_looked_for_beyond_no_link() {
    let Some(fixture) = Fixture::new("read-metadata") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    let status = |store: &mut GitStore| {
        note();
        run(store, Request::Status, &root, &AtomicBool::new(false)).map(|_| ())
    };
    for name in FOLDERS {
        let path = metadata(&fixture, &name.replace('/', "\\"));
        if !exists(&path).unwrap() {
            std::fs::create_dir(&path).unwrap();
        }
        if name != "reftable" {
            assert_eq!(status(&mut GitStore::new()), Ok(()), "the control: {name}");
            assert!(!below(&path).is_empty(), "the control: {name}");
        }
        redirect(&path, &elsewhere);
        let mut store = GitStore::new();
        let refused = Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata));
        assert_eq!(status(&mut store), refused, "{name}");
        assert_eq!(below(&path), Vec::<String>::new(), "{name}");
        assert_eq!(programs(&mut store), 0, "{name}");
        restore(&path, &elsewhere);
    }
    // One further down, that a listing still calls a folder.
    let empty = metadata(&fixture, r"refs\vazia");
    for folder in [&empty, &elsewhere] {
        std::fs::create_dir(folder).unwrap();
    }
    assert_eq!(status(&mut GitStore::new()), Ok(()), "the control");
    assert!(!below(&empty).is_empty(), "the control");
    let held = in_place(&empty, &elsewhere);
    let listed = std::fs::read_dir(metadata(&fixture, "refs")).unwrap();
    let mut late = listed
        .map(Result::unwrap)
        .filter(|e| e.file_name() == "vazia");
    let late = late.next().unwrap().file_type().unwrap();
    assert!(late.is_dir(), "the control: the listing is late");
    assert!(status(&mut GitStore::new()).is_err());
    assert_eq!(below(&empty), Vec::<String>::new());
    drop(held);
    std::fs::remove_dir(&empty).unwrap();
}

/// The files of the metadata have one bound together, whatever each takes; and metadata that
/// changed while Git read the project makes the status stale.
#[test]
fn the_metadata_has_a_bound_and_stays() {
    let Some(fixture) = Fixture::new("read-bound") else {
        return;
    };
    fixture.repo_teste();
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let status = |store: &mut GitStore| run(store, Request::Status, &root, &cancel).map(|_| ());
    let exclude = metadata(&fixture, "info/exclude");
    std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
    std::fs::write(&exclude, "*.a\n").unwrap();
    let mut store = GitStore::new();
    edit_at("status", true, move || {
        std::fs::write(exclude, "*.b\n").unwrap()
    });
    assert_eq!(status(&mut store), Err(GitFailure::stale()));
    assert!(edited() && store.status.is_none());
    assert_eq!(status(&mut store), Ok(()), "the control");
    for name in ["index", "packed-refs"] {
        let file = std::fs::File::create(metadata(&fixture, name)).unwrap();
        file.set_len(METADATA as u64 / 2 + 1).unwrap();
    }
    let limited = status(&mut GitStore::new()).map_err(|refusal| refusal.kind);
    assert_eq!(limited, Err(GitError::Limit));
    // The copy has the bound too: what it copies may have grown since that look.
    let mut run = probe(&root, &cancel);
    let copied = run.private_copy(&root.path, &join(&fixture.repo, ".git"), false);
    std::fs::remove_dir_all(run.temporary.take().unwrap()).unwrap();
    assert_eq!(
        copied.err().map(|refusal| refusal.kind),
        Some(GitError::Limit)
    );
}

/// The private folder is never made inside the project, whose own Git and tools would find it.
#[test]
fn no_private_folder_is_made_in_the_project() {
    let Some(fixture) = Fixture::new("read-scratch") else {
        return;
    };
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let above = paths::parent(&scratch_base().unwrap()).unwrap().to_owned();
    for (path, made) in [(&fixture.repo, true), (&above, false)] {
        let private = probe(&root, &cancel).private_folder(path);
        if let Ok((temporary, _)) = &private {
            std::fs::remove_dir_all(temporary).unwrap();
        }
        assert_eq!(private.is_ok(), made, "{path}");
    }
}

/// A write that the status does not offer, or whose file is another one by now, is refused
/// before any program starts.
#[test]
fn a_write_that_is_not_offered_starts_nothing() {
    let Some(fixture) = Fixture::new("read-offered") else {
        return;
    };
    fixture.repo_teste();
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut store = GitStore::new();
    let status = status_of(&mut store, &root);
    let id = |name: &str| change(&status, name).id;
    let mut refused = |request| {
        let result = run(&mut store, request, &root, &cancel).map(|_| ());
        (result, programs(&mut store))
    };
    let unsupported = GitFailure::with(GitError::Unsupported, GitReason::Metadata);
    let unsupported = (Err(unsupported), 0);
    assert_eq!(refused(Request::Unstage(id("docs/notas.txt"))), unsupported);
    assert_eq!(refused(Request::Unstage(id("src/main.ts"))), unsupported);
    assert_eq!(refused(Request::Stage(id("LEIA-ME.md"))), unsupported);
    fixture.write("src/main.ts", "outro\n");
    let stale = (Err(GitFailure::stale()), 0);
    assert_eq!(refused(Request::Stage(id("src/main.ts"))), stale);
}
