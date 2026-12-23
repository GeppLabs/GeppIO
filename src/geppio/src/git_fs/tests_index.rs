//! The index read and written here ([`super::tracked`]), on real repositories: its entries are the
//! ones Git lists, the index Git gets says the same, and nothing else that a forged one says
//! reaches Git.
#![cfg(windows)]

use std::time::SystemTime;

use geppio_core::git::config::RefStorage;

use super::tests::{Fixture, real_status, rows, status_of};
use super::tests_in_place::{change, edit_at, edited, metadata, plain, plain_with};
use super::*;
use geppio_core::git::limits::NODES;

const SHA1: ObjectFormat = ObjectFormat::Sha1;

/// Each entry of the index at `index` as Git lists it, with all it knows of its file; the
/// repository's own index without one.
fn listed(fixture: &Fixture, index: Option<&str>) -> String {
    let index = index.map(|index| ("GIT_INDEX_FILE", index));
    let args = ["ls-files", "-t", "--stage", "--debug", "-z"];
    let output = plain_with(fixture, &args, index.as_slice());
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The entries Git lists, read by the reader of its rows.
fn staged(fixture: &Fixture, format: ObjectFormat) -> Vec<geppio_core::git::listing::Tracked> {
    let printed = plain(fixture, &["ls-files", "-t", "--stage", "-z"]);
    let rows = printed.split_terminator('\0');
    rows.map(|row| listing::staged(row, format).expect("a row of Git"))
        .collect()
}

/// The bytes and the last write time of the project's index.
fn own(fixture: &Fixture) -> (Vec<u8>, SystemTime) {
    let path = metadata(fixture, "index");
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    (std::fs::read(&path).unwrap(), time)
}

/// Writes `bytes` as the index of the fixture, with the time of the one they come from: under a
/// later one, Git takes a file changed in the second of its entry for the one it knows.
fn put(fixture: &Fixture, bytes: &[u8], time: SystemTime) {
    let path = metadata(fixture, "index");
    std::fs::write(&path, bytes).unwrap();
    set_modified(&path, time).unwrap();
}

fn holds(bytes: &[u8], name: &[u8; 4]) -> bool {
    bytes.windows(4).any(|four| four == name)
}

/// Gives the index an entry of every kind: a program, a link, a submodule, a file only
/// intended, one marked to be skipped, one that Git was told not to look at, two names in
/// conflict, one that was, and names Git quotes, that share letters or are long.
fn every_kind(fixture: &Fixture) {
    let hash = |text: &str| {
        let args = ["hash-object", "-w", "--stdin"];
        let printed = String::from_utf8(fixture.git(&args, text.as_bytes())).unwrap();
        printed.trim().to_owned()
    };
    let (one, two) = (hash("um\n"), hash("dois\n"));
    let commit = plain(fixture, &["rev-parse", "HEAD"]);
    let long = vec!["n".repeat(120); 8].join("/");
    let accented = format!("a{}{}o/{} x.txt", '\u{e7}', '\u{e3}', '\u{1f600}');
    let mut entries = format!(
        "100755 {one} 0\trun.sh\n120000 {one} 0\tlink\n160000 {} 0\tmodulo\n\
         100644 {one} 0\t{long}/a.txt\n100644 {two} 0\t{long}/b.txt\n",
        commit.trim()
    );
    for name in ["conflito.txt", "resolvido.txt"] {
        for (stage, oid) in [(1, &one), (2, &two), (3, &one)] {
            entries.push_str(&format!("100644 {oid} {stage}\t{name}\n"));
        }
    }
    entries.push_str(&format!("100644 {one} 0\t{accented}\n"));
    fixture.git(
        &["update-index", "--add", "--index-info"],
        entries.as_bytes(),
    );
    fixture.write("resolvido.txt", "resolvido\n");
    fixture.git(&["add", "--", "resolvido.txt"], b"");
    fixture.write("pretendido.txt", "novo\n");
    fixture.git(&["add", "--intent-to-add", "--", "pretendido.txt"], b"");
    for (mark, name) in [
        ("--skip-worktree", "src/util.ts"),
        ("--skip-worktree", accented.as_str()),
        ("--assume-unchanged", "package.json"),
    ] {
        fixture.git(&["update-index", mark, "--", name], b"");
    }
}

/// Where the next status leaves a copy of the index its Git reads.
fn given(fixture: &Fixture) -> String {
    let seen = paths::join(&fixture.base, "given-index");
    let copy = seen.clone();
    edit_at("status", true, move || {
        let private = LAST_TEMPORARY.with(|t| t.borrow().clone()).unwrap();
        std::fs::copy(join(&private, "repository/index"), copy).unwrap();
    });
    seen
}

/// In both object formats and every version, with every kind of entry and the extensions `TREE`,
/// `REUC`, `UNTR`, `IEOT` and `EOIE`: the entries read are the ones Git lists, the index written
/// from them lists the same with all it knows of each file and is the one the status's Git
/// reads, and the status shows what plain Git shows and leaves the project's index and its time
/// as they were. The one Git wrote after a commit comes out byte for byte.
#[test]
fn the_index_entries_equal_git_s_own_listing() {
    for format in ObjectFormat::ALL {
        let Some(fixture) = Fixture::new(&format!("index-listing-{}", format.value())) else {
            return;
        };
        fixture.repo_teste_in(format);
        let root = fixture.root();
        let copy = paths::join(&fixture.base, "written");
        let check = |version: u32, extensions: &[&[u8; 4]]| {
            let (bytes, time) = own(&fixture);
            let case = format!("{format:?}, version {version}, {extensions:?}");
            assert_eq!(bytes[4..8], version.to_be_bytes(), "{case}");
            for name in extensions {
                assert!(holds(&bytes, name), "{case}: {name:?}");
            }
            let entries = index_entries::entries(&bytes, format, NODES).unwrap();
            assert_eq!(entries.listed(), staged(&fixture, format), "{case}");
            let written = entries.written();
            std::fs::write(&copy, &written).unwrap();
            set_modified(&copy, time).unwrap();
            let before = listed(&fixture, None);
            assert_eq!(listed(&fixture, Some(&copy)), before, "{case}");
            let given = given(&fixture);
            let status = status_of(&mut GitStore::new(), &root);
            assert!(edited());
            assert_eq!(rows(&status), real(&fixture), "{case}");
            assert!(std::fs::read(given).unwrap() == written, "{case}");
            assert_eq!(own(&fixture), (bytes.clone(), time), "{case}");
            assert!(!exists(&metadata(&fixture, "index.lock")).unwrap());
            (bytes, written)
        };
        let as_version = |version: &str| {
            fixture.git(&["update-index", "--index-version", version], b"");
        };
        as_version("2");
        check(2, &[b"TREE"]);
        // Two folders, whose names Git puts in another order in the cache than in the index.
        let (index, time) = own(&fixture);
        fixture.git(&["commit", "--quiet", "--message=Igual"], b"");
        let (bytes, written) = check(2, &[b"TREE"]);
        assert_eq!(bytes, written, "the same index");
        fixture.git(&["reset", "--quiet", "--soft", "HEAD~1"], b"");
        put(&fixture, &index, time);
        as_version("4");
        check(4, &[b"TREE"]);
        as_version("2");
        every_kind(&fixture);
        check(3, &[b"TREE", b"REUC"]);
        as_version("4");
        check(4, &[b"TREE", b"REUC"]);
        plain(&fixture, &["update-index", "--force-untracked-cache"]);
        plain(&fixture, &["status", "--porcelain=v1"]);
        let threads = ["-c", "index.threads=3", "update-index", "--index-version"];
        for version in [3, 4] {
            let text = version.to_string();
            fixture.git(&[&threads[..], &[text.as_str()]].concat(), b"");
            check(version, &[b"TREE", b"REUC", b"UNTR", b"IEOT", b"EOIE"]);
        }
    }
}

/// The write starts from the very bytes the patch was made from: an index that another program
/// put there meanwhile, after the last witness, stops it, although it has the same entries, and
/// stays as that program left it. The one the patch was made from passes.
#[test]
fn an_index_replaced_right_before_the_write_stops_it() {
    let Some(fixture) = Fixture::new("index-late") else {
        return;
    };
    fixture.repo_teste();
    let (root, path) = (fixture.root(), metadata(&fixture, "index"));
    let (bytes, time) = own(&fixture);
    let mut touched = bytes.clone();
    // The change time that the first entry's file had when it was added.
    touched[12] ^= 1;
    let end = touched.len() - SHA1.bytes();
    let sum = SHA1.digest(&touched[..end]);
    touched[end..].copy_from_slice(&sum);
    let read = |bytes: &[u8]| index::ordinary(Some(bytes), SHA1).unwrap();
    assert_eq!(read(&touched), read(&bytes), "the control");
    let mut store = GitStore::new();
    let mut stage = |late: &[u8]| {
        let status = status_of(&mut store, &root);
        let request = Request::Stage(change(&status, "src/main.ts").id);
        LATE_WRITES.with(|c| c.borrow_mut().push(("index", late.to_vec())));
        let result = run(&mut store, request, &root, &AtomicBool::new(false));
        assert!(LATE_WRITES.with(|c| c.borrow().is_empty()), "{result:?}");
        result
    };
    assert_eq!(stage(&touched), Err(GitFailure::stale()));
    assert!(std::fs::read(&path).unwrap() == touched);
    assert!(!exists(&metadata(&fixture, "index.lock")).unwrap());
    put(&fixture, &bytes, time);
    assert_eq!(stage(&bytes), Ok(Reply::Mutated));
}

/// A Stage that comes to its write with less time left than a write may take is refused as
/// late, and the write does not start: the index stays as it was, with no lock, and the same
/// change can be tried again.
#[test]
fn a_stage_without_the_time_for_its_write_writes_nothing() {
    let Some(fixture) = Fixture::new("index-time") else {
        return;
    };
    fixture.repo_teste();
    let (root, path) = (fixture.root(), metadata(&fixture, "index"));
    let before = own(&fixture);
    let mut store = GitStore::new();
    let request = Request::Stage(change(&status_of(&mut store, &root), "src/main.ts").id);
    let mut stage = |limits: Limits| {
        let cancel = AtomicBool::new(false);
        edit_at("apply", true, || {});
        let result = run_with(&mut store, request.clone(), &root, &cancel, limits);
        let started = edited();
        OBJECTS_EDIT.with(|e| *e.borrow_mut() = None);
        (result.map_err(|failure| failure.kind), started)
    };
    // Just under the least time that lets a write start.
    let late = Limits {
        timeout: Duration::from_millis(4_990),
        ..Limits::default()
    };
    assert_eq!(stage(late), (Err(GitError::Timeout), false));
    assert_eq!(own(&fixture), before);
    assert!(!exists(&metadata(&fixture, "index.lock")).unwrap());
    assert_eq!(stage(Limits::default()), (Ok(Reply::Mutated), true));
    assert!(std::fs::read(&path).unwrap() != before.0);
}

/// The rows plain Git gives with the options of this boundary's status.
fn real(fixture: &Fixture) -> Vec<String> {
    let args = [
        "--no-optional-locks",
        "-c",
        "core.longpaths=true",
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--ignore-submodules=all",
    ];
    let printed = plain(fixture, &args);
    let mut rows: Vec<String> = printed.split_terminator('\0').map(str::to_owned).collect();
    rows.sort();
    rows
}

/// What an index of the fixture holds: where its entries end, and each one's bytes.
fn parts(bytes: &[u8]) -> (usize, Vec<Vec<u8>>) {
    let number = |at: usize| usize::from(bytes[at]) << 8 | usize::from(bytes[at + 1]);
    let (mut start, mut entries) = (12, Vec::new());
    for _ in 0..number(10) {
        // Two bytes of flags after the 60 of the file and the object, the name, and one to
        // eight zeros.
        let end = start + (62 + (number(start + 60) & 0xfff) + 8) / 8 * 8;
        entries.push(bytes[start..end].to_vec());
        start = end;
    }
    (start, entries)
}

fn extension(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len()).unwrap().to_be_bytes();
    [&name[..], &length, data].concat()
}

