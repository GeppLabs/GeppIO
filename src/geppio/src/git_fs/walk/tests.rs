//! The walk on real repositories ([`super`]): the folders it goes into and what it refuses
//! there, and that everything it saw is compared once more on each side of Git's status. When it
//! asks Git again is in [`super::tests_answers`]; what a nested repository, a submodule and a link
//! in the project come to is in [`super::super::tests_tracked`].
#![cfg(windows)]

use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;

use geppio_core::git::config::RefStorage;
use geppio_core::git::format::ObjectFormat;

use super::super::tests::{Fixture, probe, rows, status_of};
use super::super::tests_in_place::{
    change, edit_at, edited, junction, metadata, plain, plain_with, redirect, restore,
};
use super::super::tests_places::below;
use super::super::tests_scoped::{plain_status, programs, said};
use super::super::tests_tracked::{beside_unknown, nested, opens, private_index, submodule};
use super::super::{GitStore, Reply, Request, Root, run};
use super::*;
use crate::host_fs::asked::{note, noted};

const SHA1: ObjectFormat = ObjectFormat::Sha1;
/// What the first status asks beside the new folders: the version, the configuration, the
/// formats, the status, and the branch and the commit of `HEAD`.
pub(super) const FIRST: u32 = 6;

/// A repository with folders that the index knows, down to four levels, a new one in each, more
/// below one of them, and folders that rules of each kind leave out.
pub(super) fn tree(tag: &str) -> Option<Fixture> {
    let fixture = Fixture::new(tag)?;
    fixture.init(SHA1, RefStorage::Files);
    fixture.write(".gitignore", "fora/\n*.tmp/\n!fica.tmp/\n/junto/\n");
    for known in ["a/b/c/d/x.txt", "Caixa/x.txt", "junto/x.txt", "dois.txt"] {
        fixture.write(known, "um\n");
    }
    fixture.git(&["add", "--force", "--all"], b"");
    fixture.git(&["commit", "--quiet", "--message=Pastas"], b"");
    fixture.write(".git/info/exclude", "privada/\n");
    fixture.write("nova/.gitignore", "fechada/\n");
    for new in [
        "nova",
        "a/nova",
        "a/b/nova",
        "a/b/c/nova",
        "nova/um/dois/tres",
        "nova/fechada/dentro",
        "nova/um/fechada",
        "Caixa/fechada",
        "fora/dentro",
        "a/b/fora",
        "um.tmp",
        "fica.tmp",
        "junto/nova",
        "privada",
    ] {
        fixture.write(&format!("{new}/x.txt"), "novo\n");
    }
    std::fs::create_dir(join(&fixture.repo, "vazia")).unwrap();
    Some(fixture)
}

/// The folders of the fixture where plain Git looks at something: those on the way to an entry
/// of the index, and those it does not ignore, asked about one by one, below another of them.
fn entered(fixture: &Fixture) -> BTreeSet<String> {
    let listed = plain(fixture, &["ls-files", "-z"]);
    let known: HashSet<&str> = listed
        .split_terminator('\0')
        .flat_map(|name| name.match_indices('/').map(|(at, _)| &name[..at]))
        .collect();
    let ignored = |name: &str| {
        let ask = ["check-ignore", "--no-index", "--quiet", "--", name];
        plain_with(fixture, &ask, &[]).status.code() == Some(0)
    };
    let mut entered = BTreeSet::new();
    let mut pending = vec![String::new()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(path_of(&fixture.repo, &folder)).unwrap() {
            let entry = entry.unwrap();
            let own = entry.file_name().into_string().unwrap();
            let name = format!("{folder}/{own}").trim_start_matches('/').to_owned();
            let inside = entry.file_type().unwrap().is_dir() && name != ".git";
            if inside && (known.contains(name.as_str()) || !ignored(&name)) {
                pending.push(name);
            }
        }
        entered.insert(fold(&folder));
    }
    entered
}

/// How many folders plain Git lists during a status.
fn read_by_git(fixture: &Fixture) -> usize {
    let trace = paths::join(&fixture.base, "trace.txt");
    let args = ["--no-optional-locks", "status", "--untracked-files=all"];
    let output = plain_with(fixture, &args, &[("GIT_TRACE2_PERF", &trace)]);
    assert!(output.status.success(), "{output:?}");
    let text = std::fs::read_to_string(&trace).unwrap();
    std::fs::remove_file(&trace).unwrap();
    let counts = text
        .lines()
        .filter_map(|line| line.rsplit_once("directories-visited:"));
    counts
        .map(|(_, count)| count.trim().parse::<usize>().unwrap())
        .sum()
}

