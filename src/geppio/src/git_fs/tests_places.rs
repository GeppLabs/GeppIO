//! What a status asked about some files alone ([`super::scoped`]) looks at on the disk, before
//! Git starts and after it ended, on real repositories: each place where Git could leave the
//! project, and all that the answer was given from. [`super::tests_scoped`] has the answers.
#![cfg(windows)]

use geppio_core::git::config::RefStorage;

use super::tests::{Fixture, probe, status_of};
use super::tests_in_place::{
    edit_at, edited, entries, junction, metadata, plain, plain_with, redirect, restore,
};
use super::tests_scoped::{ask, asked, has, plain_status, programs, said, whole};
use super::tests_tracked::{beside_unknown, nested};
use super::*;
use crate::host_fs::asked::{note, noted};

const SHA1: ObjectFormat = ObjectFormat::Sha1;
/// The files' answer is not enough: found so before Git started, or once it had ended.
const NOT_STARTED: (Reply, u32) = (Reply::Everything, 0);
const NOT_TAKEN: (Reply, u32) = (Reply::Everything, 1);

/// What changes, the file asked about, and the change.
type Case = (&'static str, &'static str, Box<dyn FnOnce()>);

/// The answer about `files` and the programs it started.
fn told(store: &mut GitStore, root: &Root, files: &[&str]) -> (Reply, u32) {
    let answer = ask(store, root, files);
    (answer, programs(store))
}

/// How many paths plain Git visits when it is asked about `file` alone.
fn visited(fixture: &Fixture, file: &str) -> u32 {
    let trace = paths::join(&fixture.base, "trace.txt");
    let mut args = vec!["--no-optional-locks"];
    args.extend(STATUS);
    args.extend(["--", file]);
    let output = plain_with(fixture, &args, &[("GIT_TRACE2_PERF", &trace)]);
    assert!(output.status.success(), "{output:?}");
    let text = std::fs::read_to_string(&trace).unwrap();
    std::fs::remove_file(&trace).unwrap();
    let counts = text.lines().filter_map(|l| l.rsplit_once("paths-visited:"));
    counts.map(|(_, n)| n.trim().parse::<u32>().unwrap()).sum()
}

/// Asked about `foo.txt`, Git lists the folders of the index named `foo` and `foo.txt.d`, and
/// those inside it, through a junction too: one there is refused before Git starts and after
/// it. A file beside none of them is answered meanwhile.
#[test]
fn a_folder_beside_the_file_may_be_no_link() {
    let Some(fixture) = Fixture::new("places-beside") else {
        return;
    };
    fixture.repo_teste();
    for name in [
        "foo.txt",
        "foo/a.txt",
        "foo.txt.d/a.txt",
        "foo.txt.d/b/a.txt",
    ] {
        fixture.write(name, "um\n");
    }
    fixture.git(&["add", "--", "foo.txt", "foo", "foo.txt.d"], b"");
    fixture.git(&["commit", "--quiet", "--message=Pastas"], b"");
    let root = fixture.root();
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    let mut store = GitStore::new();
    for place in ["foo", "foo.txt.d", "foo.txt.d/b"] {
        status_of(&mut store, &root);
        fixture.write("foo.txt", &format!("{place}\n"));
        let shown = asked(&mut store, &root, &["foo.txt"]);
        assert_eq!(programs(&mut store), 1);
        assert_eq!(said(shown), whole(&root), "{place}");
        let at = join(&fixture.repo, place);
        redirect(&at, &elsewhere);
        let through = visited(&fixture, "foo.txt");
        let more = paths::join(&elsewhere, "mais.txt");
        std::fs::write(&more, "x\n").unwrap();
        let control = visited(&fixture, "foo.txt");
        assert_eq!(
            control,
            through + 1,
            "the control: Git goes through {place}"
        );
        std::fs::remove_file(&more).unwrap();
        assert_eq!(
            told(&mut store, &root, &["foo.txt"]),
            NOT_STARTED,
            "{place}"
        );
        let both = ["package.json", "foo.txt"];
        assert_eq!(told(&mut store, &root, &both), NOT_STARTED, "{place}");
        asked(&mut store, &root, &["package.json"]);
        restore(&at, &elsewhere);
        // The same right before Git starts.
        let (from, to) = (at.clone(), elsewhere.clone());
        edit_at("status", true, move || redirect(&from, &to));
        assert_eq!(told(&mut store, &root, &["foo.txt"]), NOT_TAKEN, "{place}");
        assert!(edited());
        restore(&at, &elsewhere);
        // Gone, Git finds nothing to list.
        std::fs::rename(&at, &elsewhere).unwrap();
        asked(&mut store, &root, &["foo.txt"]);
        std::fs::rename(&elsewhere, &at).unwrap();
    }
}

