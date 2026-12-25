//! The ignore answers the walk asks for and keeps ([`super`]): what decides them, what is asked
//! again and what is not.
#![cfg(windows)]

use std::sync::atomic::AtomicBool;

use geppio_core::git::config::RefStorage;
use geppio_core::git::format::ObjectFormat;
use geppio_core::git::left_out::LeftOut;

use super::super::tests::{Fixture, probe, rows, status_of};
use super::super::tests_in_place::{edit_at, edited, junction, metadata, redirect, restore};
use super::super::tests_places::below;
use super::super::tests_scoped::{has, plain_status, programs, said, whole};
use super::super::tests_tracked::{beside_unknown, nested};
use super::super::{GitStatus, GitStore, OBJECTS_EDIT, Request, Stamp, run};
use super::tests::{FIRST, tree, walked};
use super::*;
use crate::host_fs::asked::note;

/// The programs a status starts, and what it says, which is what plain Git does.
fn spent(store: &mut GitStore, fixture: &Fixture) -> (u32, GitStatus) {
    let status = said(status_of(store, &fixture.root()));
    assert_eq!(rows(&status), plain_status(fixture, &[]).0);
    (programs(store), status)
}

/// An answer stands while its place is of the same kind and the rules that reach it are the
/// same, with Git's version and configuration: a change to the rules of a folder above it or of
/// the metadata asks again and shows, and so does its end. Rules that do not reach it,
/// attributes and files do not ask.
#[test]
fn what_decides_an_answer_asks_again() {
    let Some(fixture) = tree("walk-again") else {
        return;
    };
    let mut store = GitStore::new();
    let first = spent(&mut store, &fixture).1;
    assert_eq!(spent(&mut store, &fixture).0, 1, "the control");
    let rules = std::fs::read_to_string(join(&fixture.repo, RULES[0])).unwrap();
    for (file, before, more, hidden) in [
        ("a/b/c/.gitignore", "", "nova/", "?? a/b/c/nova/x.txt"),
        ("a/.gitignore", "", "nova/", "?? a/b/nova/x.txt"),
        (".gitignore", &rules, "/nova/", "?? nova/um/dois/tres/x.txt"),
        (
            ".git/info/exclude",
            "privada/\n",
            "a/nova",
            "?? a/nova/x.txt",
        ),
    ] {
        fixture.write(file, before);
        let shown = spent(&mut store, &fixture).1;
        assert!(has(&shown, hidden), "the control: {file}");
        spent(&mut store, &fixture);
        fixture.write(file, &format!("{before}{more}\n"));
        let (asked, shown) = spent(&mut store, &fixture);
        assert!(asked > 1 && !has(&shown, hidden), "{file}: {shown:?}");
        assert_eq!(spent(&mut store, &fixture).0, 1, "{file}, again");
        fixture.write(file, before);
        let (asked, shown) = spent(&mut store, &fixture);
        assert!(asked > 1 && has(&shown, hidden), "{file}: {shown:?}");
        if before.is_empty() {
            std::fs::remove_file(join(&fixture.repo, file)).unwrap();
        }
        spent(&mut store, &fixture);
    }
    assert_eq!(spent(&mut store, &fixture), (1, first));
    // The configuration and its formats are two questions more.
    let config = metadata(&fixture, "config");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("{text}[core]\n\tignorecase = false\n")).unwrap();
    assert!(spent(&mut store, &fixture).0 > 3);
    for (file, text) in [
        ("Caixa/x.log/.gitignore", "*.log\n"),
        ("dois/.gitignore", "*.log\n"),
        (".gitattributes", "*.png binary\n"),
        ("a/b/c/nova/y.txt", "y\n"),
    ] {
        fixture.write(file, "");
        spent(&mut store, &fixture);
        fixture.write(file, text);
        assert_eq!(spent(&mut store, &fixture).0, 1, "{file}");
    }
}

