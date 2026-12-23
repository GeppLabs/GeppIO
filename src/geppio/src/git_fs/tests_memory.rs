//! The bound on the memory of each Git run ([`Limits::memory`]): small prepared inputs that Git
//! expands without end or far past their size, and a large ordinary repository. The bounds here
//! are small, and the inputs grow slowly, so a run without its bound does not fill the machine.
#![cfg(windows)]

use geppio_core::git::config::RefStorage;

use super::tests::{FIXTURE_BOUNDS, Fixture, history_of, rows, status_of};
use super::tests_in_place::{change, edit_at, edited, metadata};
use super::*;
use geppio_core::git::limits::MEMORY;

/// 64 MiB: enough for every run on a small repository (about 10 MiB), too little for the
/// prepared inputs.
const SMALL: usize = MEMORY / 16;
/// 4 MiB: too little for any Git.
const TINY: usize = MEMORY / 256;

/// The first line Git prints for a command.
fn printed(fixture: &Fixture, args: &[&str], input: &[u8]) -> String {
    let printed = String::from_utf8(fixture.git(args, input)).unwrap();
    printed.lines().next().unwrap().to_owned()
}

/// Makes `tree` the tree of the only commit of `main`; returns the commit.
fn commit(fixture: &Fixture, tree: &str) -> String {
    let made = printed(fixture, &["commit-tree", tree, "-m", "Primeiro"], b"");
    fixture.git(&["update-ref", "refs/heads/main", &made], b"");
    made
}

/// The tree of twenty names, each the same tree of twenty names, fourteen levels down: fifteen
/// small objects that stand for more files than any disk holds.
fn endless_tree(fixture: &Fixture) -> String {
    let mut oid = printed(fixture, &["hash-object", "-w", "--stdin"], b"x\n");
    let mut kind = "100644 blob";
    for _ in 0..14 {
        let entries: String = (0..20)
            .map(|n| format!("{kind} {oid}\tn{n:03}\n"))
            .collect();
        oid = printed(fixture, &["mktree"], entries.as_bytes());
        kind = "040000 tree";
    }
    oid
}

/// An index of version 4, where a name takes from the one before it what they share: two
/// thousand names that share sixty thousand letters, 198 KB that take 120 MiB once read.
fn swollen_index() -> Vec<u8> {
    const NAMES: usize = 2_000;
    let entry = |bytes: &mut Vec<u8>, strip: u8, name: &str| {
        let mut fixed = [0u8; 62];
        fixed[24..28].copy_from_slice(&0o100_644_u32.to_be_bytes());
        fixed[40..60].fill(1);
        // A name of 4,095 bytes or more gives that number as its length.
        fixed[60..].copy_from_slice(&0x0fff_u16.to_be_bytes());
        bytes.extend_from_slice(&fixed);
        bytes.push(strip);
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
    };
    let mut bytes = b"DIRC".to_vec();
    for number in [4, NAMES as u32] {
        bytes.extend_from_slice(&number.to_be_bytes());
    }
    entry(&mut bytes, 0, &("d".repeat(60_000) + "00000"));
    for n in 1..NAMES {
        entry(&mut bytes, 5, &format!("{n:05}"));
    }
    let trailer = ObjectFormat::Sha1.digest(&bytes);
    bytes.extend_from_slice(&trailer);
    bytes
}

/// One Git run on the real repository with `memory` and `output` bytes at most.
fn read(fixture: &Fixture, args: &[&str], output: usize, memory: usize) -> R<Vec<u8>> {
    let mut full = vec!["-C".to_owned(), fixture.repo.clone()];
    full.extend(args.iter().map(|a| (*a).to_owned()));
    let bounds = Bounds {
        output,
        memory,
        ..FIXTURE_BOUNDS
    };
    let (executable, home) = (&fixture.executable, Path::new(&fixture.home));
    git_process::run(executable, &full, home, &|| false, bounds, Io::default())
}

/// A commit whose tree expands without end: its status and its details stop as a limit, not at
/// the deadline, and leave no private folder; the same operations work on an ordinary commit
/// under the same bound, before and after. The bound is the operation's own: with too little
/// for any Git, the ordinary commit stops as a limit too.
#[test]
fn a_tree_that_expands_without_end_is_a_limit() {
    let Some(fixture) = Fixture::new("endless-tree") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let cancel = AtomicBool::new(false);
    let mut store = GitStore::new();
    let ordinary = printed(&fixture, &["rev-parse", "HEAD"], b"");
    let expected = rows(&status_of(&mut store, &root));
    let ask = |store: &mut GitStore, request, memory| {
        let limits = Limits {
            memory,
            ..Limits::default()
        };
        let result = run_with(store, request, &root, &cancel, limits);
        let last = LAST_TEMPORARY.with(|t| t.borrow().clone()).unwrap();
        assert!(!exists(&last).unwrap(), "private copies are removed");
        result
    };
    let status_in = |store: &mut GitStore, memory| {
        ask(store, Request::Status, memory).map(|reply| match reply {
            Reply::Status(status) => rows(status.status()),
            other => panic!("status: {other:?}"),
        })
    };
    let details = |store: &mut GitStore, memory| {
        let page = match history_of(store, &root) {
            Ok(Reply::Page(page)) => page,
            other => panic!("history: {other:?}"),
        };
        let commit = Request::HistoryCommit {
            snapshot: page.snapshot,
            commit: page.commits[0].id,
        };
        ask(store, commit, memory).map(|_| ())
    };
    assert_eq!(status_in(&mut store, SMALL).as_ref(), Ok(&expected));
    assert_eq!(details(&mut store, SMALL), Ok(()));
    assert_eq!(status_in(&mut store, TINY), Err(GitFailure::limit()));
    assert_eq!(details(&mut store, TINY), Err(GitFailure::limit()));
    commit(&fixture, &endless_tree(&fixture));
    assert_eq!(status_in(&mut store, SMALL), Err(GitFailure::limit()));
    assert_eq!(details(&mut store, SMALL), Err(GitFailure::limit()));
    fixture.git(&["update-ref", "refs/heads/main", &ordinary], b"");
    assert_eq!(status_in(&mut store, SMALL), Ok(expected));
}

