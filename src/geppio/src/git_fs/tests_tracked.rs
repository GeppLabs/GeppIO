//! What Git must not look at in the working tree ([`super::tracked`]): a submodule's folder and
//! whatever else stands in its place, a folder that only looks like a submodule's, and one that
//! only the index's own ignore rules show.
#![cfg(windows)]

use geppio_core::git::config::RefStorage;
use geppio_core::git::limits::NODES;
use geppio_core::git::listing::Tracked;

use super::tests::{Fixture, history_of, probe, real_status, rows, status_of};
use super::tests_in_place::{
    change, edit_at, edited, junction, metadata, plain, plain_with, sorted, unix,
};
use super::tests_places::below;
use super::tracked::Taken;
use super::walk::Worktree;
use super::*;
use crate::host_fs::asked::{note, noted};

const SHA1: ObjectFormat = ObjectFormat::Sha1;

/// The configuration of a repository of a version Git does not know: it warns about it as soon
/// as it opens the repository, and goes on.
const UNKNOWN: &str = "[core]\n\trepositoryformatversion = 99\n";

/// Whether plain Git, asked to ignore submodules, opens a repository of an unknown version
/// during a status of the fixture, read with its own index or with the one at `index`.
pub(super) fn opens(fixture: &Fixture, index: Option<&str>) -> bool {
    // Git takes the marks off what is on disk in a sparse checkout, which the private
    // configuration never says a project is.
    let args = [
        "-c",
        "core.sparseCheckout=false",
        "status",
        "--porcelain=v1",
        "--ignore-submodules=all",
    ];
    let index = index.map(|index| ("GIT_INDEX_FILE", index));
    let output = plain_with(fixture, &args, index.as_slice());
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).contains("version")
}

/// Where the next status run of this boundary leaves a copy of the private index it reads.
pub(super) fn private_index(fixture: &Fixture) -> String {
    let seen = paths::join(&fixture.base, "private-index");
    let copy = seen.clone();
    edit_at("status", true, move || {
        let private = LAST_TEMPORARY.with(|t| t.borrow().clone()).unwrap();
        std::fs::copy(join(&private, "repository/index"), copy).unwrap();
    });
    seen
}

/// A status of `root` from the start, and whether Git's own status started.
fn attempt(root: &Root) -> (R<Vec<String>>, bool) {
    edit_at("status", false, || {});
    let result = run(
        &mut GitStore::new(),
        Request::Status,
        root,
        &AtomicBool::new(false),
    );
    let started = edited();
    OBJECTS_EDIT.with(|e| *e.borrow_mut() = None);
    let rows = result.map(|reply| match reply {
        Reply::Status(status) => rows(status.status()),
        other => panic!("status: {other:?}"),
    });
    (rows, started)
}

/// The rows plain Git gives with the options of this boundary's status.
fn plain_rows(fixture: &Fixture) -> Vec<String> {
    let shown = plain(
        fixture,
        &[
            "-c",
            "core.quotePath=false",
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ],
    );
    sorted(&shown.lines().collect::<Vec<_>>())
}

/// A folder at `path` with a file, and a `.git` file that names the repository at `git`.
pub(super) fn nested(path: &str, git: &str) {
    let path = host(path).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(paths::join(&path, "inner.txt"), "dentro\n").unwrap();
    let named = format!("gitdir: {}\n", unix(git));
    std::fs::write(paths::join(&path, ".git"), named).unwrap();
}

/// A repository of one commit, its file changed since, and the folder of another, of an
/// unknown version.
pub(super) fn beside_unknown(fixture: &Fixture) -> String {
    fixture.init(SHA1, RefStorage::Files);
    fixture.write("a.txt", "um\n");
    fixture.git(&["add", "--all"], b"");
    fixture.git(&["commit", "--quiet", "--message=Um"], b"");
    fixture.write("a.txt", "dois\n");
    let far = paths::join(&fixture.base, "far");
    fixture.git(&["init", "--quiet", "--bare", &far], b"");
    std::fs::write(paths::join(&far, "config"), UNKNOWN).unwrap();
    far
}

/// Puts a submodule named `name` in the fixture's index, whatever Git thinks of the name.
pub(super) fn submodule(fixture: &Fixture, name: &str) {
    let head = String::from_utf8(fixture.git(&["rev-parse", "HEAD"], b"")).unwrap();
    let entry = format!("160000,{},{name}", head.trim());
    let any = ["-c", "core.protectNTFS=false"];
    let add = ["update-index", "--add", "--cacheinfo", &entry];
    fixture.git(&[&any[..], &add].concat(), b"");
}