/// Every folder on the way counts, not only the one that holds the file, and a `.git` in any
/// letter case.
#[test]
fn a_nested_repository_higher_on_the_way_is_seen() {
    let Some(fixture) = Fixture::new("places-way") else {
        return;
    };
    let far = beside_unknown(&fixture);
    fixture.write("nova/dentro/fundo/x.txt", "x\n");
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    let file = ["nova/dentro/fundo/x.txt"];
    let own = |status: &GitStatus| has(status, "?? nova/dentro/fundo/x.txt");
    assert!(own(&asked(&mut store, &root, &file)));
    let (open, _) = plain_status(&fixture, &file);
    for folder in ["nova", "nova/dentro"] {
        let at = join(&fixture.repo, folder);
        nested(&at, &far);
        let mark = paths::join(&at, ".git");
        assert_ne!(
            plain_status(&fixture, &file).0,
            open,
            "the control: {folder}"
        );
        assert_eq!(told(&mut store, &root, &file), NOT_STARTED, "{folder}");
        let upper = paths::join(&at, ".GIT");
        std::fs::rename(&mark, &upper).unwrap();
        assert_eq!(told(&mut store, &root, &file), NOT_STARTED, "{folder}/.GIT");
        std::fs::remove_file(&upper).unwrap();
        assert!(own(&asked(&mut store, &root, &file)), "{folder}");
    }
}

/// A junction in the file's own place is no plain file, although it is no folder either.
#[test]
fn a_link_in_the_file_s_place_asks_for_everything() {
    let Some(fixture) = Fixture::new("places-link") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    let beyond = paths::join(&fixture.base, "beyond");
    std::fs::create_dir(&beyond).unwrap();
    let at = join(&fixture.repo, "elo.txt");
    junction(&at, &beyond);
    assert_eq!(told(&mut store, &root, &["elo.txt"]), NOT_STARTED);
    std::fs::remove_dir(&at).unwrap();
    asked(&mut store, &root, &["elo.txt"]);
}

/// What changes while Git runs, although nothing on the way is refused by itself: the answer
/// is not taken. The same file is answered before each change.
#[test]
fn a_change_during_the_run_is_not_taken() {
    let Some(fixture) = Fixture::new("places-during") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let path = |name: &str| join(&fixture.repo, name);
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    // A folder that status did not visit: its rules are compared only around the run.
    fixture.write("nova/x.txt", "x\n");
    let branch = metadata(&fixture, "refs/heads/outra");
    let commit = std::fs::read(metadata(&fixture, "refs/heads/main")).unwrap();
    let (folder, moved) = (path("src"), path("antes"));
    let (file, rules) = (path("package.json"), path("nova/.gitignore"));
    let (kept, new, old) = (branch.clone(), folder.clone(), moved.clone());
    let place = path("src/util.ts");
    let cases: [Case; 5] = [
        (
            "a reference",
            "package.json",
            Box::new(move || std::fs::write(kept, commit).unwrap()),
        ),
        (
            "new rules",
            "nova/x.txt",
            Box::new(move || std::fs::write(rules, "# nada\n").unwrap()),
        ),
        (
            "another folder with the same files",
            "src/util.ts",
            Box::new(move || {
                std::fs::rename(&new, &old).unwrap();
                std::fs::create_dir(&new).unwrap();
                for name in ["main.ts", "util.ts"] {
                    std::fs::copy(paths::join(&old, name), paths::join(&new, name)).unwrap();
                }
            }),
        ),
        (
            "an empty folder in the file's place",
            "src/util.ts",
            Box::new(move || {
                std::fs::remove_file(&place).unwrap();
                std::fs::create_dir(&place).unwrap();
            }),
        ),
        (
            "the file gone",
            "package.json",
            Box::new(move || std::fs::remove_file(file).unwrap()),
        ),
    ];
    for (case, file, edit) in cases {
        asked(&mut store, &root, &[file]);
        edit_at("status", true, edit);
        assert_eq!(told(&mut store, &root, &[file]), NOT_TAKEN, "{case}");
        assert!(edited(), "{case}");
        match case {
            "a reference" => std::fs::remove_file(&branch).unwrap(),
            "new rules" => std::fs::remove_file(path("nova/.gitignore")).unwrap(),
            "another folder with the same files" => {
                std::fs::remove_dir_all(&folder).unwrap();
                std::fs::rename(&moved, &folder).unwrap();
            }
            _ => {}
        }
    }
}