/// An index that takes hundreds of times its size once read stops as a limit. The command asks
/// for a name that is not there, so nothing but the memory can stop it: with enough, it
/// answers, with nothing.
#[test]
fn an_index_that_swells_in_memory_is_a_limit() {
    let Some(fixture) = Fixture::new("swollen-index") else {
        return;
    };
    fixture.init(ObjectFormat::Sha1, RefStorage::Files);
    std::fs::write(metadata(&fixture, "index"), swollen_index()).unwrap();
    let absent = |memory| {
        let args = ["ls-files", "--stage", "-z", "--", "absent"];
        read(&fixture, &args, OUTPUT, memory)
    };
    assert_eq!(absent(SMALL), Err(GitFailure::limit()));
    assert_eq!(absent(MEMORY), Ok(Vec::new()));
}

/// The index write has the bound too. Another program puts an index that swells in the place of
/// the one checked, just before the write: Git is refused the memory to read it and leaves it as
/// it is, and what it did is told as uncertain. With enough memory Git adds the entry (the
/// control, first: a refused Git can leave `index.lock`, which would stop the next Stage).
#[test]
fn a_write_refused_memory_leaves_the_index_as_it_was() {
    let Some(fixture) = Fixture::new("refused-write") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let cancel = AtomicBool::new(false);
    let index = metadata(&fixture, "index");
    let ordinary = std::fs::read(&index).unwrap();
    let swollen = swollen_index();
    for (memory, written) in [(MEMORY, true), (SMALL, false)] {
        let limits = Limits {
            memory,
            ..Limits::default()
        };
        std::fs::write(&index, &ordinary).unwrap();
        let mut store = GitStore::new();
        let new = change(&status_of(&mut store, &root), "docs/notas.txt").id;
        let (place, bytes) = (index.clone(), swollen.clone());
        edit_at("apply", true, move || std::fs::write(place, bytes).unwrap());
        let staged = run_with(&mut store, Request::Stage(new), &root, &cancel, limits);
        assert_eq!(staged, Err(GitError::Uncertain.into()), "{limits:?}");
        assert!(edited(), "the write ran");
        let kept = std::fs::read(&index).unwrap() == swollen;
        assert_eq!(kept, !written, "{limits:?}");
    }
}

/// Git reads the most entries an operation looks at ([`Limits::nodes`]) in a quarter of the
/// bound: the index, a commit of all of them, and a status in which each is a change. They are
/// marked to be skipped, as none is on disk: Git takes half a minute to find that many missing.
#[test]
fn the_most_files_of_an_operation_fit_in_a_quarter_of_the_bound() {
    const FILES: usize = 200_000;
    assert_eq!(Limits::default().nodes, FILES);
    let Some(fixture) = Fixture::new("most-files") else {
        return;
    };
    fixture.init(ObjectFormat::Sha1, RefStorage::Files);
    let blob = printed(&fixture, &["hash-object", "-w", "--stdin"], b"x\n");
    let names: Vec<String> = (0..FILES)
        .map(|n| format!("area{:03}/module/source_file_{:04}.txt", n / 1000, n % 1000))
        .collect();
    let row = |name: &String| format!("100644 {blob}\t{name}\n");
    let entries: String = names.iter().map(row).collect();
    fixture.git(&["update-index", "--index-info"], entries.as_bytes());
    let skip = ["update-index", "--skip-worktree", "-z", "--stdin"];
    fixture.git(&skip, names.join("\0").as_bytes());
    let tree = printed(&fixture, &["write-tree"], b"");
    let ends = |args: &[&str]| {
        let output = read(&fixture, args, 64 * 1024 * 1024, MEMORY / 4).unwrap();
        output.iter().filter(|byte| **byte == 0).count()
    };
    assert_eq!(ends(&["ls-files", "-t", "--stage", "-z"]), FILES);
    assert_eq!(ends(&["status", "--porcelain=v1", "-z"]), FILES, "added");
    let made = commit(&fixture, &tree);
    // A commit's row ends its columns and its name.
    let details = ["diff-tree", "-r", "--raw", "-z", "--root", "--no-commit-id"];
    assert_eq!(ends(&[&details[..], &[&made]].concat()), 2 * FILES);
}
