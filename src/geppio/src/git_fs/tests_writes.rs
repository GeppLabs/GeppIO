//! What a write asks Git before it decides ([`super::whole`]), on real repositories: the rows of
//! the tracked files, for which Git looks for no new file.
#![cfg(windows)]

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