/// Git reads a large index in several threads, each from the place that a table in the index
/// gives, so a forged table shows it an entry that is not among the others: a name hidden in an
/// extension that says nothing. No such table is in the index it gets, and it is told to use one
/// thread.
#[test]
fn a_forged_offset_table_shows_nothing_else() {
    let Some(fixture) = Fixture::new("index-offsets") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        fixture.write(name, "um\n");
    }
    fixture.git(&["add", "--all"], b"");
    let path = metadata(&fixture, "index");
    let bytes = std::fs::read(&path).unwrap();
    let (end, mut entries) = parts(&bytes);
    let at = entries[3].windows(5).position(|five| five == b"d.txt");
    entries[3][at.unwrap()] = b'z';
    let hidden = extension(b"XTRA", &entries[2..].concat());
    let place = |at: usize, count: u32| {
        let at = u32::try_from(at).unwrap();
        [at.to_be_bytes(), count.to_be_bytes()].concat()
    };
    let table = [&1u32.to_be_bytes()[..], &place(12, 2), &place(end + 8, 2)].concat();
    let table = extension(b"IEOT", &table);
    let heads = [&hidden[..8], &table[..8]].concat();
    let ends = [
        &u32::try_from(end).unwrap().to_be_bytes()[..],
        &SHA1.digest(&heads),
    ]
    .concat();
    let mut forged = [&bytes[..end], &hidden, &table, &extension(b"EOIE", &ends)].concat();
    forged.extend(SHA1.digest(&forged));
    std::fs::write(&path, forged).unwrap();
    let status = |threads: &str| {
        let threads = format!("index.threads={threads}");
        let args = [
            "--no-optional-locks",
            "-c",
            &threads,
            "status",
            "--porcelain=v1",
        ];
        plain(&fixture, &args)
    };
    assert!(status("4").contains("z.txt"), "the control");
    let expected = ["A  a.txt", "A  b.txt", "A  c.txt", "A  d.txt"];
    let given = given(&fixture);
    let shown = status_of(&mut GitStore::new(), &fixture.root());
    assert!(edited());
    assert_eq!(rows(&shown), expected);
    let given = std::fs::read(&given).unwrap();
    assert_eq!(given[..end], bytes[..end]);
    for name in [b"XTRA", b"IEOT", b"EOIE"] {
        assert!(!holds(&given, name), "{name:?}");
    }
}