/// The walk goes into the folders plain Git goes into, and no other: known ones whatever the
/// rules say, new ones unless a rule of the project, of a folder on the way or of the metadata
/// leaves them out, empty ones too. New folders found at the same time are one question,
/// whatever their depth, and those below them the next one; the same status later asks none.
#[test]
fn the_walk_goes_where_git_goes_and_asks_once() {
    let Some(fixture) = tree("walk-where") else {
        return;
    };
    let root = fixture.root();
    let mut store = GitStore::new();
    let first = said(status_of(&mut store, &root));
    let folders = entered(&fixture);
    let visited = |store: &GitStore| {
        let base = store.base.as_ref().unwrap();
        base.visited.iter().cloned().collect::<BTreeSet<_>>()
    };
    assert_eq!(visited(&store), folders);
    // In `junto`, left out by the rules, Git looks at the files it knows and at no other.
    assert_eq!(read_by_git(&fixture), folders.len() - 1);
    for (name, taken) in [
        ("a/b/c/nova", true),
        ("junto", true),
        ("fica.tmp", true),
        ("vazia", true),
        ("caixa/fechada", true),
        ("nova/um/dois/tres", true),
        ("junto/nova", false),
        ("nova/um/fechada", false),
        ("privada", false),
    ] {
        assert_eq!(folders.contains(name), taken, "{name}");
    }
    // The new ones beside the known, then `nova/um` and `nova/fechada`, and so on down.
    assert_eq!(programs(&mut store), FIRST + 4);
    assert_eq!(said(status_of(&mut store, &root)), first);
    assert_eq!(programs(&mut store), 1);
    assert_eq!(visited(&store), folders);
}

/// Entries for `names`, in their order.
pub(super) fn entries(names: &[&str]) -> Vec<Tracked> {
    let entry = |name: &&str| Tracked {
        mode: "100644",
        name: (*name).to_owned(),
        stage: 0,
        skipped: false,
    };
    names.iter().map(entry).collect()
}

/// What the walk of `run` sees of a project whose index has `names`, and no other folder: it
/// asks nothing.
pub(super) fn walked(run: &mut Run<'_>, names: &[&str]) -> R<Worktree> {
    let tracked = entries(names);
    let root = run.root.path.clone();
    run.nodes = 0;
    run.working_tree(
        &root,
        (&tracked, &Names::of(&tracked)),
        true,
        ([0; 32], &Answers::new()),
    )
}

/// What changes in a project between two looks, and what puts it back.
type Case<'a> = (&'a str, &'a dyn Fn(), &'a dyn Fn());

/// Whatever the walk saw is refused by a check once it is another: a folder that has something
/// more, was replaced by one with the same files or leads to it; rules rewritten in place, new,
/// gone or replaced by the same ones; the root itself.
#[test]
fn what_changed_since_the_walk_is_noticed() {
    let Some(fixture) = Fixture::new("walk-changed") else {
        return;
    };
    let names = ["pasta/dentro/um.txt", "regras/a.txt", "tres.txt"];
    for name in names {
        fixture.write(name, "um\n");
    }
    fixture.write("regras/.gitignore", "*.a\n");
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    let at = |name: &str| join(&fixture.repo, name);
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    let write = |name: &str, text: &str| std::fs::write(at(name), text).unwrap();
    let remove = |name: &str| std::fs::remove_file(at(name)).unwrap();
    let another = |folder: &str, file: &str| {
        std::fs::rename(folder, &elsewhere).unwrap();
        std::fs::create_dir(folder).unwrap();
        std::fs::copy(paths::join(&elsewhere, file), paths::join(folder, file)).unwrap();
    };
    let back = |folder: &str| {
        std::fs::remove_dir_all(folder).unwrap();
        std::fs::rename(&elsewhere, folder).unwrap();
    };
    let cases: [Case<'_>; 9] = [
        ("one more file", &|| write("pasta/dentro/b", ""), &|| {
            remove("pasta/dentro/b");
        }),
        (
            "other rules",
            &|| write("regras/.gitignore", "*.b\n"),
            &|| {
                write("regras/.gitignore", "*.a\n");
            },
        ),
        (
            "the same rules in another file",
            &|| {
                remove("regras/.gitignore");
                write("regras/.gitignore", "*.a\n");
            },
            &|| {},
        ),
        ("no rules", &|| remove("regras/.gitignore"), &|| {
            write("regras/.gitignore", "*.a\n");
        }),
        ("new rules", &|| write("pasta/.gitignore", "*.b\n"), &|| {
            remove("pasta/.gitignore");
        }),
        (
            "new attributes",
            &|| write("pasta/dentro/.gitattributes", ""),
            &|| {
                remove("pasta/dentro/.gitattributes");
            },
        ),
        (
            "another folder",
            &|| another(&at("pasta/dentro"), "um.txt"),
            &|| {
                back(&at("pasta/dentro"));
            },
        ),
        (
            "a link to the same folder",
            &|| redirect(&at("pasta/dentro"), &elsewhere),
            &|| {
                restore(&at("pasta/dentro"), &elsewhere);
            },
        ),
        (
            "another root",
            &|| another(&fixture.repo, "tres.txt"),
            &|| back(&fixture.repo),
        ),
    ];
    for (case, change, undo) in cases {
        // Two changes within a step of the system's clock can leave the same time.
        std::thread::sleep(std::time::Duration::from_millis(50));
        let tree = walked(&mut run, &names).unwrap();
        assert_eq!(run.verify(&tree), Ok(()), "{case}");
        change();
        assert_eq!(run.verify(&tree), Err(GitFailure::stale()), "{case}");
        undo();
    }
}