/// A submodule is never entered: its own monitor does not start, a change inside it is not
/// shown and `.gitmodules` is a file like any other, where plain Git enters it. A `.git` file
/// in its folder that names a repository elsewhere is not followed either, which Git does even
/// when it is asked to ignore submodules.
#[test]
fn a_submodule_is_never_entered() {
    let (Some(fixture), Some(mut inner)) = (Fixture::new("submodule"), Fixture::new("inner"))
    else {
        return;
    };
    fixture.repo_teste();
    inner.repo = join(&fixture.repo, "modulo");
    std::fs::create_dir(&inner.repo).unwrap();
    inner.repo_teste();
    let marker = paths::join(&fixture.base, "ran.txt");
    let monitor = paths::join(&fixture.base, "monitor.sh");
    let text = format!("#!/bin/sh\necho ran >> '{}'\nexit 1\n", unix(&marker));
    std::fs::write(&monitor, text).unwrap();
    let head = String::from_utf8(inner.git(&["rev-parse", "HEAD"], b"")).unwrap();
    let config = metadata(&inner, "config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!("[core]\n\tfsmonitor = {}\n", unix(&monitor)));
    std::fs::write(&config, text).unwrap();
    fixture.write(
        ".gitmodules",
        "[submodule \"modulo\"]\n\tpath = modulo\n\turl = ./modulo\n\tignore = none\n",
    );
    let entry = format!("160000,{},modulo", head.trim());
    fixture.git(&["update-index", "--add", "--cacheinfo", &entry], b"");
    fixture.git(&["add", "--", ".gitmodules"], b"");
    fixture.git(&["commit", "--quiet", "--message=Modulo"], b"");
    let mut store = GitStore::new();
    let root = fixture.root();
    let status = status_of(&mut store, &root);
    assert!(
        status.changes.iter().all(|c| !c.name.starts_with("modulo")),
        "{status:?}"
    );
    // An index that names a submodule is not an ordinary one: no write is offered.
    let main = change(&status, "src/main.ts");
    assert!(!main.stage && main.action_reason.is_some(), "{main:?}");
    assert!(history_of(&mut store, &root).is_ok());
    assert!(!exists(&marker).unwrap(), "never entered");
    assert!(plain(&fixture, &["status", "--porcelain=v1"]).contains(" M modulo"));
    assert!(exists(&marker).unwrap(), "the control");
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    let git = paths::join(&inner.repo, ".git");
    std::fs::rename(&git, &elsewhere).unwrap();
    std::fs::write(&git, format!("gitdir: {}\n", unix(&elsewhere))).unwrap();
    std::fs::write(paths::join(&elsewhere, "config"), UNKNOWN).unwrap();
    assert!(opens(&fixture, None), "the control");
    let index = private_index(&fixture);
    let status = status_of(&mut store, &root);
    assert!(edited());
    assert!(!status.changes.iter().any(|c| c.name.starts_with("modulo")));
    assert!(!opens(&fixture, Some(&index)), "never followed");
}

/// A sparse index names a folder by its tree: the files it stands for are read from the
/// objects in place, with a submodule beside them too, and no write is offered. Ignore rules
/// that only the index holds, in a folder left out of the working tree, are in no one's way.
#[test]
fn a_sparse_index_is_expanded_in_place() {
    let (Some(fixture), Some(mut inner)) = (Fixture::new("sparse"), Fixture::new("sparse-inner"))
    else {
        return;
    };
    fixture.repo_teste();
    fixture.git(&["checkout", "--quiet", "--", "src/main.ts"], b"");
    fixture.write("src/.gitignore", "*.log\n");
    fixture.git(&["add", "--", "src/.gitignore"], b"");
    inner.repo = join(&fixture.repo, "docs/modulo");
    std::fs::create_dir(&inner.repo).unwrap();
    inner.init(SHA1, RefStorage::Files);
    inner.git(
        &["commit", "--quiet", "--allow-empty", "--message=Modulo"],
        b"",
    );
    let head = String::from_utf8(inner.git(&["rev-parse", "HEAD"], b"")).unwrap();
    let entry = format!("160000,{},docs/modulo", head.trim());
    fixture.git(&["update-index", "--add", "--cacheinfo", &entry], b"");
    fixture.git(&["commit", "--quiet", "--message=Modulo"], b"");
    std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
    let patterns = "/*\n!/*/\n/docs/\n";
    std::fs::write(metadata(&fixture, "info/sparse-checkout"), patterns).unwrap();
    let config = metadata(&fixture, "config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(
        "[core]\n\tsparseCheckout = true\n\tsparseCheckoutCone = true\n[index]\n\tsparse = true\n",
    );
    std::fs::write(&config, text).unwrap();
    plain(&fixture, &["read-tree", "-mu", "HEAD"]);
    let listed = plain(&fixture, &["ls-files", "--sparse"]);
    assert!(
        listed.lines().any(|l| l == "src/"),
        "the control: {listed:?}"
    );
    assert!(!exists(&join(&fixture.repo, "src")).unwrap());
    fixture.write("docs/guia.md", "# Guia novo\n");
    edit_at("ls-files", false, || {});
    let status = status_of(&mut GitStore::new(), &fixture.root());
    assert!(edited(), "only Git can list what a folder stands for");
    assert_eq!(rows(&status), real_status(&fixture));
    std::fs::write(metadata(&inner, "config"), UNKNOWN).unwrap();
    assert!(opens(&fixture, None), "the control");
    let index = private_index(&fixture);
    let mut store = GitStore::new();
    assert_eq!(status_of(&mut store, &fixture.root()), status);
    assert!(edited());
    assert!(!opens(&fixture, Some(&index)), "never entered");
    let private = &store.known.formats[0].as_ref().unwrap().1;
    assert!(!private.to_lowercase().contains("sparse"), "{private}");
    assert!(rows(&status).contains(&" M docs/guia.md".to_owned()));
    assert!(status.changes.iter().all(|c| !c.stage && !c.unstage));
}

/// The files a folder of a sparse index stands for come from a tree of the repository, which
/// may be made by anyone: more of them than an operation takes, or more of their names, one
/// whose name this boundary does not take, and names out of the order Git writes them in,
/// where Git would miss a submodule, refuse before its status starts.
#[test]
fn what_a_sparse_index_stands_for_is_checked() {
    let Some(fixture) = Fixture::new("sparse-trees") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    fixture.write("a.txt", "um\n");
    fixture.write("pasta/b.txt", "um\n");
    fixture.git(&["add", "--all"], b"");
    fixture.git(&["commit", "--quiet", "--message=Um"], b"");
    let sparse = [
        "core.sparseCheckout",
        "core.sparseCheckoutCone",
        "index.sparse",
    ];
    for name in sparse {
        fixture.git(&["config", name, "true"], b"");
    }
    std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
    std::fs::write(metadata(&fixture, "info/sparse-checkout"), "/*\n!/*/\n").unwrap();
    plain(&fixture, &["read-tree", "-mu", "HEAD"]);
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    let bytes = |name: &str| -> Vec<u8> {
        let pairs = name.as_bytes().chunks(2);
        let pair = |two: &[u8]| u8::from_str_radix(std::str::from_utf8(two).unwrap(), 16).unwrap();
        pairs.map(pair).collect()
    };
    let named = |name: &str| bytes(plain(&fixture, &["rev-parse", name]).trim());
    let (folder, blob) = (named("HEAD:pasta"), named("HEAD:a.txt"));
    let at = index.windows(20).position(|name| name == folder);
    let at = at.expect("the control: a sparse index");
    let tree = |mode: &str, names: &[&[u8]], object: &[u8]| {
        let entry = |name: &&[u8]| [mode.as_bytes(), b" ", *name, b"\0", object].concat();
        let content: Vec<u8> = names.iter().flat_map(entry).collect();
        let write = ["hash-object", "-t", "tree", "-w", "--stdin", "--literally"];
        bytes(
            String::from_utf8(fixture.git(&write, &content))
                .unwrap()
                .trim(),
        )
    };
    let ask_within = |nodes: usize, tree: &[u8], files: usize| {
        let mut forged = index[..index.len() - 20].to_vec();
        forged[at..at + 20].copy_from_slice(tree);
        forged.extend(SHA1.digest(&forged));
        std::fs::write(metadata(&fixture, "index"), forged).unwrap();
        let listed = plain(&fixture, &["ls-files", "-z"]);
        let listed = listed.split_terminator('\0').count();
        assert_eq!(listed, files + 1, "Git lists it");
        let limits = Limits {
            nodes,
            ..Limits::default()
        };
        edit_at("status", false, || {});
        let cancel = AtomicBool::new(false);
        let result = run_with(
            &mut GitStore::new(),
            Request::Status,
            &fixture.root(),
            &cancel,
            limits,
        );
        let started = edited();
        OBJECTS_EDIT.with(|e| *e.borrow_mut() = None);
        (result.map(|_| ()), started)
    };
    let ask = |names: &[&[u8]]| ask_within(30, &tree("100644", names, &blob), names.len());
    let refused = |error| (Err(error), false);
    let index_refused = GitFailure::with(GitError::Unsupported, GitReason::Index);
    assert_eq!(ask(&[b"a.txt", b"b.txt"]), (Ok(()), true), "the control");
    assert_eq!(ask(&[b"b.txt", b"a.txt"]), refused(index_refused));
    assert_eq!(ask(&[b"a\x7f.txt"]), refused(index_refused));
    let many: Vec<String> = (0..30).map(|n| format!("{n:02}.txt")).collect();
    let many: Vec<&[u8]> = many.iter().map(|name| name.as_bytes()).collect();
    assert_eq!(ask(&many[..20]), (Ok(()), true), "the control");
    let (result, started) = ask(&many);
    assert_eq!(result.map_err(|e| e.kind), Err(GitError::Limit));
    assert!(!started);
    // Each file is in 31 folders that hold no other, so a few hundred have too many names.
    let part = String::from('\u{4e2d}').repeat(63);
    let part = part.as_bytes();
    let mut deep = tree("100644", &[part], &blob);
    for _ in 0..29 {
        deep = tree("40000", &[part], &deep);
    }
    let apart: Vec<String> = (0..400).map(|n| format!("{n:063}")).collect();
    let apart: Vec<&[u8]> = apart.iter().map(|name| name.as_bytes()).collect();
    for (files, expected) in [(100, Ok(())), (400, Err(GitError::Limit))] {
        let folder = tree("40000", &apart[..files], &deep);
        let (result, started) = ask_within(NODES, &folder, files);
        assert_eq!(started, expected.is_ok(), "{files}");
        assert_eq!(result.map_err(|e| e.kind), expected, "{files}");
    }
}

/// Whatever stands in a submodule's place, Git opens nothing through it, with no run more:
/// nothing, a plain file, an empty folder and a junction to a folder whose `.git` file names a
/// repository. In conflict, where a mark says nothing, an empty folder is shown, and a `.git`
/// file and a junction refuse before Git's status starts. A name that Git would not mark is
/// marked too.
#[test]
fn whatever_stands_in_a_submodules_place_stays_closed() {
    let Some(fixture) = Fixture::new("submodule-place") else {
        return;
    };
    let far = beside_unknown(&fixture);
    submodule(&fixture, "modulo");
    let root = fixture.root();
    let place = join(&fixture.repo, "modulo");
    let beyond = paths::join(&fixture.base, "beyond");
    nested(&beyond, &far);
    let refused = |reason| (Err(GitFailure::with(GitError::Unsupported, reason)), false);
    let mut spent = Vec::new();
    for case in ["nothing", "a file", "an empty folder", "a junction"] {
        match case {
            "a file" => std::fs::write(&place, "texto\n").unwrap(),
            "an empty folder" => std::fs::create_dir(&place).unwrap(),
            "a junction" => junction(&place, &beyond),
            _ => {}
        }
        assert_eq!(opens(&fixture, None), case == "a junction", "the control");
        let index = private_index(&fixture);
        let mut store = GitStore::new();
        let shown = rows(&status_of(&mut store, &root));
        assert!(edited());
        assert_eq!(shown, plain_rows(&fixture), "{case}");
        assert!(!opens(&fixture, Some(&index)), "{case}");
        spent.push(store.take_timing().programs);
        match case {
            "a file" => std::fs::remove_file(&place).unwrap(),
            "nothing" => {}
            _ => std::fs::remove_dir(&place).unwrap(),
        }
    }
    assert_eq!(spent, [6; 4]);
    // The same entry in conflict.
    let head = plain(&fixture, &["rev-parse", "HEAD"]);
    let row = |stage: u8| format!("160000 {} {stage}\tmodulo\n", head.trim());
    let conflict: String = [1, 2, 3].map(row).concat();
    fixture.git(&["update-index", "--force-remove", "modulo"], b"");
    fixture.git(&["update-index", "--index-info"], conflict.as_bytes());
    std::fs::create_dir(&place).unwrap();
    let shown = plain_rows(&fixture);
    assert!(shown.contains(&"UU modulo".to_owned()), "{shown:?}");
    assert_eq!(attempt(&root), (Ok(shown), true));
    nested(&place, &far);
    assert!(opens(&fixture, None), "the control");
    assert_eq!(attempt(&root), refused(GitReason::Layout));
    std::fs::remove_dir_all(&place).unwrap();
    junction(&place, &beyond);
    assert_eq!(attempt(&root), refused(GitReason::WorktreeRedirect));
    std::fs::remove_dir(&place).unwrap();
    // A name Git's rules refuse: asked to mark it, Git marks nothing and says it succeeded.
    fixture.git(&["update-index", "--force-remove", "modulo"], b"");
    submodule(&fixture, "con .txt");
    plain(&fixture, &["update-index", "--skip-worktree", "con .txt"]);
    let listed = plain(&fixture, &["ls-files", "-t", "con .txt"]);
    assert_eq!(listed, "H con .txt\n", "the control");
    nested(&join(&fixture.repo, "con .txt"), &far);
    let args = ["status", "--porcelain=v1", "--ignore-submodules=all"];
    let stopped = plain_with(&fixture, &args, &[]);
    let said = String::from_utf8_lossy(&stopped.stderr);
    assert!(said.contains("con .txt/.git"), "the control: {said}");
    let index = private_index(&fixture);
    let shown = rows(&status_of(&mut GitStore::new(), &root));
    assert!(edited());
    assert_eq!(shown, [" M a.txt"]);
    assert!(!opens(&fixture, Some(&index)), "never followed");
    std::fs::remove_dir_all(host(&join(&fixture.repo, "con .txt")).unwrap()).unwrap();
}

/// A folder is a submodule's only under the name Git takes for the entry's: byte for byte,
/// or without regard to the case of ASCII letters where the configuration says so. Any other
/// is visited like the rest of the project, so its `.git` file, which Git follows even with
/// the entry marked, refuses before Git's status starts.
#[test]
fn a_folder_is_a_submodules_only_by_its_own_name() {
    let Some(fixture) = Fixture::new("submodule-name") else {
        return;
    };
    let far = beside_unknown(&fixture);
    let root = fixture.root();
    let accented = |o: char| format!("m{o}dulo");
    let (upper, lower) = (accented('\u{d3}'), accented('\u{f3}'));
    for (folds, entry, folder, closed) in [
        ("false", "Modulo", "modulo", false),
        ("true", "Modulo", "modulo", true),
        ("true", &upper, &lower, false),
        ("false", &lower, &lower, true),
    ] {
        fixture.git(&["config", "core.ignorecase", folds], b"");
        submodule(&fixture, entry);
        plain(&fixture, &["update-index", "--skip-worktree", entry]);
        let place = join(&fixture.repo, folder);
        nested(&place, &far);
        let control = plain_rows(&fixture);
        let followed = control.contains(&format!("?? {folder}/"));
        assert_eq!(followed, !closed, "the control: {control:?}");
        let expected = if closed {
            (Ok(control), true)
        } else {
            let layout = GitFailure::with(GitError::Unsupported, GitReason::Layout);
            (Err(layout), false)
        };
        assert_eq!(attempt(&root), expected, "{folds}: {entry}, {folder}");
        std::fs::remove_dir_all(&place).unwrap();
        fixture.git(&["update-index", "--force-remove", entry], b"");
    }
}

/// An entry that says it is a submodule can have the name and the content of a file of ignore
/// rules. Marked to be skipped with nothing in its place, Git would take the rules from it: it
/// would show a folder that the walk left out, and follow its `.git` file, or hide new files.
#[test]
fn a_submodule_named_like_a_rule_file_rules_nothing() {
    let Some(fixture) = Fixture::new("submodule-rules") else {
        return;
    };
    let far = beside_unknown(&fixture);
    fixture.write("novo.txt", "novo\n");
    std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
    std::fs::write(metadata(&fixture, "info/exclude"), "x/\n").unwrap();
    nested(&join(&fixture.repo, "x"), &far);
    for rules in ["!x/\n", "*\n"] {
        let write = ["hash-object", "-w", "--stdin"];
        let blob = String::from_utf8(fixture.git(&write, rules.as_bytes())).unwrap();
        let entry = format!("160000,{},.gitignore", blob.trim());
        fixture.git(&["update-index", "--add", "--cacheinfo", &entry], b"");
        let has = |rows: &[String], row: &str| rows.iter().any(|r| r == row);
        let shown = plain_rows(&fixture);
        assert_eq!(
            (has(&shown, "?? x/"), has(&shown, "?? novo.txt")),
            (false, true)
        );
        assert_eq!(attempt(&fixture.root()), (Ok(shown), true), "{rules}");
        // Marked by another program, the control: Git takes the rules from it.
        plain(&fixture, &["update-index", "--skip-worktree", ".gitignore"]);
        let control = plain_rows(&fixture);
        let expected = (rules == "!x/\n", rules != "*\n");
        let found = (has(&control, "?? x/"), has(&control, "?? novo.txt"));
        assert_eq!(found, expected, "the control: {control:?}");
        fixture.git(&["update-index", "--force-remove", ".gitignore"], b"");
    }
}

/// A submodule only intended, a plain file in its place since, is shown as Git shows it.
#[test]
fn a_file_in_the_place_of_an_intended_submodule_shows() {
    let (Some(fixture), Some(mut inner)) = (Fixture::new("intended"), Fixture::new("intended-in"))
    else {
        return;
    };
    beside_unknown(&fixture);
    inner.repo = join(&fixture.repo, "modulo");
    std::fs::create_dir(&inner.repo).unwrap();
    inner.init(SHA1, RefStorage::Files);
    inner.git(&["commit", "--quiet", "--allow-empty", "--message=Um"], b"");
    fixture.git(&["add", "--intent-to-add", "modulo"], b"");
    std::fs::remove_dir_all(&inner.repo).unwrap();
    std::fs::write(&inner.repo, "texto\n").unwrap();
    let shown = plain_rows(&fixture);
    assert!(
        shown.iter().any(|row| row.ends_with(" modulo")),
        "{shown:?}"
    );
    assert_eq!(attempt(&fixture.root()), (Ok(shown), true));
}

/// Ignore rules that only the index holds, marked to be skipped with their file missing, are
/// read by Git's status and not by its ignore query: they show Git a folder that the query
/// calls ignored, whose `.git` file Git then follows. From such a folder down the walk leaves
/// none out, so that `.git` refuses before Git's status starts. The same project without it,
/// as a sparse checkout can leave one, is shown as Git shows it. Deleted without the mark, the
/// rules are gone for Git too.
#[test]
fn rules_only_the_index_holds_open_no_repository() {
    let Some(fixture) = Fixture::new("hidden-rules") else {
        return;
    };
    let far = beside_unknown(&fixture);
    fixture.write("docs/b.txt", "b\n");
    fixture.git(&["add", "--", "docs/b.txt"], b"");
    let root = fixture.root();
    std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
    std::fs::write(metadata(&fixture, "info/exclude"), "x/\n").unwrap();
    let layout = GitFailure::with(GitError::Unsupported, GitReason::Layout);
    for (rules, folder) in [
        (".gitignore", "x"),
        ("docs/.gitignore", "docs/x"),
        (".gitignore", "docs/x"),
    ] {
        let place = join(&fixture.repo, folder);
        nested(&place, &far);
        assert!(
            attempt(&root).0.is_ok(),
            "ignored by the repository's rules"
        );
        fixture.write(rules, "!x/\n");
        fixture.git(&["add", "--", rules], b"");
        plain(&fixture, &["update-index", "--skip-worktree", rules]);
        // On disk, marked or not, the rules are the ones Git's ignore query reads too.
        fixture.write(rules, "# nada\n");
        assert!(attempt(&root).0.is_ok(), "{rules} on disk, {folder}");
        std::fs::remove_file(join(&fixture.repo, rules)).unwrap();
        let followed = format!("?? {folder}/");
        let control = plain_rows(&fixture);
        assert!(control.contains(&followed), "the control: {control:?}");
        assert_eq!(attempt(&root), (Err(layout), false), "{rules}, {folder}");
        std::fs::remove_file(join(&place, ".git")).unwrap();
        let shown = plain_rows(&fixture);
        assert!(
            shown.contains(&format!("?? {folder}/inner.txt")),
            "{shown:?}"
        );
        assert_eq!(attempt(&root), (Ok(shown), true), "{rules}, {folder}");
        nested(&place, &far);
        plain(&fixture, &["update-index", "--no-skip-worktree", rules]);
        let shown = plain_rows(&fixture);
        assert!(!shown.contains(&followed) && shown.contains(&format!("AD {rules}")));
        assert_eq!(attempt(&root), (Ok(shown), true), "{rules}, {folder}");
        std::fs::remove_dir_all(&place).unwrap();
        fixture.git(&["update-index", "--force-remove", rules], b"");
    }
}

/// The index of the fixture (SHA-1) with its last entry moved to the place `at`, written
/// without its checksum, as Git may write one.
fn move_last_entry(fixture: &Fixture, at: usize) {
    let path = metadata(fixture, "index");
    let bytes = std::fs::read(&path).unwrap();
    let number = |at: usize| usize::from(bytes[at]) << 8 | usize::from(bytes[at + 1]);
    let mut entries = Vec::new();
    let mut start = 12;
    for _ in 0..number(10) {
        // Times, kind and content take 62 bytes, two more with extended flags; the name ends
        // in one to eight zeros, up to a multiple of eight.
        let flags = number(start + 60);
        let head = if flags & 0x4000 == 0 { 62 } else { 64 };
        let end = start + (head + (flags & 0xfff) + 8) / 8 * 8;
        entries.push(&bytes[start..end]);
        start = end;
    }
    let last = entries.pop().unwrap();
    entries.insert(at, last);
    let moved = [&bytes[..12], &entries.concat(), &[0; 20]].concat();
    std::fs::write(path, moved).unwrap();
}

/// Three more places where Git would follow a nested `.git` file unseen, each refused before
/// its status starts: the metadata folder itself under another letter case, which Git scans
/// like any folder where the configuration tells such names apart; a submodule in an index out
/// of order, which Git does not find there; and an entry that the disk takes for a folder of
/// another name, where Git looks for a submodule. A folder the walk took under such a name is
/// shown as Git shows it.
#[test]
fn a_repository_nested_under_an_unmatched_name_is_refused() {
    let Some(fixture) = Fixture::new("unmatched") else {
        return;
    };
    let far = beside_unknown(&fixture);
    let root = fixture.root();
    let refused = |reason| (Err(GitFailure::with(GitError::Unsupported, reason)), false);
    let set = |folds: &str| fixture.git(&["config", "core.ignorecase", folds], b"");
    let git = join(&fixture.repo, ".git");
    let upper = join(&fixture.repo, ".GIT");
    std::fs::rename(&git, &upper).unwrap();
    std::fs::write(join(&upper, ".git"), format!("gitdir: {}\n", unix(&far))).unwrap();
    set("false");
    let control = plain_rows(&fixture);
    assert!(control.contains(&"?? .GIT/".to_owned()), "{control:?}");
    assert_eq!(attempt(&root), refused(GitReason::Layout));
    set("true");
    assert_eq!(attempt(&root), (Ok(plain_rows(&fixture)), true));
    std::fs::remove_file(join(&upper, ".git")).unwrap();
    std::fs::rename(&upper, &git).unwrap();
    // A marked submodule, before every other entry.
    set("false");
    submodule(&fixture, "modulo");
    plain(&fixture, &["update-index", "--skip-worktree", "modulo"]);
    let place = join(&fixture.repo, "modulo");
    nested(&place, &far);
    let ordered = plain_rows(&fixture);
    assert_eq!(attempt(&root), (Ok(ordered.clone()), true));
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    move_last_entry(&fixture, 0);
    let control = plain_rows(&fixture);
    assert!(control.contains(&"?? modulo/".to_owned()), "{control:?}");
    assert_eq!(attempt(&root), refused(GitReason::Index));
    std::fs::write(metadata(&fixture, "index"), index).unwrap();
    std::fs::remove_dir_all(&place).unwrap();
    fixture.git(&["update-index", "--force-remove", "modulo"], b"");
    // An entry that leads to a folder of another name: the walk compares names as the disk does,
    // letter by letter, and goes into the folder, whatever the ignore rules say. A file whose
    // name has the Kelvin sign for the `K` is the entry's to the walk, and another one on disk.
    let folder = format!("ka{}", '\u{3c3}');
    let (entry, decoy) = (
        format!("kA{}", '\u{3a3}'),
        format!("{}A{}", '\u{212a}', '\u{3a3}'),
    );
    let blob = plain(&fixture, &["rev-parse", ":a.txt"]);
    let cache = |name: &str| {
        let cached = format!("100644,{},{name}", blob.trim());
        fixture.git(&["update-index", "--add", "--cacheinfo", &cached], b"");
    };
    let below = format!("{entry}/b.txt");
    let on_disk = join(&fixture.repo, &folder);
    std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
    std::fs::write(metadata(&fixture, "info/exclude"), format!("{folder}/\n")).unwrap();
    for name in [&entry, &below] {
        cache(name);
        nested(&join(&fixture.repo, &name.replace(&entry, &folder)), &far);
        assert!(opens(&fixture, None), "the control: {name}");
        for decoyed in [false, true] {
            if decoyed {
                fixture.write(&name.replace(&entry, &decoy), "outro\n");
            }
            assert_eq!(attempt(&root), refused(GitReason::Layout), "{name}");
        }
        std::fs::remove_dir_all(&on_disk).unwrap();
        // Nothing there: a deleted file like any other.
        assert_eq!(attempt(&root), (Ok(plain_rows(&fixture)), true), "{name}");
        fixture.git(&["update-index", "--force-remove", name], b"");
        let decoy = join(&fixture.repo, &decoy);
        std::fs::remove_file(&decoy)
            .or_else(|_| std::fs::remove_dir_all(&decoy))
            .unwrap();
    }
    // The way to an entry leads through a junction.
    let beyond = paths::join(&fixture.base, "beyond");
    std::fs::create_dir(&beyond).unwrap();
    std::fs::write(paths::join(&beyond, "b.txt"), "fora\n").unwrap();
    junction(&on_disk, &beyond);
    cache(&below);
    assert_eq!(attempt(&root), refused(GitReason::WorktreeRedirect));
    std::fs::remove_dir(&on_disk).unwrap();
    fixture.git(&["update-index", "--force-remove", &below], b"");
    // A folder of the project whose name changed only in the case of an accented letter.
    let named = |cedilla: char, tilde: char| format!("a{cedilla}{tilde}o/a.txt");
    cache(&named('\u{c7}', '\u{c3}'));
    fixture.write(&named('\u{e7}', '\u{e3}'), "um\n");
    assert_eq!(attempt(&root), (Ok(plain_rows(&fixture)), true));
}

/// A submodule's place that holds no folder is not marked for Git, which would open a repository
/// that comes there. So the checks look at it again, whatever the times of the folder above say,
/// and at the folder missing on the way to it; a plain file may come, change and go.
#[test]
fn a_submodule_s_empty_place_is_looked_at_again() {
    let Some(fixture) = Fixture::new("places-vacant") else {
        return;
    };
    let far = beside_unknown(&fixture);
    fixture.write("pasta/cheia/b.txt", "um\n");
    for name in ["longe/dentro/um", "longe/dois", "modulo", "pasta/cheia"] {
        submodule(&fixture, name);
    }
    let root = fixture.root();
    let at = |name: &str| join(&fixture.repo, name);
    let place = at("modulo");
    // Right before Git's status starts, so what follows is the check after it.
    edit_at("status", false, note);
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    let asked = noted();
    for name in ["longe", "modulo"] {
        let times = asked.iter().filter(|asked| **asked == at(name)).count();
        assert_eq!(times, 1, "{name}: {asked:?}");
    }
    let cancel = AtomicBool::new(false);
    let run = probe(&root, &cancel);
    let bytes = std::fs::read(metadata(&fixture, "index")).unwrap();
    let entries = index_entries::entries(&bytes, SHA1, 100).unwrap();
    let shadow = paths::join(&fixture.base, "shadow");
    std::fs::create_dir(&shadow).unwrap();
    // What the walk saw but for these places, so nothing else can notice.
    let closed = || {
        let mut tree = Worktree::default();
        let (tracked, time) = (entries.listed(), SystemTime::now());
        let closed = run.closing(&root.path, &shadow, tracked, &entries, time, &mut tree);
        closed.map(|_| tree)
    };
    let beyond = paths::join(&fixture.base, "beyond");
    nested(&beyond, &far);
    let stale = Err(GitFailure::stale());
    for file in [false, true] {
        if file {
            fixture.write("modulo", "um\n");
        }
        let tree = closed().unwrap();
        assert_eq!(tree.vacant, [at("longe"), at("modulo")]);
        assert_eq!(run.verify(&tree), Ok(()), "the control");
        fixture.write("modulo", "outro\n");
        assert_eq!(run.verify(&tree), Ok(()), "a file");
        std::fs::remove_file(&place).unwrap();
        assert_eq!(run.verify(&tree), Ok(()), "nothing");
        nested(&place, &far);
        assert_eq!(run.verify(&tree), stale, "a repository");
        std::fs::remove_dir_all(&place).unwrap();
        junction(&place, &beyond);
        assert_eq!(run.verify(&tree), stale, "a junction");
        std::fs::remove_dir(&place).unwrap();
        nested(&at("longe/dentro/um"), &far);
        assert_eq!(run.verify(&tree), stale, "on the way");
        std::fs::remove_dir_all(at("longe")).unwrap();
        assert_eq!(run.verify(&tree), Ok(()), "the control");
    }
    // A link on the way, which the walk would have refused, is not gone through.
    junction(&at("longe"), &beyond);
    note();
    assert_eq!(closed().map(drop), stale);
    assert_eq!(below(&at("longe")), Vec::<String>::new());
    std::fs::remove_dir(at("longe")).unwrap();
}

/// An entry whose name the walk did not meet is looked for on the disk, from the root down, as a
/// file system may take two names for one that the walk keeps apart: a folder or a link that the
/// walk did not take refuses, on the way or in the entry's place. One it took under any name, a
/// plain file, nothing at all and an entry marked to be skipped pass.
#[test]
fn a_place_the_walk_did_not_take_is_looked_at() {
    let Some(fixture) = Fixture::new("places-taken") else {
        return;
    };
    fixture.write("pasta/dentro/um.txt", "um\n");
    fixture.write("dois.txt", "dois\n");
    junction(
        &join(&fixture.repo, "salto"),
        &join(&fixture.repo, "pasta/dentro"),
    );
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let run = probe(&root, &cancel);
    let entry = |name: &str, skipped| Tracked {
        mode: "100644",
        name: name.to_owned(),
        stage: 0,
        skipped,
    };
    let names = Names::default();
    let check = |name: &str, skipped, took: &[&str]| {
        let mut taken = Taken::of(&names);
        for place in took {
            taken.object(&lstat(&join(&fixture.repo, place)).unwrap());
        }
        run.check_places(&root.path, &[entry(name, skipped)], &taken)
    };
    let refused = Err(GitFailure::with(
        GitError::Unsupported,
        GitReason::WorktreeRedirect,
    ));
    let file = "pasta/dentro/um.txt";
    assert_eq!(check(file, false, &[]), refused);
    assert_eq!(check(file, false, &["pasta"]), refused);
    assert_eq!(check(file, false, &["pasta/dentro"]), refused);
    assert_eq!(check(file, false, &["pasta", "pasta/dentro"]), Ok(()));
    assert_eq!(check(file, true, &[]), Ok(()), "marked to be skipped");
    assert_eq!(check("pasta/dentro", false, &["pasta"]), refused);
    assert_eq!(check("salto/um.txt", false, &["pasta/dentro"]), refused);
    assert_eq!(check("salto", false, &[]), refused);
    assert_eq!(check("salto", false, &["salto"]), Ok(()));
    for name in ["dois.txt", "dois.txt/a.txt", "nada", "nada/a.txt"] {
        assert_eq!(check(name, false, &[]), Ok(()), "{name}");
    }
}

/// An object is one the walk took when its whole identity is; on a volume that does not number
/// its objects (an index of 0, or of all ones) none is.
#[test]
fn an_object_without_an_index_is_none_the_walk_took() {
    let meta = |volume_serial, file_index, creation_time| Meta {
        kind: Kind::Directory,
        size: 0,
        modified: 1,
        stamp: Stamp {
            identity: geppio_platform::Identity {
                volume_serial,
                file_index,
                creation_time,
                links: 1,
            },
            attributes: 0x10,
            change_time: 1,
        },
    };
    let names = Names::default();
    let mut taken = Taken::of(&names);
    for index in [0, 7, u64::MAX] {
        taken.object(&meta(5, index, 100));
    }
    assert!(taken.is_taken(&meta(5, 7, 100)));
    for other in [
        meta(5, 8, 100),
        meta(6, 7, 100),
        meta(5, 7, 101),
        meta(5, 0, 100),
        meta(5, u64::MAX, 100),
    ] {
        assert!(!taken.is_taken(&other), "{other:?}");
    }
}