/// New folders whose names pass the bound of an ordinary answer of Git are one question too,
/// as a large project has them before its first commit, and so are those it ignores.
#[test]
fn many_new_folders_are_one_question() {
    let Some(fixture) = Fixture::new("walk-many") else {
        return;
    };
    fixture.repo_teste();
    fixture.write(".gitignore", "*x/\n");
    let mut ignored = 0;
    for n in 0..2_400 {
        let end = if n % 100 == 0 { 'y' } else { 'x' };
        let name = format!("{}{n:04}{end}", "n".repeat(230));
        std::fs::create_dir(host(&join(&fixture.repo, &name)).unwrap()).unwrap();
        ignored += if end == 'x' { name.len() } else { 0 };
    }
    assert!(ignored > OUTPUT, "the control");
    let mut store = GitStore::new();
    status_of(&mut store, &fixture.root());
    assert_eq!(programs(&mut store), FIRST + 1);
    // The root, `src`, `docs` and the ones not ignored.
    assert_eq!(store.base.unwrap().visited.len(), 3 + 24);
}

/// A look at a file that is nowhere.
fn plain_meta() -> Meta {
    Meta {
        kind: Kind::File,
        size: 1,
        modified: 1,
        stamp: Stamp {
            identity: geppio_platform::Identity {
                volume_serial: 1,
                file_index: 1,
                creation_time: 1,
                links: 1,
            },
            attributes: 0x20,
            change_time: 1,
        },
    }
}

/// Each part of what decides an answer changes it on its own: no two of them can be read as
/// others, and rules say something else in another folder.
#[test]
fn what_reaches_a_place_is_told_apart() {
    let whole = [
        reach_of("ab", "c", None),
        reach_of("a", "bc", None),
        reach_of("ab", "d", None),
        reach_of("b", "c", None),
        reach_of("ab", "c", Some(b"")),
        reach_of("ab", "c", Some(b"x")),
    ];
    let rule = |byte: u8| Rule {
        meta: plain_meta(),
        digest: [byte; 32],
    };
    let above = whole[0];
    assert_eq!(reach(above, "a", None), above);
    let below = [
        reach(above, "a", Some(&rule(1))),
        reach(above, "b", Some(&rule(1))),
        reach(above, "a", Some(&rule(2))),
        reach(whole[1], "a", Some(&rule(1))),
    ];
    let all: HashSet<Digest> = whole.into_iter().chain(below).collect();
    assert_eq!(all.len(), 10);
}

/// Answers are kept once Git's status ended and everything the walk saw was as before: rules
/// that changed meanwhile leave none.
#[test]
fn a_disturbed_status_keeps_no_answer() {
    let Some(fixture) = tree("walk-disturbed") else {
        return;
    };
    let root = fixture.root();
    let mut store = GitStore::new();
    let rules = join(&fixture.repo, ".gitignore");
    edit_at("status", true, move || {
        std::fs::write(rules, "fora/\n*.tmp/\n!fica.tmp/\n/junto/\nnova/\n").unwrap();
    });
    let result = run(&mut store, Request::Status, &root, &AtomicBool::new(false));
    assert!(edited());
    assert_eq!(result, Err(GitFailure::stale()));
    assert!(store.known.answers.is_empty());
    let status = said(status_of(&mut store, &root));
    assert!(!store.known.answers.is_empty(), "the control");
    assert_eq!(status, whole(&root));
    assert!(!has(&status, "?? nova/x.txt"), "{status:?}");
}

/// A link is asked about in each status, and what Git says of it is not kept: it can ignore a
/// link and not a folder in its place, or the other way around.
#[test]
fn a_link_is_asked_about_each_time() {
    let Some(fixture) = Fixture::new("walk-link-asked") else {
        return;
    };
    fixture.repo_teste();
    fixture.write("nova/a.txt", "um\n");
    fixture.write(".gitignore", "/salto\n");
    let beyond = paths::join(&fixture.base, "beyond");
    std::fs::create_dir(&beyond).unwrap();
    junction(&join(&fixture.repo, "salto"), &beyond);
    let mut store = GitStore::new();
    let (asked, first) = spent(&mut store, &fixture);
    assert_eq!(asked, FIRST + 1);
    for _ in 0..2 {
        assert_eq!(spent(&mut store, &fixture), (2, first.clone()));
    }
    let kept = |name: &str| store.known.answers.contains_key(name);
    assert_eq!((kept("nova"), kept("salto")), (true, false));
}