/// The project's folder counts with every one above it: a link in the place of one of those is
/// refused though the folder and all in it are the same.
#[test]
fn a_link_above_the_project_is_noticed() {
    let Some(fixture) = Fixture::new("walk-above") else {
        return;
    };
    fixture.write("pasta/dentro/um.txt", "um\n");
    let at = |name: &str| join(&fixture.repo, name);
    let path = at("pasta/dentro");
    let root = Root {
        chain: inspect(&path, Expect::Directory).unwrap(),
        path,
        ..fixture.root()
    };
    let cancel = AtomicBool::new(false);
    let mut run = probe(&root, &cancel);
    let tree = walked(&mut run, &["um.txt"]).unwrap();
    assert_eq!(run.verify(&tree), Ok(()), "the control");
    redirect(&at("pasta"), &at("outra"));
    assert_eq!(lstat(&root.path).unwrap(), tree.folders[0].meta);
    assert!(run.verify(&tree).is_err());
}

/// The checks go from the root down, whatever the order of the walk: nothing is looked for in a
/// folder below one that became a link.
#[test]
fn the_checks_go_from_the_root_down() {
    let Some(fixture) = Fixture::new("walk-down") else {
        return;
    };
    // Enough in one folder for several threads.
    let names: Vec<String> = (0..70)
        .map(|n| format!("pasta/dentro/f{n}/um.txt"))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    for name in &names {
        fixture.write(name, "um\n");
    }
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    let mut tree = walked(&mut run, &names).unwrap();
    tree.folders.reverse();
    let pasta = join(&fixture.repo, "pasta");
    note();
    assert_eq!(run.verify(&tree), Ok(()));
    let asked = below(&pasta);
    for name in &names {
        let folder = join(&fixture.repo, name.trim_end_matches("/um.txt"));
        assert!(asked.contains(&folder), "the control: {folder}");
    }
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    for linked in [
        "pasta",
        "pasta/dentro",
        "pasta/dentro/f0",
        "pasta/dentro/f69",
    ] {
        let folder = join(&fixture.repo, linked);
        redirect(&folder, &elsewhere);
        note();
        assert_eq!(run.verify(&tree), Err(GitFailure::stale()), "{linked}");
        assert_eq!(below(&folder), Vec::<String>::new(), "{linked}");
        restore(&folder, &elsewhere);
    }
}

/// What the walk saw is compared before Git's status starts, not only once it ended.
#[test]
fn a_change_after_the_walk_starts_no_status() {
    let Some(fixture) = Fixture::new("walk-before") else {
        return;
    };
    fixture.write("pasta/um.txt", "um\n");
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    let mut store = GitStore::new();
    let tree = walked(&mut run, &["pasta/um.txt"]).unwrap();
    let mut status = || run.whole(&mut store, &tree, SHA1).err();
    // This run has no private folder to run Git from, and says so as it would start.
    assert_eq!(status(), Some(GitError::Invalid.into()), "the control");
    fixture.write("pasta/.gitattributes", "*.b text\n");
    assert_eq!(status(), Some(GitFailure::stale()));
}