/// The index of the fixture (SHA-1) with `trees` as its cache of trees, in the place of its own.
fn with_trees(fixture: &Fixture, trees: &[u8]) {
    let (bytes, time) = own(fixture);
    let mut forged = [&bytes[..parts(&bytes).0], &extension(b"TREE", trees)].concat();
    forged.extend(SHA1.digest(&forged));
    put(fixture, &forged, time);
}

/// Git passes over a folder whose tree, as the index's cache of trees names it, is the commit's:
/// a cache that gives a changed folder the commit's name hides its changes from plain Git, and
/// from no status, whose Git gets a cache made of the entries.
#[test]
fn a_forged_cache_of_trees_hides_nothing() {
    let Some(fixture) = Fixture::new("index-trees") else {
        return;
    };
    fixture.repo_teste();
    fixture.git(&["add", "--", "src/main.ts"], b"");
    let tree = plain(&fixture, &["rev-parse", "HEAD:src"]);
    let digits = tree.trim().as_bytes().chunks(2);
    let digits = digits.map(|two| std::str::from_utf8(two).unwrap());
    let tree: Vec<u8> = digits
        .map(|two| u8::from_str_radix(two, 16).unwrap())
        .collect();
    with_trees(&fixture, &[b"\0-1 1\nsrc\x002 0\n", &tree[..]].concat());
    let changed = "M  src/main.ts".to_owned();
    assert!(!real(&fixture).contains(&changed), "the control");
    let mut store = GitStore::new();
    let status = status_of(&mut store, &fixture.root());
    assert!(rows(&status).contains(&changed), "{status:?}");
}

