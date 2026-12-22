//! What Git must not look at in the working tree ([`super::tracked`]): a submodule's folder and
//! whatever else stands in its place, a folder that only looks like a submodule's, and one that
//! only the index's own ignore rules show.
#![cfg(windows)]

use super::tests::{Fixture, history_of, real_status, rows, status_of};
use super::tests_in_place::{
    change, edit_at, edited, junction, metadata, plain, plain_with, sorted, unix,
};
use super::*;

const SHA1: ObjectFormat = ObjectFormat::Sha1;

/// The configuration of a repository of a version Git does not know: it warns about it as soon
/// as it opens the repository, and goes on.
const UNKNOWN: &str = "[core]\n\trepositoryformatversion = 99\n";

/// Whether plain Git, asked to ignore submodules, opens a repository of an unknown version
/// during a status of the fixture, read with its own index or with the one at `index`.
fn opens(fixture: &Fixture, index: Option<&str>) -> bool {
    let args = ["status", "--porcelain=v1", "--ignore-submodules=all"];
    let index = index.map(|index| ("GIT_INDEX_FILE", index));
    let output = plain_with(fixture, &args, index.as_slice());
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).contains("version")
}

/// Where the next status run of this boundary leaves a copy of the private index it reads.
fn private_index(fixture: &Fixture) -> String {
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
        Reply::Status(status) => rows(&status),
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
    let status = status_of(&mut GitStore::new(), &fixture.root());
    assert_eq!(rows(&status), real_status(&fixture));
    assert!(rows(&status).contains(&" M docs/guia.md".to_owned()));
    assert!(status.changes.iter().all(|c| !c.stage && !c.unstage));
}

/// Whatever stands in a submodule's place, Git opens nothing through it: an empty folder and a
/// junction to a folder whose `.git` file names a repository are marked in the private index,
/// and only they cost the two runs that mark them; nothing and a plain file need no mark. In
/// conflict, where Git refuses the mark, an empty folder is shown, and a `.git` file and a
/// junction refuse before Git's status starts, as does a name whose mark Git passes over.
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
    assert_eq!(spent, [8, 8, 10, 10]);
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
    // A name Git's rules refuse: it marks nothing and says it succeeded.
    fixture.git(&["update-index", "--force-remove", "modulo"], b"");
    submodule(&fixture, "con .txt");
    plain(&fixture, &["update-index", "--skip-worktree", "con .txt"]);
    let listed = plain(&fixture, &["ls-files", "-t", "con .txt"]);
    assert_eq!(listed, "H con .txt\n", "the control");
    nested(&join(&fixture.repo, "con .txt"), &far);
    assert_eq!(attempt(&root), refused(GitReason::Index));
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
    // The disk takes both sigmas for one letter; the lowercase of the capital one, at the end
    // of a word, is a third. A file whose name has the Kelvin sign for the `K` has the entry's
    // lowercase, and is another name on disk.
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
            assert_eq!(
                attempt(&root),
                refused(GitReason::WorktreeRedirect),
                "{name}"
            );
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
    let mut taken = Taken::default();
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