/// Where the volume keeps no change time, what is in each folder is compared in its place: a
/// name that came or went, and another kind of thing under the same name.
#[test]
fn a_folder_without_times_is_compared_by_what_is_in_it() {
    let Some(fixture) = Fixture::new("walk-untimed") else {
        return;
    };
    fixture.write("pasta/um.txt", "um\n");
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let run = probe(&root, &cancel);
    let path = join(&fixture.repo, "pasta");
    let at = |name: &str| paths::join(&path, name);
    let seen = |change_time| {
        let mut meta = lstat(&path).unwrap();
        meta.stamp.change_time = change_time;
        Folder::seen(&path, "pasta", meta, (run.stop(), 100)).unwrap()
    };
    assert!(seen(1).entries.is_none(), "the control");
    let changes: [&dyn Fn(); 4] = [
        &|| {},
        &|| std::fs::write(at("nova"), "").unwrap(),
        &|| std::fs::remove_file(at("um.txt")).unwrap(),
        &|| {
            std::fs::remove_file(at("nova")).unwrap();
            std::fs::create_dir(at("nova")).unwrap();
        },
    ];
    for (n, change) in changes.into_iter().enumerate() {
        let noticed = if n == 0 {
            Ok(())
        } else {
            Err(GitFailure::stale())
        };
        let mut folder = seen(0);
        change();
        // Its times as they are now, as if they had not moved.
        folder.meta = lstat(&path).unwrap();
        let checked = folder.check(&root.path, run.stop(), 100);
        assert_eq!(checked, noticed, "{n}");
    }
    // The reading of what is in a folder has the bounds of the walk.
    let read = |limit| entries_at(&path, run.stop(), limit).map(|_| ());
    std::fs::write(at("dois.txt"), "").unwrap();
    assert_eq!((read(2), read(1)), (Ok(()), Err(OVER)));
    cancel.store(true, Ordering::SeqCst);
    assert_eq!(read(2), Err(GitFailure::stale()));
}

/// Rules and a `.git` are looked for by their names each time, as a folder's time may not tell
/// that they came: on some volumes it does not change, and anyone can put it back.
#[test]
fn rules_that_the_folder_s_time_does_not_tell_are_noticed() {
    let Some(fixture) = Fixture::new("walk-rules") else {
        return;
    };
    fixture.write("pasta/um.txt", "um\n");
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    let folder = join(&fixture.repo, "pasta");
    let names = [RULES[0], RULES[1], ".git"].map(|name| (name, true));
    for (name, noticed) in [("novo.txt", false)].into_iter().chain(names) {
        let mut tree = walked(&mut run, &["pasta/um.txt"]).unwrap();
        let file = paths::join(&folder, name);
        std::fs::write(&file, "*.b\n").unwrap();
        // The folder as it is now, as if its time had not changed.
        let seen = tree.folders.iter_mut().find(|f| f.name == "pasta");
        seen.unwrap().meta = lstat(&folder).unwrap();
        assert_eq!(run.verify(&tree).is_err(), noticed, "{name}");
        std::fs::remove_file(&file).unwrap();
    }
}

/// A link may name an ordinary file of the project, reached through no other link, and nothing
/// else.
#[test]
fn a_link_leads_to_a_file_of_the_project() {
    let Some(fixture) = Fixture::new("walk-leads") else {
        return;
    };
    fixture.write("pasta/a.txt", "um\n");
    std::fs::write(paths::join(&fixture.base, "fora.txt"), "fora\n").unwrap();
    let at = |name: &str| join(&fixture.repo, name);
    junction(&at("salto"), &at("pasta"));
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let run = probe(&root, &cancel);
    let names = Names::default();
    let walk = walk(&run, &names);
    let whole = at("pasta/a.txt");
    let refused = Err(refused(GitReason::WorktreeRedirect));
    for (target, expected) in [
        (r"pasta\a.txt", Ok(())),
        (r".\pasta\..\pasta\a.txt", Ok(())),
        (whole.as_str(), Ok(())),
        ("pasta", refused),
        ("nada", refused),
        (r"salto\a.txt", refused),
        ("salto", refused),
        (r"..\fora.txt", refused),
        (".", refused),
        (r"\\servidor\pasta\a.txt", refused),
    ] {
        assert_eq!(walk.leads(&at("elo"), target), expected, "{target}");
    }
}

/// A link is compared by itself and by where it leads.
#[test]
fn a_link_that_changed_since_the_walk_is_noticed() {
    let Some(fixture) = Fixture::new("walk-link-check") else {
        return;
    };
    let at = |name: &str| join(&fixture.repo, name);
    for name in ["um", "dois"] {
        std::fs::create_dir(at(name)).unwrap();
    }
    let path = at("salto");
    junction(&path, &at("um"));
    // The walk takes no junction; it is compared like any link.
    let mut link = Link {
        meta: lstat(&path).unwrap(),
        target: target_of(&path).unwrap(),
        path: path.clone(),
    };
    assert_eq!(link.check(), Ok(()), "the control");
    std::fs::remove_dir(&path).unwrap();
    assert!(link.check().is_err());
    junction(&path, &at("um"));
    assert_eq!(link.check(), Err(GitFailure::stale()), "another link");
    std::fs::remove_dir(&path).unwrap();
    junction(&path, &at("dois"));
    // As if nothing but where it leads had changed.
    link.meta = lstat(&path).unwrap();
    assert_eq!(link.check(), Err(GitFailure::stale()));
}