/// An index can hold a folder and an entry of the folder's own name, as a conflict half resolved
/// leaves it. Git keeps no tree of such a folder: with one, it would pass over as many entries
/// as the folder has from where the entry is, and not show the ones between them.
#[test]
fn a_folder_with_the_name_of_an_entry_hides_nothing() {
    let Some(fixture) = Fixture::new("index-same-name") else {
        return;
    };
    fixture.repo_teste();
    fixture.git(&["add", "--all"], b"");
    fixture.git(&["commit", "--quiet", "--message=Tudo"], b"");
    let blob = plain(&fixture, &["rev-parse", ":package.json"]);
    let blob = blob.trim();
    let new = format!("100644 {blob} 0\tdocs-novo.txt\n100644 {blob} 3\tdocs\n");
    fixture.git(&["update-index", "--index-info"], new.as_bytes());
    let listed = plain(&fixture, &["ls-files"]);
    assert!(listed.contains("docs/guia.md"), "{listed}");
    let status = status_of(&mut GitStore::new(), &fixture.root());
    assert_eq!(rows(&status), real(&fixture));
    assert!(rows(&status).contains(&"AD docs-novo.txt".to_owned()));
}

/// Git reads a cache of trees one folder inside another, so one nested without end stops it. A
/// status is not affected, as its Git gets another cache. Stage has Git read the project's own
/// index in the private folder first, so it stops there: nothing is written, and no lock stays
/// behind to stop the next one.
#[test]
fn an_index_that_git_cannot_read_stops_stage_before_the_write() {
    let Some(fixture) = Fixture::new("index-nested") else {
        return;
    };
    fixture.repo_teste();
    let nested = [
        &b"\0-1 1\n"[..],
        &b"a\0-1 1\n".repeat(100_000),
        b"a\0-1 0\n",
    ]
    .concat();
    with_trees(&fixture, &nested);
    let stopped = plain_with(&fixture, &["ls-files"], &[]);
    assert!(!stopped.status.success(), "the control");
    let (root, before) = (fixture.root(), own(&fixture));
    let mut store = GitStore::new();
    let status = status_of(&mut store, &root);
    let main = change(&status, "src/main.ts");
    assert!(main.stage, "the index is an ordinary one");
    let cancel = AtomicBool::new(false);
    let staged = run(&mut store, Request::Stage(main.id), &root, &cancel);
    assert_eq!(staged, Err(GitError::Unavailable.into()));
    assert_eq!(own(&fixture), before);
    assert!(!exists(&metadata(&fixture, "index.lock")).unwrap());
}