/// What is kept about a folder says nothing of a link in its place, which leads to a repository
/// elsewhere: the link is refused before Git's status starts.
#[test]
fn an_answer_about_a_folder_is_none_about_a_link() {
    let Some(fixture) = Fixture::new("walk-link-answer") else {
        return;
    };
    let far = beside_unknown(&fixture);
    fixture.write("nova/a.txt", "um\n");
    let (root, link) = (fixture.root(), join(&fixture.repo, "salto"));
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    // The answers of folders that the rules of this project do not ignore.
    let ignored = (store.known.answers["nova"].0, Answer::Ignores);
    let visited = |store: &GitStore| store.base.as_ref().unwrap().visited.contains("nova");
    assert!(visited(&store), "the control");
    let mut plant = |name: &str| store.known.answers.insert(name.to_owned(), ignored);
    plant("nova");
    plant("salto");
    let mut linked = store.clone();
    status_of(&mut store, &root);
    assert!(!visited(&store), "the control: it is used for a folder");
    let beyond = paths::join(&fixture.base, "beyond");
    nested(&beyond, &far);
    junction(&link, &beyond);
    // Git found the repository its `.git` names: it shows the folder and nothing in it.
    let shown = plain_status(&fixture, &[]).0;
    assert!(shown.contains(&"?? salto/".to_owned()), "{shown:?}");
    edit_at("status", false, || {});
    let result = run(&mut linked, Request::Status, &root, &AtomicBool::new(false));
    assert_eq!(result, Err(refused(GitReason::WorktreeRedirect)));
    assert!(!edited(), "Git's status did not start");
    OBJECTS_EDIT.with(|e| *e.borrow_mut() = None);
}

/// Git may have been asked about a link in a folder's place, and answered of what the link leads
/// to. An answer stands only where the folder is as it was before the question, whether it says
/// that Git ignores the folder or not.
#[test]
fn an_answer_is_of_the_folder_that_was_there() {
    let Some(fixture) = Fixture::new("walk-before") else {
        return;
    };
    fixture.init(ObjectFormat::Sha1, RefStorage::Files);
    fixture.write(".gitignore", "/fora/\n");
    for name in ["fora/a.txt", "nova/a.txt"] {
        fixture.write(name, "um\n");
    }
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    run.executable.clone_from(&fixture.executable);
    let git = join(&fixture.repo, ".git");
    run.private_copy(&root.path, &git, false).unwrap();
    let mut kept = |changed: &str| {
        let mut tree = walked(&mut run, &[]).unwrap();
        for (name, before) in &mut tree.before {
            before.stamp.change_time += u64::from(name == changed);
        }
        let kept = tree.answers(&root.path, run.stop()).unwrap();
        ["fora", "nova"].map(|name| match kept[name] {
            (Some(_), answer) => Some(answer == Answer::Ignores),
            (None, _) => None,
        })
    };
    assert_eq!(kept(""), [Some(true), Some(false)], "the control");
    assert_eq!(kept("fora"), [None, Some(false)]);
    assert_eq!(kept("nova"), [Some(true), None]);
    std::fs::remove_dir_all(run.temporary.take().unwrap()).unwrap();
}

/// A link that Git ignores is compared like the ones the walk takes: one that is another, or
/// that changed, once Git's status ended makes the answer stale.
#[test]
#[allow(clippy::permissions_set_readonly_false)]
fn an_ignored_link_that_changes_is_noticed() {
    let Some(fixture) = Fixture::new("walk-link-ignored") else {
        return;
    };
    fixture.repo_teste();
    fixture.write(".gitignore", "/salto\n");
    let link = join(&fixture.repo, "salto");
    let beyond = paths::join(&fixture.base, "beyond");
    std::fs::create_dir(&beyond).unwrap();
    junction(&link, &beyond);
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    // The link alone, whatever else its folder tells.
    let left = Worktree {
        passed: vec![(link.clone(), lstat(&link).unwrap())],
        ..Worktree::default()
    };
    assert_eq!(probe(&root, &cancel).verify(&left), Ok(()));
    std::fs::remove_dir(&link).unwrap();
    junction(&link, &beyond);
    let checked = probe(&root, &cancel).verify(&left);
    assert_eq!(checked, Err(GitFailure::stale()));
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    for read_only in [true, false] {
        let link = link.clone();
        // The link itself takes the mark, and nothing changes in its folder.
        edit_at("status", true, move || {
            let mut marks = std::fs::symlink_metadata(&link).unwrap().permissions();
            marks.set_readonly(read_only);
            std::fs::set_permissions(&link, marks).unwrap();
        });
        let result = run(&mut store, Request::Status, &root, &cancel);
        assert!(edited());
        assert_eq!(result, Err(GitFailure::stale()), "{read_only}");
        status_of(&mut store, &root);
    }
}