/// A link to a file is taken by the walk, and is compared with what it was. Such links need a
/// permission that not every machine gives.
#[test]
fn a_link_that_leads_elsewhere_is_noticed() {
    let Some(fixture) = Fixture::new("walk-link") else {
        return;
    };
    let names = ["elo", "pasta/a.txt", "pasta/b.txt"];
    for name in &names[1..] {
        fixture.write(name, "um\n");
    }
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    let link = join(&fixture.repo, "elo");
    let to = |target: &str| std::os::windows::fs::symlink_file(target, &link);
    if to(r"pasta\a.txt").is_err() {
        return;
    }
    let mut tree = walked(&mut run, &names).unwrap();
    assert_eq!((tree.links.len(), run.verify(&tree)), (1, Ok(())));
    std::fs::remove_file(&link).unwrap();
    to(r"pasta\b.txt").unwrap();
    tree.folders.clear();
    assert_eq!(run.verify(&tree), Err(GitFailure::stale()));
    // As if nothing but where it leads had changed.
    tree.links[0].meta = lstat(&link).unwrap();
    assert_eq!(run.verify(&tree), Err(GitFailure::stale()));
    std::fs::remove_file(&link).unwrap();
    for target in ["pasta", "nada", r"..\home"] {
        std::os::windows::fs::symlink_file(target, &link).unwrap();
        let redirect = refused(GitReason::WorktreeRedirect);
        assert_eq!(walked(&mut run, &names).err(), Some(redirect), "{target}");
        std::fs::remove_file(&link).unwrap();
    }
}

/// What the listing of a folder said of an entry can be another by the time it is looked at: a
/// link is not gone through, and nothing is looked for in it.
#[test]
fn a_place_that_changed_before_its_look_is_not_taken() {
    let Some(fixture) = Fixture::new("walk-place") else {
        return;
    };
    fixture.write("pasta/um.txt", "um\n");
    fixture.write("dois.txt", "dois\n");
    let salto = join(&fixture.repo, "salto");
    junction(&salto, &join(&fixture.repo, "pasta"));
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let run = probe(&root, &cancel);
    let names = Names::default();
    let walk = walk(&run, &names);
    let look = |name: &str, kind| {
        let place = Place {
            name: name.to_owned(),
            kind,
            depth: 1,
            hidden: false,
            reach: [0; 32],
        };
        walk.look(&place).map(|_| ())
    };
    assert_eq!(look("pasta", Kind::Directory), Ok(()), "the control");
    note();
    let redirect = Err(refused(GitReason::WorktreeRedirect));
    assert_eq!(look("salto", Kind::Directory), redirect);
    assert_eq!(below(&salto), Vec::<String>::new());
    assert_eq!(look("dois.txt", Kind::Directory), Err(GitFailure::stale()));
    assert_eq!(look("pasta", Kind::Link), Err(GitFailure::stale()));
    assert_eq!(look("salto", Kind::Link), redirect);
    let special = Err(refused(GitReason::WorktreeSpecial));
    assert_eq!(look("pasta", Kind::Other), special);
}

/// A walk of `run` that has spent nothing yet.
fn walk<'a>(run: &'a Run<'_>, names: &'a Names) -> Walk<'a> {
    Walk {
        root: &run.root.path,
        stop: run.stop(),
        names,
        folds: true,
        unseen: HashSet::new(),
        entries: AtomicUsize::new(0),
        limit: run.limit,
        bytes: AtomicUsize::new(0),
    }
}

/// Where the index has a folder a link refuses, whatever it leads to; elsewhere it is a place to
/// ask about or, with an entry of its name, to look at.
#[test]
fn a_link_in_the_place_of_a_folder_refuses() {
    let Some(fixture) = Fixture::new("walk-link-folder") else {
        return;
    };
    let elsewhere = paths::join(&fixture.base, "outra");
    std::fs::create_dir(&elsewhere).unwrap();
    junction(&join(&fixture.repo, "salto"), &elsewhere);
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let run = probe(&root, &cancel);
    let inside = Place {
        name: String::new(),
        kind: Kind::Directory,
        depth: 1,
        hidden: false,
        reach: [0; 32],
    };
    let listed = |known: &str| {
        let names = Names::of(&entries(&[known]));
        let listed = walk(&run, &names).list(&inside, &root.path);
        listed.map(|listed| (listed.asked.len(), listed.next.len()))
    };
    assert_eq!(listed("outro/x.txt"), Ok((1, 0)));
    assert_eq!(listed("salto"), Ok((0, 1)));
    let redirect = Err(refused(GitReason::WorktreeRedirect));
    assert_eq!(listed("salto/x.txt"), redirect);
    assert_eq!(listed("SALTO/x.txt"), redirect);
}