/// Another program in Git's place, and a configuration whose formats Git does not confirm:
/// nothing is asked with the first, and the objects are not named with the second.
#[test]
fn what_the_last_status_confirmed_is_confirmed_again() {
    let Some(fixture) = Fixture::new("places-confirmed") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    let file = ["package.json"];
    asked(&mut store, &root, &file);
    // The launcher, and the program it starts.
    let programs = store.base.as_ref().unwrap().program.0.len();
    assert!(programs > 1);
    for at in 0..programs {
        let mut other = store.clone();
        other.base.as_mut().unwrap().program.0[at].1.change_time += 1;
        assert_eq!(told(&mut other, &root, &file), NOT_STARTED);
    }
    let mut other = store.clone();
    let config = &mut other.base.as_mut().unwrap().config;
    *config = config.replace("formatversion = 0", "formatversion = 1");
    config.push_str("[extensions]\nobjectformat = sha256\n");
    edit_at("status", false, || {});
    assert_eq!(told(&mut other, &root, &file), NOT_TAKEN);
    assert!(!edited(), "the status itself did not start");
    OBJECTS_EDIT.with(|e| *e.borrow_mut() = None);
}

/// The paths below `folder` that were asked of the disk since [`note`] began, and
/// its own where it was listed or resolved.
pub(super) fn below(folder: &str) -> Vec<String> {
    let start = format!("{folder}\\");
    let asked = noted();
    asked
        .into_iter()
        .filter(|p| p.starts_with(&start))
        .collect()
}

/// A folder that became a link is refused before anything is looked for in it, as a link can
/// lead to another computer: on the way to the file, beside it and in the metadata; before Git
/// starts, and once it ended.
#[test]
fn nothing_is_looked_for_beyond_a_link() {
    let Some(fixture) = Fixture::new("places-beyond") else {
        return;
    };
    fixture.repo_teste();
    for name in ["foo.txt", "foo.txt.d/b/a.txt", "nova/dentro/a.txt"] {
        fixture.write(name, "um\n");
    }
    fixture.git(&["add", "--", "foo.txt", "foo.txt.d", "nova"], b"");
    let root = fixture.root();
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    let mut store = GitStore::new();
    for (folder, file) in [
        ("nova", "nova/dentro/a.txt"),
        ("nova/dentro", "nova/dentro/a.txt"),
        ("foo.txt.d", "foo.txt"),
        (".git/info", "foo.txt"),
        (".git/refs", "foo.txt"),
        (".git/objects", "foo.txt"),
        (".git/objects/info", "foo.txt"),
        (".git/objects/pack", "foo.txt"),
    ] {
        let at = join(&fixture.repo, folder);
        status_of(&mut store, &root);
        note();
        asked(&mut store, &root, &[file]);
        // Of the packs' folder only the times are asked.
        let within = !below(&at).is_empty();
        assert_eq!(
            within,
            folder != ".git/objects/pack",
            "the control: {folder}"
        );
        redirect(&at, &elsewhere);
        note();
        assert_eq!(told(&mut store, &root, &[file]), NOT_STARTED, "{folder}");
        assert_eq!(below(&at), Vec::<String>::new(), "{folder}, before");
        restore(&at, &elsewhere);
        status_of(&mut store, &root);
        let (from, to) = (at.clone(), elsewhere.clone());
        edit_at("status", true, move || {
            redirect(&from, &to);
            note();
        });
        assert_eq!(told(&mut store, &root, &[file]), NOT_TAKEN, "{folder}");
        assert!(edited(), "{folder}");
        assert_eq!(below(&at), Vec::<String>::new(), "{folder}, after");
        restore(&at, &elsewhere);
    }
}

/// What steers Git is told as it was before a whole status read it: a change after that status
/// last looked at the metadata, which it cannot see, is found by the first question after it.
#[test]
fn a_change_during_the_whole_status_is_found_by_the_next_question() {
    let Some(fixture) = Fixture::new("places-whole") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let exclude = metadata(&fixture, "info/exclude");
    std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
    std::fs::write(&exclude, "").unwrap();
    let (file, row) = (["docs/notas.txt"], "?? docs/notas.txt");
    let mut store = GitStore::new();
    edit_at("witnessed", true, move || {
        std::fs::write(&exclude, "docs/notas.txt\n").unwrap();
    });
    assert!(has(&status_of(&mut store, &root), row), "not seen");
    assert!(edited() && store.base.is_some());
    assert_eq!(told(&mut store, &root, &file), NOT_STARTED);
    assert!(!has(&status_of(&mut store, &root), row));
    assert!(!has(&asked(&mut store, &root, &file), row));
}