/// An ignored folder is no part of the checks: one that changes while Git reads disturbs
/// nothing, and is asked about again by the next status, once. It is left out all the same: a
/// program that fills it has nothing told of it.
#[test]
fn an_ignored_folder_that_changed_is_asked_about_again() {
    let Some(fixture) = Fixture::new("walk-left") else {
        return;
    };
    fixture.repo_teste();
    fixture.write(".gitignore", "/fora/\n/longe/\n");
    for name in ["fora/a.txt", "longe/a.txt", "nova/a.txt"] {
        fixture.write(name, "um\n");
    }
    let mut store = GitStore::new();
    let more = join(&fixture.repo, "fora/b.txt");
    edit_at("status", true, move || {
        std::fs::write(more, "um\n").unwrap()
    });
    let (asked, first) = spent(&mut store, &fixture);
    assert!(edited());
    assert_eq!(asked, FIRST + 1);
    let kept = |name: &str| store.known.answers[name].0.is_some();
    assert_eq!(["fora", "longe", "nova"].map(kept), [false, true, true]);
    assert_eq!(*store.left_out(), LeftOut::of(["fora", "longe"]));
    assert_eq!(spent(&mut store, &fixture), (2, first.clone()));
    assert_eq!(spent(&mut store, &fixture), (1, first));
}

/// Git reads the rules on the way to the names it is asked about, so it is asked only while the
/// folders the walk saw are as they were, and each place asked about is still what the listing
/// said. Nothing is looked for in a link, nor in a folder that became one.
#[test]
fn a_question_waits_for_the_checks() {
    let Some(fixture) = Fixture::new("walk-question") else {
        return;
    };
    fixture.write("pasta/dentro/um.txt", "um\n");
    fixture.write("nova/a.txt", "um\n");
    let at = |name: &str| join(&fixture.repo, name);
    junction(&at("salto"), &at("nova"));
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    let mut tree = Worktree {
        folders: vec![Folder::at(&at("pasta"), "pasta").unwrap().unwrap()],
        ..Worktree::default()
    };
    // This run has no private folder to ask Git from, and says so as it would start.
    let started = Some(GitError::Invalid.into());
    run.nodes = 0;
    let mut asked = |name: &str, kind| {
        let place = Place {
            name: name.to_owned(),
            kind,
            depth: 1,
            hidden: false,
            reach: [0; 32],
        };
        let kept = Answers::new();
        run.unignored(&root.path, vec![place], &kept, &mut tree)
            .err()
    };
    let stale = Some(GitFailure::stale());
    assert_eq!(asked("nova", Kind::Directory), started, "the control");
    assert_eq!(asked("salto", Kind::Link), started, "the control");
    note();
    assert_eq!(asked("salto", Kind::Directory), stale);
    assert_eq!(below(&at("salto")), Vec::<String>::new());
    assert_eq!(asked("nova", Kind::Link), stale);
    assert_eq!(
        asked("pasta/dentro", Kind::Directory),
        started,
        "the control"
    );
    redirect(&at("pasta"), &at("longe"));
    note();
    assert_eq!(asked("pasta/dentro", Kind::Directory), stale);
    assert_eq!(below(&at("pasta")), Vec::<String>::new());
    restore(&at("pasta"), &at("longe"));
    assert_eq!(asked("nova", Kind::Directory), stale, "moved and back");
}
