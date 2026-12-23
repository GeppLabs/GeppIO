//! What a write asks Git before it decides ([`super::whole`]), on real repositories: the rows of
//! the tracked files, for which Git looks for no new file; and the files that no write adds to
//! the index, as it has their names otherwise.
#![cfg(windows)]

use super::authority::{NOT_ORDINARY, OTHER_SPELLING};
use super::tests::{Fixture, rows, status_of};
use super::tests_in_place::{change, edit_at, edited, metadata, plain_with};
use super::whole::NO_NEW;
use super::*;
use geppio_core::git::config::RefStorage;
use geppio_core::git::status::relative_name;

/// The records that Git prints with a status's options and `more` ones, those of the tracked
/// files and those of the new ones; the index stays as it was.
fn printed(fixture: &Fixture, more: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut args = vec!["--no-optional-locks"];
    args.extend(STATUS);
    args.extend(more);
    let output = plain_with(fixture, &args, &[]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let records = text.split_terminator('\0').map(str::to_owned);
    records.partition(|record| !record.starts_with("? "))
}

/// Without the search for new files the rows of the tracked ones are the same, byte for byte:
/// a file renamed in the index, one renamed on the disk alone and one that the index only
/// intends to have, a conflict, a file that left the index and is still there, and a deleted
/// one whose content a new file has.
#[test]
fn new_files_change_no_row_of_a_tracked_one() {
    let Some(fixture) = Fixture::new("write-rows") else {
        return;
    };
    fixture.init(ObjectFormat::Sha1, RefStorage::Files);
    let at = |name: &str| join(&fixture.repo, name);
    let names = ["indice", "disco", "fora", "ido", "mudado", "conflito"];
    for name in names {
        fixture.write(&format!("{name}.txt"), &format!("{name}\n").repeat(20));
    }
    fixture.git(&["add", "--all"], b"");
    fixture.git(&["commit", "--quiet", "--message=Primeiro"], b"");
    for folder in ["novo", "levado"] {
        std::fs::create_dir(at(folder)).unwrap();
    }
    fixture.git(&["mv", "indice.txt", "novo/indice.txt"], b"");
    std::fs::rename(at("disco.txt"), at("levado/disco.txt")).unwrap();
    std::fs::rename(at("ido.txt"), at("levado/ido.txt")).unwrap();
    fixture.write("previsto.txt", "previsto\n");
    let intended = ["add", "--intent-to-add", "levado/disco.txt", "previsto.txt"];
    fixture.git(&intended, b"");
    fixture.git(&["rm", "--quiet", "--cached", "fora.txt"], b"");
    fixture.write("mudado.txt", "outro\n");
    let blob = fixture.git(&["rev-parse", "HEAD:conflito.txt"], b"");
    let blob = String::from_utf8(blob).unwrap();
    let blob = blob.trim_end();
    let stages = [1, 2, 3].map(|stage| format!("100644 {blob} {stage}\tconflito.txt\n"));
    let zero = "0".repeat(blob.len());
    let entries = format!("0 {zero}\tconflito.txt\n{}", stages.concat());
    fixture.git(&["update-index", "--index-info"], entries.as_bytes());
    let (tracked, new) = printed(&fixture, &[]);
    for row in ["1 .D", "1 .M", "1 .A", "1 D.", "2 R.", "2 .R", "u UU"] {
        let there = tracked.iter().any(|record| record.starts_with(row));
        assert!(there, "{row}: {tracked:?}");
    }
    let expected = ["? fora.txt", "? levado/ido.txt"];
    assert_eq!(new, expected);
    let (without, none) = printed(&fixture, &[NO_NEW]);
    assert_eq!((without, none), (tracked, Vec::new()));
}

/// Neither of the two statuses of a write looks for new files, unless its own file is one: a
/// name that no status takes, made right before one of them, is not in its answer. Only the
/// check of the folders that follows meets it.
#[test]
fn a_write_looks_for_new_files_only_when_its_own_is_one() {
    // One folder more than a name may have.
    let deep = vec!["a"; 33].join("/");
    assert!(!relative_name(&deep), "the control");
    for (name, second, expected) in [
        ("src/main.ts", false, GitError::Stale),
        ("src/main.ts", true, GitError::Stale),
        ("docs/notas.txt", false, GitError::Unsupported),
        ("docs/notas.txt", true, GitError::Stale),
    ] {
        let tag = format!("write-search-{}-{second}", name.len());
        let Some(fixture) = Fixture::new(&tag) else {
            return;
        };
        fixture.repo_teste();
        let root = fixture.root();
        let mut store = GitStore::new();
        let id = change(&status_of(&mut store, &root), name).id;
        let index = std::fs::read(metadata(&fixture, "index")).unwrap();
        let place = join(&fixture.repo, &deep);
        let appears = move || {
            std::fs::create_dir_all(paths::parent(&place).unwrap()).unwrap();
            std::fs::write(&place, "novo\n").unwrap();
        };
        if second {
            edit_at("status", true, move || edit_at("status", true, appears));
        } else {
            edit_at("status", true, appears);
        }
        let cancel = AtomicBool::new(false);
        let staged = run(&mut store, Request::Stage(id), &root, &cancel);
        assert!(edited());
        let refused = staged.map_err(|refusal| refusal.kind);
        assert_eq!(refused, Err(expected), "{name}, {second}");
        let now = std::fs::read(metadata(&fixture, "index")).unwrap();
        assert!(now == index, "nothing was written");
    }
}

/// Of a file moved without Git's knowing, one half is staged and the other is refused,
/// whichever comes first: both in the index are a rename, which no write starts from.
#[test]
fn only_one_half_of_a_file_moved_on_the_disk_is_staged() {
    for halves in [["LEIA-ME.md", "depois.md"], ["depois.md", "LEIA-ME.md"]] {
        let Some(fixture) = Fixture::new(&format!("write-moved-{}", halves[0])) else {
            return;
        };
        fixture.repo_teste();
        fixture.git(&["reset", "--quiet", "--hard"], b"");
        let at = |name: &str| join(&fixture.repo, name);
        std::fs::rename(at("LEIA-ME.md"), at("depois.md")).unwrap();
        let (root, cancel) = (fixture.root(), AtomicBool::new(false));
        let mut store = GitStore::new();
        for (half, expected) in halves
            .into_iter()
            .zip([Ok(Reply::Mutated), Err(GitError::Unsupported)])
        {
            let status = status_of(&mut store, &root);
            let id = change(&status, half).id;
            let staged = run(&mut store, Request::Stage(id), &root, &cancel);
            let staged = staged.map_err(|refusal| refusal.kind);
            assert_eq!(staged, expected, "{half}: {:?}", rows(&status));
        }
    }
}

/// A rename and a file in conflict get no action, and the status says why; the file beside them
/// does.
#[test]
fn a_rename_and_a_conflict_are_offered_no_action() {
    let Some(fixture) = Fixture::new("write-kinds") else {
        return;
    };
    fixture.init(ObjectFormat::Sha1, RefStorage::Files);
    for name in ["antes.txt", "conflito.txt", "beside.txt"] {
        fixture.write(name, &format!("{name}\n").repeat(20));
    }
    fixture.git(&["add", "--all"], b"");
    fixture.git(&["commit", "--quiet", "--message=Primeiro"], b"");
    fixture.git(&["mv", "antes.txt", "depois.txt"], b"");
    fixture.write("beside.txt", "outro\n");
    let mut store = GitStore::new();
    let root = fixture.root();
    let offered = |status: &GitStatus, name: &str| {
        let row = change(status, name);
        (row.stage || row.unstage, row.action_reason)
    };
    let status = status_of(&mut store, &root);
    assert_eq!(offered(&status, "depois.txt"), (false, Some(NOT_ORDINARY)));
    assert_eq!(offered(&status, "beside.txt"), (true, None));
    // The index of a conflict takes no write at all.
    let blob = fixture.git(&["rev-parse", "HEAD:conflito.txt"], b"");
    let blob = String::from_utf8(blob).unwrap();
    let stages = [1, 2, 3].map(|n| format!("100644 {} {n}\tconflito.txt\n", blob.trim_end()));
    let removed = format!("0 {}\tconflito.txt\n{}", "0".repeat(40), stages.concat());
    fixture.git(&["update-index", "--index-info"], removed.as_bytes());
    let status = status_of(&mut store, &root);
    for name in ["conflito.txt", "beside.txt"] {
        assert_eq!(
            offered(&status, name),
            (false, Some(NOT_ORDINARY)),
            "{name}"
        );
    }
}

/// A name that the disk takes for one of the index, and that the index does not have so, gets no
/// action, and the status says why: a file or a folder in other letter case, a file where the
/// index has a folder, and the reverse. With both names in it, Git would keep the index and no
/// write would take it any more. What is beside them is staged.
#[test]
fn a_name_the_index_has_otherwise_is_not_added() {
    // The configuration, the committed files, what the disk has instead, and the file refused.
    type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str);
    let [capital, small] = ['\u{c9}', '\u{e9}'].map(|letter| format!("{letter}.txt"));
    let cases: [Case<'_>; 5] = [
        ("false", "Foo.txt", &[("Foo.txt", "foo.txt")], "foo.txt"),
        ("true", &capital, &[(&capital, &small)], &small),
        ("false", "Foo/a.txt", &[("Foo", "foo")], "foo/a.txt"),
        ("true", "a", &[("a", "b"), ("b", "a/b.txt")], "a/b.txt"),
        ("true", "a/b.txt", &[("a", "b"), ("b/b.txt", "a")], "a"),
    ];
    for (at, (folds, committed, moves, refused)) in cases.into_iter().enumerate() {
        let Some(fixture) = Fixture::new(&format!("write-name-{at}")) else {
            return;
        };
        fixture.init(ObjectFormat::Sha1, RefStorage::Files);
        fixture.git(&["config", "core.ignorecase", folds], b"");
        fixture.write(committed, "um\n");
        fixture.git(&["add", "--all"], b"");
        fixture.git(&["commit", "--quiet", "--message=Primeiro"], b"");
        for (index, (from, to)) in moves.iter().enumerate() {
            // By way of another name: the disk takes the two for one.
            let place = |name: &str| join(&fixture.repo, name);
            let way = place(&format!("caminho-{index}"));
            std::fs::rename(place(from), &way).unwrap();
            std::fs::create_dir_all(paths::parent(&place(to)).unwrap()).unwrap();
            std::fs::rename(&way, place(to)).unwrap();
        }
        fixture.write("novo.txt", "novo\n");
        let root = fixture.root();
        let mut store = GitStore::new();
        let status = status_of(&mut store, &root);
        let row = change(&status, refused);
        assert!(!row.stage && !row.unstage, "{row:?}");
        assert_eq!(
            row.action_reason,
            Some(OTHER_SPELLING),
            "{:?}",
            rows(&status)
        );
        let index = || std::fs::read(metadata(&fixture, "index")).unwrap();
        let (before, cancel) = (index(), AtomicBool::new(false));
        let mut stage = |name: &str| {
            let request = Request::Stage(change(&status, name).id);
            run(&mut store, request, &root, &cancel).map_err(|refusal| refusal.kind)
        };
        // It has no witness, so it is refused as an old row is.
        assert_eq!(stage(refused), Err(GitError::Stale));
        assert!(index() == before, "nothing was written");
        assert_eq!(stage("novo.txt"), Ok(Reply::Mutated));
    }
}