/// An index of another version, one with an extension that Git must understand, one that names
/// entries kept elsewhere, one cut short and one whose checksum is not its own refuse before
/// Git reads it; an extension that Git may pass over does not.
#[test]
fn an_index_that_is_not_understood_refuses_before_git_reads_it() {
    let Some(fixture) = Fixture::new("index-refused") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let path = metadata(&fixture, "index");
    let bytes = std::fs::read(&path).unwrap();
    let body = &bytes[..bytes.len() - 20];
    let summed = |mut body: Vec<u8>| {
        body.extend(SHA1.digest(&body));
        body
    };
    let with = |name: &[u8; 4]| summed([body, &extension(name, b"")].concat());
    let mut version = body.to_vec();
    version[7] = 5;
    let mut changed = bytes.clone();
    *changed.last_mut().unwrap() ^= 1;
    let refused = Err(GitFailure::with(GitError::Unsupported, GitReason::Index));
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    for (case, index, expected) in [
        ("the control", with(b"ZZZZ"), Ok(())),
        ("an extension", with(b"zzzz"), refused),
        ("a split index", with(b"link"), refused),
        ("a version", summed(version), refused),
        (
            "cut short",
            summed(body[..body.len() - 9].to_vec()),
            refused,
        ),
        ("a checksum", changed, refused),
        ("an empty file", Vec::new(), refused),
    ] {
        std::fs::write(&path, index).unwrap();
        store.take_timing();
        for request in [Request::Status, Request::History] {
            let result = run(&mut store, request, &root, &AtomicBool::new(false));
            assert_eq!(result.map(|_| ()), expected, "{case}");
            let programs = store.take_timing().programs;
            assert_eq!(programs == 0, expected.is_err(), "{case}: {programs}");
        }
    }
}

/// The names of 10,000 files, more than one of Git's answers may take, are read here: the
/// project gets a status, in as many programs as a small one's. The files are marked to be
/// skipped and none is on disk, so only the index is large. One with more entries than the
/// operation takes refuses, however few files there are on disk.
#[test]
fn a_project_of_ten_thousand_files_gets_a_status() {
    let Some(fixture) = Fixture::new("index-many") else {
        return;
    };
    fixture.repo_teste();
    let blob = plain(&fixture, &["rev-parse", ":package.json"]);
    let names: Vec<String> = (0..10_000)
        .map(|n| format!("muitos/{:03}/arquivo-{n:05}.txt", n / 100))
        .collect();
    let row = |name: &String| format!("100644 {}\t{name}\0", blob.trim());
    let entries: String = names.iter().map(row).collect();
    fixture.git(&["update-index", "-z", "--index-info"], entries.as_bytes());
    let skip = ["update-index", "--skip-worktree", "-z", "--stdin"];
    fixture.git(&skip, names.join("\0").as_bytes());
    fixture.git(&["commit", "--quiet", "--message=Muitos"], b"");
    fixture.write("src/main.ts", "export function main() {\n  return 3\n}\n");
    let listed = plain(&fixture, &["ls-files", "-t", "--stage", "-z"]);
    assert!(listed.len() > OUTPUT, "the control: {}", listed.len());
    let mut store = GitStore::new();
    let status = status_of(&mut store, &fixture.root());
    assert_eq!(rows(&status), real_status(&fixture));
    assert_eq!(store.take_timing().programs, 6);
    let within = |nodes: usize| {
        let limits = Limits {
            nodes,
            ..Limits::default()
        };
        let cancel = AtomicBool::new(false);
        let result = run_with(
            &mut GitStore::new(),
            Request::Status,
            &fixture.root(),
            &cancel,
            limits,
        );
        result.map(|_| ()).map_err(|e| e.kind)
    };
    assert_eq!(within(10_005), Ok(()), "the control");
    assert_eq!(within(10_004), Err(GitError::Limit));
}