/// What is new in the object folder, in its `info` or in its `pack` is checked before Git reads
/// objects, and so is a two-digit folder that became a junction without a change to the times
/// of the folder it is in, as the system allows.
#[test]
fn every_part_of_the_object_folder_is_looked_at() {
    let Some(fixture) = Fixture::new("places-objects") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let git = metadata(&fixture, "objects");
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    let file = ["package.json"];
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    let promise = format!("pack/pack-{}.promisor", "0".repeat(40));
    for name in [promise.as_str(), "info/alternates", "info/unknown"] {
        asked(&mut store, &root, &file);
        let at = join(&git, name);
        std::fs::write(&at, "").unwrap();
        assert_eq!(told(&mut store, &root, &file), NOT_STARTED, "{name}");
        std::fs::remove_file(&at).unwrap();
    }
    asked(&mut store, &root, &file);
    let found = entries(&git);
    let two = |path: &&String| paths::basename(path).len() == 2;
    let fan_out = found.keys().find(two).cloned().unwrap();
    redirect(&fan_out, &elsewhere);
    let times = objects::times(&metadata(&fixture, "")).unwrap();
    store.base.as_mut().unwrap().objects.1 = times;
    assert_eq!(told(&mut store, &root, &file), NOT_STARTED);
    restore(&fan_out, &elsewhere);
}

/// Git tells a file changed within the second of its index by reading it, so the private index
/// has the time of the real one: a change that keeps the file's size and time shows.
#[test]
fn a_change_within_the_index_s_second_shows() {
    let Some(fixture) = Fixture::new("places-second") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    let second = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let (file, index) = (join(&fixture.repo, "a.txt"), metadata(&fixture, "index"));
    let write = |text: &str| {
        std::fs::write(&file, text).unwrap();
        set_modified(&file, second + Duration::from_millis(200)).unwrap();
    };
    write("um\n");
    fixture.git(&["add", "--", "a.txt"], b"");
    fixture.git(&["commit", "--quiet", "--message=Um"], b"");
    set_modified(&index, second + Duration::from_millis(500)).unwrap();
    let root = fixture.root();
    // A Git that compares parts of a second gets the start of it.
    let cancel = AtomicBool::new(false);
    let mut run = probe(&root, &cancel);
    let copy = run.private_copy(&root.path, &join(&fixture.repo, ".git"), false);
    std::fs::remove_dir_all(run.temporary.take().unwrap()).unwrap();
    assert_eq!(copy.unwrap().index.unwrap().1, second);
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    write("ab\n");
    let shown = asked(&mut store, &root, &["a.txt"]);
    assert!(has(&shown, " M a.txt"), "{shown:?}");
    assert_eq!(said(shown), whole(&root));
    set_modified(&index, second + Duration::from_secs(60)).unwrap();
    assert!(plain_status(&fixture, &[]).0.is_empty(), "the control");
}

/// An index too large to keep leaves no base: a save asks about everything. What makes this
/// one large are its names, of files marked to be skipped. What GeppIO leaves out of the index it
/// gives Git does not count.
#[test]
fn a_base_keeps_no_index_past_its_limit() {
    let index = |bytes: usize| Some((vec![0; bytes], std::time::UNIX_EPOCH));
    let most = geppio_core::git::limits::BASE_INDEX;
    assert!(base::fits(&None) && base::fits(&index(most)));
    assert!(!base::fits(&index(most + 1)));
    let Some(fixture) = Fixture::new("places-index") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    fixture.write("a.txt", "um\n");
    fixture.git(&["add", "--", "a.txt"], b"");
    let blob = plain(&fixture, &["rev-parse", ":a.txt"]);
    let folder = vec!["n".repeat(200); 5].join("/");
    let root = fixture.root();
    let at = metadata(&fixture, "index");
    // Their names alone are within the bound of all an operation reads.
    for (files, kept) in [(10, true), (33_000, false)] {
        let names: Vec<String> = (0..files).map(|n| format!("{folder}/{n:05}")).collect();
        let row = |name: &String| format!("100644 {}\t{name}\0", blob.trim());
        let entries: String = names.iter().map(row).collect();
        let add = ["update-index", "-z", "--index-info"];
        fixture.git(&add, entries.as_bytes());
        let skip = ["update-index", "--skip-worktree", "-z", "--stdin"];
        fixture.git(&skip, names.join("\0").as_bytes());
        fixture.git(&["commit", "--quiet", "--message=Nomes"], b"");
        let own = std::fs::read(&at).unwrap();
        assert_eq!(own.len() <= most, kept, "the control");
        let mut store = GitStore::new();
        status_of(&mut store, &root);
        assert_eq!(store.base.is_some(), kept, "{files}");
        if !kept {
            continue;
        }
        // An extension that Git passes over, and a trailer of zeros, which it does not check.
        let mut large = own[..own.len() - 20].to_vec();
        large.extend(b"ZZZZ");
        large.extend(u32::try_from(most).unwrap().to_be_bytes());
        large.resize(large.len() + most + 20, 0);
        std::fs::write(&at, large).unwrap();
        status_of(&mut store, &root);
        assert!(store.base.is_some(), "{files}");
        std::fs::write(&at, own).unwrap();
    }
}