/// The same for Unstage, which puts back the entry of a file that left the index: not beside
/// another spelling of its name.
#[test]
fn a_name_the_index_has_otherwise_is_not_put_back() {
    let Some(fixture) = Fixture::new("write-back") else {
        return;
    };
    fixture.init(ObjectFormat::Sha1, RefStorage::Files);
    fixture.git(&["config", "core.ignorecase", "false"], b"");
    fixture.write("Foo.txt", &"um\n".repeat(20));
    fixture.git(&["add", "--all"], b"");
    fixture.git(&["commit", "--quiet", "--message=Primeiro"], b"");
    fixture.git(&["rm", "--quiet", "Foo.txt"], b"");
    fixture.write("foo.txt", "outro\n");
    fixture.git(&["add", "--all"], b"");
    let root = fixture.root();
    let mut store = GitStore::new();
    let status = status_of(&mut store, &root);
    assert_eq!(rows(&status), ["A  foo.txt", "D  Foo.txt"]);
    assert_eq!(
        change(&status, "Foo.txt").action_reason,
        Some(OTHER_SPELLING)
    );
    // It has no witness, so it is refused as an old row is.
    let cancel = AtomicBool::new(false);
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    let request = Request::Unstage(change(&status, "Foo.txt").id);
    let refused = run(&mut store, request, &root, &cancel).map_err(|refusal| refusal.kind);
    assert_eq!(refused, Err(GitError::Stale));
    assert!(std::fs::read(metadata(&fixture, "index")).unwrap() == index);
    // Without the other spelling it goes back.
    for name in ["foo.txt", "Foo.txt"] {
        let status = status_of(&mut store, &root);
        let request = Request::Unstage(change(&status, name).id);
        let unstaged = run(&mut store, request, &root, &cancel);
        assert_eq!(unstaged, Ok(Reply::Mutated), "{name}");
    }
}