/// A name on disk is an entry's where they differ in the case of ASCII letters alone. Of any
/// other the disk may think otherwise than the walk, so the entry's own is looked up.
#[test]
fn a_name_is_an_entry_s_but_for_ascii_case() {
    let Some(fixture) = Fixture::new("walk-taken") else {
        return;
    };
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let run = probe(&root, &cancel);
    let inside = Place {
        name: String::new(),
        kind: Kind::Directory,
        depth: 1,
        hidden: false,
        reach: [0; 32],
    };
    let names = Names::of(&entries(&["k.txt"]));
    for (name, taken) in [("k.txt", 1), ("K.TXT", 1), ("\u{212a}.txt", 0)] {
        assert!(names.held(name).is_some(), "the control: {name}");
        fixture.write(name, "um\n");
        let listed = walk(&run, &names).list(&inside, &root.path).unwrap();
        assert_eq!(listed.taken.len(), taken, "{name}");
        std::fs::remove_file(join(&fixture.repo, name)).unwrap();
    }
}

/// The entries of all folders together, and the bytes of the names of the folders and links
/// found, have a bound, whatever number of threads counts them: at it the walk ends well, one
/// past it is the limit.
#[test]
fn the_entries_and_the_names_have_a_bound() {
    let Some(fixture) = Fixture::new("walk-bound") else {
        return;
    };
    let names: Vec<String> = (0..300).map(|n| format!("p{n:03}/a.txt")).collect();
    for name in &names {
        fixture.write(name, "um\n");
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    // Each folder and the file in it.
    for (limit, expected) in [(600, None), (599, Some(OVER)), (1, Some(OVER))] {
        run.limit = limit;
        assert_eq!(walked(&mut run, &names).err(), expected, "{limit}");
    }
    run.limit = 600;
    walked(&mut run, &names).unwrap();
    assert_eq!(run.nodes, 600);
    let none = Names::default();
    let listed = |spent: usize| {
        let mut walk = walk(&run, &none);
        *walk.bytes.get_mut() = spent;
        let place = Place {
            name: String::new(),
            kind: Kind::Directory,
            depth: 0,
            hidden: false,
            reach: [0; 32],
        };
        walk.look(&place).err()
    };
    // Four bytes for each folder.
    assert_eq!(listed(NAMES - 1_200), None);
    assert_eq!(listed(NAMES - 1_199), Some(OVER));
}

/// A folder that becomes a link while Git reads: the answer is not taken, no snapshot is left
/// and nothing was looked for beyond it.
#[test]
fn a_folder_that_becomes_a_link_while_git_reads_is_noticed() {
    let Some(fixture) = Fixture::new("walk-link-while") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let (at, elsewhere) = (
        join(&fixture.repo, "src"),
        paths::join(&fixture.base, "elsewhere"),
    );
    let mut store = GitStore::new();
    let (from, to) = (at.clone(), elsewhere.clone());
    edit_at("status", true, move || {
        redirect(&from, &to);
        note();
    });
    let result = run(&mut store, Request::Status, &root, &AtomicBool::new(false));
    assert!(edited());
    assert_eq!(result, Err(GitFailure::stale()));
    assert_eq!(below(&at), Vec::<String>::new());
    assert!(store.status.is_none());
    restore(&at, &elsewhere);
    status_of(&mut store, &root);
}

/// What the walk left out, or met under no name of the index, is looked for by the names of the
/// index before Git's status: a folder that an entry leads to refuses.
#[test]
fn what_the_walk_left_out_is_looked_for() {
    let Some(fixture) = Fixture::new("walk-left-out") else {
        return;
    };
    fixture.write("pasta/um.txt", "um\n");
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    let tracked = entries(&["pasta/um.txt"]);
    let kept = Answers::from([("pasta".to_owned(), (Some([0; 32]), Answer::Ignores))]);
    let mut walked = |names: &Names| {
        run.nodes = 0;
        let index = (&tracked[..], names);
        run.working_tree(&root.path, index, true, ([0; 32], &kept))
            .map(|tree| tree.folders.len())
    };
    assert_eq!(walked(&Names::of(&tracked)), Ok(2), "the control");
    let refused = Err(refused(GitReason::WorktreeRedirect));
    assert_eq!(walked(&Names::default()), refused);
}

/// The walk stops where it is asked to, or once its time ended, and goes down as many folders as
/// a name may have; a name that no text can hold is refused. What was counted before it counts.
#[test]
fn the_walk_ends_where_it_must() {
    let Some(fixture) = Fixture::new("walk-ends") else {
        return;
    };
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    let deep = |folders: usize| "p/".repeat(folders) + "a.txt";
    fixture.write(&deep(31), "um\n");
    let walk_of =
        |run: &mut Run<'_>, name: &str| walked(run, &[name]).map(|tree| tree.folders.len());
    assert_eq!(walk_of(&mut run, &deep(31)), Ok(32));
    let (limit, spent) = (run.limit, run.nodes);
    assert_eq!(spent, 32);
    let tracked = entries(&[&deep(31)]);
    let names = Names::of(&tracked);
    let mut after = |spent: usize| {
        run.nodes = spent;
        let index = (&tracked[..], &names);
        let walked = run.working_tree(&root.path, index, true, ([0; 32], &Answers::new()));
        walked.map(|tree| tree.folders.len())
    };
    assert_eq!(after(limit - 32), Ok(32));
    assert_eq!(after(limit - 31), Err(OVER));
    cancel.store(true, Ordering::SeqCst);
    assert_eq!(walk_of(&mut run, &deep(31)), Err(GitFailure::stale()));
    cancel.store(false, Ordering::SeqCst);
    let ended = Err(GitFailure::stale());
    let place = |name: &str| Place {
        name: name.to_owned(),
        kind: Kind::Directory,
        depth: 1,
        hidden: false,
        reach: [0; 32],
    };
    // Each look, each name of a listing and each check ask, so none of them goes on alone.
    std::fs::create_dir(join(&fixture.repo, "vazia")).unwrap();
    let vazia = Folder::at(&join(&fixture.repo, "vazia"), "vazia");
    let vazia = vazia.unwrap().unwrap();
    for stopped in [false, true] {
        cancel.store(stopped, Ordering::SeqCst);
        let expected = if stopped { ended } else { Ok(()) };
        let walk = walk(&run, &names);
        assert_eq!(walk.look(&place("vazia")).map(|_| ()), expected);
        let listed = walk.list(&place("p"), &join(&fixture.repo, "p"));
        assert_eq!(listed.map(|_| ()), expected);
        let checked = vazia.check(&root.path, run.stop(), run.limit);
        assert_eq!(checked, expected);
    }
    cancel.store(false, Ordering::SeqCst);
    let deadline = run.deadline;
    run.deadline = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let ended = walk_of(&mut run, &deep(31));
    assert_eq!(ended, Err(GitError::Timeout.into()));
    run.deadline = deadline;
    fixture.write(&deep(32), "um\n");
    assert_eq!(walk_of(&mut run, &deep(32)), Err(OVER));
    std::fs::remove_dir_all(host(&join(&fixture.repo, "p")).unwrap()).unwrap();
    let half = std::os::windows::ffi::OsStringExt::from_wide(&[0x61, 0xd800]);
    let half: std::ffi::OsString = half;
    std::fs::write(std::path::Path::new(&fixture.repo).join(half), "um\n").unwrap();
    let special = Err(refused(GitReason::WorktreeSpecial));
    assert_eq!(walk_of(&mut run, "a.txt"), special);
    // Nine parts of 240 letters are more than a name may have.
    let root = Root {
        path: join(&fixture.repo, "longos"),
        ..fixture.root()
    };
    let long = |parts: usize| vec!["l".repeat(240); parts].join("/");
    std::fs::create_dir_all(host(&join(&root.path, &long(9))).unwrap()).unwrap();
    let root = Root {
        chain: inspect(&root.path, Expect::Directory).unwrap(),
        ..root
    };
    let mut run = probe(&root, &cancel);
    assert_eq!(walk_of(&mut run, &(long(8) + "/a.txt")), special);
}

/// The walk opens each folder once, to list it, and no file but the rules. The root's own path
/// is resolved before.
#[test]
fn the_walk_opens_folders_and_rules_alone() {
    let Some(fixture) = Fixture::new("walk-opens") else {
        return;
    };
    let names = ["pasta/dentro/um.txt", "pasta/dois.txt", "tres.txt"];
    for name in names {
        fixture.write(name, "um\n");
    }
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    note();
    walked(&mut run, &names).unwrap();
    let asked: Vec<String> = noted();
    let times = |path: String| asked.iter().filter(|asked| **asked == path).count();
    for folder in ["", r"\pasta", r"\pasta\dentro"] {
        let opened = if folder.is_empty() { 2 } else { 1 };
        let folder = format!("{}{folder}", fixture.repo);
        assert_eq!(times(format!(r"{folder}\")), opened, "{folder}");
        for rules in RULES {
            assert_eq!(times(paths::join(&folder, rules)), 1, "{folder}");
        }
    }
    for name in names {
        assert_eq!(times(join(&fixture.repo, name)), 0, "{name}");
    }
}

/// The witness of a file, made of what the walk saw of the folders on its way, is the one the
/// write makes of the disk, for a file changed, staged, new, gone or gone with its folder, at
/// any depth, below rules, and in a folder that the index spells in another way. So Stage goes
/// on, but not once a folder on the way has other rules.
#[test]
fn the_witness_from_the_walk_equals_the_write_s() {
    let Some(fixture) = Fixture::new("walk-witness") else {
        return;
    };
    fixture.repo_teste();
    for name in [
        "Docs2/a/b.txt",
        "fundo/dentro/a.txt",
        "fundo/x/b.txt",
        "ido/a/c.txt",
    ] {
        fixture.write(name, "um\n");
    }
    fixture.write("fundo/.gitignore", "*.tmp\n");
    fixture.write("fundo/dentro/.gitattributes", "*.png binary\n");
    fixture.git(&["add", "--", "Docs2", "fundo", "ido"], b"");
    fixture.git(
        &[
            "commit",
            "--quiet",
            "--message=Mais",
            "--",
            "Docs2",
            "fundo",
            "ido",
        ],
        b"",
    );
    let at = |name: &str| join(&fixture.repo, name);
    std::fs::rename(at("Docs2"), at("docs3")).unwrap();
    std::fs::rename(at("docs3"), at("docs2")).unwrap();
    std::fs::remove_file(at("fundo/x/b.txt")).unwrap();
    std::fs::remove_dir_all(at("ido")).unwrap();
    for name in ["docs2/a/b.txt", "fundo/dentro/a.txt", "fundo/novo/n/d.txt"] {
        fixture.write(name, "dois\n");
    }
    fixture.write("pronto.txt", "novo\n");
    fixture.git(&["add", "--", "pronto.txt"], b"");
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut store = GitStore::new();
    let status = status_of(&mut store, &root);
    let expected = [
        " D fundo/x/b.txt",
        " D ido/a/c.txt",
        " M Docs2/a/b.txt",
        " M fundo/dentro/a.txt",
        " M src/main.ts",
        "?? docs/notas.txt",
        "?? fundo/novo/n/d.txt",
        "A  pronto.txt",
        "M  LEIA-ME.md",
    ];
    assert_eq!(rows(&status), expected);
    let witnesses = &store.authority.as_ref().unwrap().files;
    assert_eq!(witnesses.len(), expected.len());
    let run_now = probe(&root, &cancel);
    for row in &status.changes {
        let now = run_now.action_witness(&root.path, &row.name);
        assert_eq!(now.as_ref(), Ok(&witnesses[&row.id]), "{}", row.name);
    }
    // Nothing is looked for in a folder that is gone.
    note();
    let gone = run_now.action_witness(&root.path, "ido/a/c.txt");
    assert!(gone.is_ok() && below(&at("ido")).is_empty());
    let id = change(&status, "fundo/dentro/a.txt").id;
    let mut stage = || run(&mut store, Request::Stage(id), &root, &cancel);
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    for rules in ["fundo/.gitattributes", "fundo/dentro/.gitignore"] {
        fixture.write(rules, "# nada\n");
        assert_eq!(stage(), Err(GitFailure::stale()), "{rules}");
        std::fs::remove_file(at(rules)).unwrap();
    }
    assert!(std::fs::read(metadata(&fixture, "index")).unwrap() == index);
    // What is beside the way is no part of it.
    fixture.write("fundo/dentro/outro.txt", "outro\n");
    assert_eq!(stage(), Ok(Reply::Mutated));
}

/// With a thousand files, Git looks at them on several threads. It goes into no submodule then
/// either, a folder that names a repository elsewhere or a link in its place, and a repository
/// nested in a folder is refused before it starts.
#[test]
fn several_threads_open_no_repository() {
    let Some(fixture) = Fixture::new("walk-threads") else {
        return;
    };
    let far = beside_unknown(&fixture);
    for n in 0..1_200 {
        fixture.write(&format!("pasta{:02}/f{n:04}.txt", n / 100), "um\n");
    }
    fixture.git(&["add", "--all"], b"");
    for name in ["pasta00/modulo", "pasta11/salto"] {
        submodule(&fixture, name);
    }
    fixture.git(&["commit", "--quiet", "--message=Muitos"], b"");
    nested(&join(&fixture.repo, "pasta00/modulo"), &far);
    let beyond = paths::join(&fixture.base, "beyond");
    nested(&beyond, &far);
    junction(&join(&fixture.repo, "pasta11/salto"), &beyond);
    for name in ["pasta00/f0001.txt", "pasta11/f1199.txt", "pasta05/novo.txt"] {
        fixture.write(name, "dois\n");
    }
    assert!(opens(&fixture, None), "the control");
    let index = private_index(&fixture);
    let root = fixture.root();
    let mut store = GitStore::new();
    let status = status_of(&mut store, &root);
    assert!(edited());
    assert_eq!(rows(&status), plain_status(&fixture, &[]).0);
    assert_eq!(status.changes.len(), 3);
    assert!(!opens(&fixture, Some(&index)), "none is opened");
    let nested_at = join(&fixture.repo, "pasta05/outra");
    nested(&nested_at, &far);
    let result = run(&mut store, Request::Status, &root, &AtomicBool::new(false));
    assert_eq!(result, Err(refused(GitReason::Layout)));
}