/// A spelling that only the write's own reading of the index takes for another's: the status
/// offers the file, and the write refuses it before anything is written.
#[test]
fn a_write_never_leaves_an_index_it_would_refuse() {
    let Some(fixture) = Fixture::new("write-sigma") else {
        return;
    };
    fixture.init(ObjectFormat::Sha1, RefStorage::Files);
    let blob = fixture.git(&["hash-object", "-w", "--stdin"], b"um\n");
    let blob = String::from_utf8(blob).unwrap();
    // A capital sigma at the end of a word is another small letter than elsewhere.
    let [held, name] = ['\u{3a3}', '\u{3c2}'].map(|letter| format!("a{letter}"));
    let entry = format!("100644 {}\t{held}\n", blob.trim_end());
    fixture.git(&["update-index", "--index-info"], entry.as_bytes());
    fixture.write(&name, "dois\n");
    let root = fixture.root();
    let mut store = GitStore::new();
    let status = status_of(&mut store, &root);
    let row = change(&status, &name);
    assert!(row.untracked && row.stage, "{:?}", rows(&status));
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    let cancel = AtomicBool::new(false);
    let staged = run(&mut store, Request::Stage(row.id), &root, &cancel);
    let refused = GitFailure::with(GitError::Unsupported, GitReason::Index);
    assert_eq!(staged, Err(refused));
    assert!(std::fs::read(metadata(&fixture, "index")).unwrap() == index);
}
