//! The repository's objects read where they are ([`super::objects`]): what a run copies, what
//! the check of the object folder admits and refuses, what each input of a hostile repository
//! can do, and that nothing touches the folder before the write.
#![cfg(windows)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::SystemTime;

use geppio_core::git::config::{RefStorage, RepositoryConfig};

use super::tests::{FIXTURE_BOUNDS, Fixture, act, history_of, probe, real_status, rows, status_of};
use super::tests_places::below;
use super::*;
use crate::host_fs::asked::{note, noted};

const SHA1: ObjectFormat = ObjectFormat::Sha1;
const SHA256: ObjectFormat = ObjectFormat::Sha256;
/// A time of the past, older than any file a test makes.
const PAST: Duration = Duration::from_secs(1_700_000_000);
const REFUSED: GitFailure = GitFailure::with(GitError::Unsupported, GitReason::Metadata);

/// The size of the index that a status of the fixture (SHA-1) gives Git: the entries of its own,
/// with a cache of trees made of them.
pub(super) fn given_index(fixture: &Fixture) -> u64 {
    let bytes = std::fs::read(metadata(fixture, "index")).unwrap();
    let entries = index_entries::entries(&bytes, SHA1, 100).unwrap();
    entries.written().len() as u64
}

/// Every file and folder under `folder`: its size and last write time (a folder's size is 0).
pub(super) fn entries(folder: &str) -> BTreeMap<String, (u64, SystemTime)> {
    let mut found = BTreeMap::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = paths::join(&next, &entry.unwrap().file_name().to_string_lossy());
            let meta = std::fs::symlink_metadata(&path).unwrap();
            let size = if meta.is_dir() { 0 } else { meta.len() };
            if meta.is_dir() {
                pending.push(path.clone());
            }
            found.insert(path, (size, meta.modified().unwrap()));
        }
    }
    found
}

/// The porcelain rows expected, in the order [`rows`] gives them.
pub(super) fn sorted(rows: &[&str]) -> Vec<String> {
    let mut rows: Vec<String> = rows.iter().map(|r| (*r).to_owned()).collect();
    rows.sort();
    rows
}

/// The metadata path `name` (with `/`) of the fixture's repository.
pub(super) fn metadata(fixture: &Fixture, name: &str) -> String {
    join(&fixture.repo, &format!(".git/{name}"))
}

pub(super) fn unix(path: &str) -> String {
    path.replace('\\', "/")
}

/// Writes over a file whatever its attributes (Git keeps its objects read-only).
fn replace(path: &str, bytes: &[u8]) {
    writable(path);
    std::fs::write(path, bytes).unwrap();
}

#[allow(clippy::permissions_set_readonly_false)]
fn writable(path: &str) {
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(false);
    std::fs::set_permissions(path, permissions).unwrap();
}

/// A junction at `link` to the folder `target`.
pub(super) fn junction(link: &str, target: &str) {
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J", link, target])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    assert!(made.is_ok_and(|s| s.success()), "a junction at {link}");
}

/// Another program that made the empty folder `path` a junction to `target` in its place, where it
/// stays the same object of the disk, and that keeps it open until this is dropped: meanwhile a
/// listing of the folder it is in can still call it a folder.
pub(super) struct InPlace(std::process::Child);

const IN_PLACE: &str = r#"
$ErrorActionPreference = 'Stop'
$disk = Add-Type -PassThru -Namespace GeppIO -Name Disk -MemberDefinition '
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(string name,
    uint access, uint share, IntPtr security, uint creation, uint flags, IntPtr template);
[DllImport("kernel32.dll", SetLastError = true)]
public static extern bool DeviceIoControl(Microsoft.Win32.SafeHandles.SafeFileHandle file,
    uint code, byte[] input, int size, IntPtr output, int room, out int written, IntPtr later);'
$none = [IntPtr]::Zero
$file = $disk::CreateFileW($env:JUNCTION, 0x40000000, 7, $none, 3, 0x02200000, $none)
$name = [Text.Encoding]::Unicode.GetBytes('\??\' + $env:TARGET)
$data = [BitConverter]::GetBytes(0xA0000003)
foreach ($n in ($name.Length + 12), 0, 0, $name.Length, ($name.Length + 2), 0) {
    $data += [BitConverter]::GetBytes([uint16]$n)
}
$data += $name + [byte[]](0, 0, 0, 0)
$written = 0
'set: ' + $disk::DeviceIoControl($file, 0x900A4, $data, $data.Length, $none, 0, [ref]$written, $none)
[void][Console]::In.ReadLine()
$file.Close()
"#;

pub(super) fn in_place(path: &str, target: &str) -> InPlace {
    use std::io::BufRead as _;
    let mut program = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", IN_PLACE])
        .envs([("JUNCTION", path), ("TARGET", target)])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = String::new();
    let mut answers = std::io::BufReader::new(program.stdout.as_mut().unwrap());
    answers.read_line(&mut said).unwrap();
    let held = InPlace(program);
    assert_eq!(
        said.trim_end(),
        "set: True",
        "a junction in the place of {path}"
    );
    held
}

impl Drop for InPlace {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

/// Moves the folder `path` to `elsewhere` and leaves a junction to it.
pub(super) fn redirect(path: &str, elsewhere: &str) {
    std::fs::rename(path, elsewhere).unwrap();
    junction(path, elsewhere);
}

/// Undoes [`redirect`].
pub(super) fn restore(path: &str, elsewhere: &str) {
    std::fs::remove_dir(path).unwrap();
    std::fs::rename(elsewhere, path).unwrap();
}

/// Plain Git on the repository, with only the person's own configuration kept out: the
/// control that shows what an input does outside the boundary.
pub(super) fn plain(fixture: &Fixture, args: &[&str]) -> String {
    let output = plain_with(fixture, args, &[]);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// [`plain`] with more variables, and all that Git answered.
pub(super) fn plain_with(
    fixture: &Fixture,
    args: &[&str],
    variables: &[(&str, &str)],
) -> std::process::Output {
    let mut command = std::process::Command::new(&fixture.executable);
    // A variable of the shell the tests run in could name another repository.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().to_uppercase().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .args(["-C", &fixture.repo])
        .args(args)
        .env("HOME", &fixture.home)
        .env("USERPROFILE", &fixture.home)
        .env("XDG_CONFIG_HOME", &fixture.home)
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "NUL")
        .env("LC_ALL", "C")
        .envs(variables.iter().copied())
        .output()
        .unwrap()
}

/// Packs every object and writes each file Git can put beside a pack: the reverse index, the
/// bitmap, the multi-pack index and the commit graph.
fn pack(fixture: &Fixture) {
    fixture.git(&["-c", "gc.auto=0", "repack", "-adb", "--quiet"], b"");
    fixture.git(&["multi-pack-index", "write"], b"");
    fixture.git(&["commit-graph", "write", "--reachable"], b"");
    let names = entries(&metadata(fixture, "objects"));
    for part in [".rev", ".bitmap", "multi-pack-index", "commit-graph"] {
        assert!(names.keys().any(|n| n.ends_with(part)), "{part}: {names:?}");
    }
}

fn lines(printed: &str) -> Vec<String> {
    printed.lines().map(str::to_owned).collect()
}

/// The subjects of the history's first page.
fn subjects(store: &mut GitStore, root: &Root) -> Vec<String> {
    match history_of(store, root) {
        Ok(Reply::Page(page)) => page.commits.into_iter().map(|c| c.subject).collect(),
        other => panic!("history: {other:?}"),
    }
}

pub(super) fn change(status: &GitStatus, name: &str) -> GitChange {
    let found = status.changes.iter().find(|c| c.name == name);
    found
        .unwrap_or_else(|| panic!("{name} in {status:?}"))
        .clone()
}

/// A store with what each kind of request needs, and one request of each kind that reads
/// objects: the status, a comparison, Stage, Unstage, a history page, a commit's details and
/// a historical comparison. Those that change nothing succeeded once.
fn requests(root: &Root) -> (GitStore, [Request; 7]) {
    let mut store = GitStore::new();
    let status = status_of(&mut store, root);
    let main = change(&status, "src/main.ts").id;
    let readme = change(&status, "LEIA-ME.md").id;
    let Ok(Reply::Page(page)) = history_of(&mut store, root) else {
        panic!("history");
    };
    let (snapshot, commit) = (page.snapshot, page.commits[1].id);
    let details = Request::HistoryCommit { snapshot, commit };
    let detail = match run(&mut store, details.clone(), root, &AtomicBool::new(false)) {
        Ok(Reply::Commit(detail)) => detail,
        other => panic!("details: {other:?}"),
    };
    let requests = [
        Request::Status,
        Request::Compare(main),
        Request::Stage(main),
        Request::Unstage(readme),
        Request::History,
        details,
        Request::HistoryCompare {
            snapshot,
            commit,
            file: detail.files[0].id,
        },
    ];
    for request in [&requests[1], &requests[6]] {
        let result = run(&mut store, request.clone(), root, &AtomicBool::new(false));
        assert!(matches!(result, Ok(Reply::Comparison(_))), "{result:?}");
    }
    (store, requests)
}

/// Each request, from the same store: refused with nothing run and nothing shown.
fn assert_all_refuse(root: &Root, (store, requests): &(GitStore, [Request; 7]), case: &str) {
    for request in requests {
        let mut store = store.clone();
        let result = run(&mut store, request.clone(), root, &AtomicBool::new(false));
        // A read of a history already shown ends that history.
        let expected = match request {
            Request::HistoryCommit { .. } | Request::HistoryCompare { .. } => GitFailure::stale(),
            _ => REFUSED,
        };
        assert_eq!(result, Err(expected), "{case}: {request:?}");
        assert_eq!(store.take_timing().programs, 0, "{case}: {request:?}");
    }
}

/// Runs `edit` once, before (`checked` false) or after the check of the object folder right
/// before the next in-place run of `command`.
pub(super) fn edit_at(command: &'static str, checked: bool, edit: impl FnOnce() + 'static) {
    OBJECTS_EDIT.with(|e| *e.borrow_mut() = Some((command, checked, Box::new(edit))));
}

pub(super) fn edited() -> bool {
    OBJECTS_EDIT.with(|e| e.borrow().is_none())
}

/// A read copies `HEAD` and the references and no object, and only a status writes an index:
/// the private object folder is empty when Git starts reading, and the files and bytes made
/// are those small ones.
#[test]
fn a_status_copies_no_object() {
    let Some(fixture) = Fixture::new("in-place") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let small: u64 = ["HEAD", "refs/heads/main"]
        .map(|name| std::fs::metadata(metadata(&fixture, name)).unwrap().len())
        .iter()
        .sum();
    let (store, requests) = requests(&root);
    for request in requests.iter().filter(|r| r.mutation().is_none()) {
        let mut store = store.clone();
        let seen = Rc::new(RefCell::new(None));
        let found = seen.clone();
        PRIVATE_EDIT.with(|e| {
            *e.borrow_mut() = Some(Box::new(move |shadow| {
                *found.borrow_mut() = Some(entries(&paths::join(shadow, "objects")));
            }));
        });
        let result = run(&mut store, request.clone(), &root, &AtomicBool::new(false));
        assert!(result.is_ok(), "{request:?}: {result:?}");
        assert_eq!(*seen.borrow(), Some(BTreeMap::new()), "{request:?}");
        let spent = store.take_timing();
        let expected = match request {
            Request::Status => (3, small + given_index(&fixture)),
            _ => (2, small),
        };
        assert_eq!((spent.files, spent.bytes), expected, "{request:?}");
    }
}

/// `objects/info/alternates` and `http-alternates`, in any letter case, refuse every request
/// before any program runs. One that appears once the folder was checked is refused before
/// the next run, and right after the run that could have followed it, so nothing it leads to
/// is shown or written; one that appears right before the write stops the write, and one that
/// appears during it makes its result uncertain. (`http-alternates` is for transfers: Git
/// reads nothing through it here.)
#[test]
fn an_alternates_file_is_refused() {
    let Some(fixture) = Fixture::new("alternates") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let cancel = AtomicBool::new(false);
    // Another repository's object folder, with an object this one lacks.
    let other = paths::join(&fixture.base, "other");
    let init = ["init", "--quiet", "--bare", "--object-format=sha1", &other];
    fixture.git(&init, b"");
    let git_dir = format!("--git-dir={other}");
    let foreign = fixture.git(&[&git_dir, "hash-object", "-w", "--stdin"], b"alheio\n");
    let foreign = String::from_utf8(foreign).unwrap();
    let read = ["cat-file", "blob", foreign.trim()];
    let elsewhere = format!("{}/objects\n", unix(&other)).into_bytes();
    let held = requests(&root);
    std::fs::create_dir_all(metadata(&fixture, "objects/info")).unwrap();
    for name in ["alternates", "http-alternates", "ALTERNATES"] {
        let file = metadata(&fixture, &format!("objects/info/{name}"));
        std::fs::write(&file, &elsewhere).unwrap();
        assert_all_refuse(&root, &held, name);
        if name == "alternates" {
            assert_eq!(plain(&fixture, &read), "alheio\n", "the control");
        }
        std::fs::remove_file(&file).unwrap();
        assert!(!plain_with(&fixture, &read, &[]).status.success());
    }
    status_of(&mut GitStore::new(), &root);
    // Right before the status, which never starts; nothing else does, as what this store knows
    // of Git and of the configuration stands.
    let file = metadata(&fixture, "objects/info/alternates");
    let appear = || {
        let (file, elsewhere) = (file.clone(), elsewhere.clone());
        move || std::fs::write(file, elsewhere).unwrap()
    };
    let mut store = held.0.clone();
    edit_at("status", false, appear());
    let result = run(&mut store, Request::Status, &root, &cancel);
    assert!(edited());
    assert_eq!(result, Err(REFUSED));
    assert_eq!(store.take_timing().programs, 0);
    std::fs::remove_file(&file).unwrap();
    // During a status's last run, a comparison's read of the object, a history page's first
    // read of objects and a write's first status.
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    let [status, compare, stage, _, history, ..] = &held.1;
    for (command, request) in [
        ("status", status),
        ("cat-file", compare),
        ("cat-file", history),
        ("status", stage),
    ] {
        let mut store = held.0.clone();
        edit_at(command, true, appear());
        let result = run(&mut store, request.clone(), &root, &cancel);
        assert!(edited(), "{request:?}");
        assert_eq!(result, Err(REFUSED), "{request:?}");
        std::fs::remove_file(&file).unwrap();
    }
    // After the write's last witness check.
    let before = entries(&metadata(&fixture, "objects"));
    let late = "objects\\info\\alternates";
    LATE_WRITES.with(|w| w.borrow_mut().push((late, elsewhere.clone())));
    let result = run(&mut held.0.clone(), stage.clone(), &root, &cancel);
    let reached = LATE_WRITES.with(|w| w.borrow().is_empty());
    assert!(reached, "{result:?}");
    assert_eq!(result, Err(REFUSED));
    std::fs::remove_file(&file).unwrap();
    let after = entries(&metadata(&fixture, "objects"));
    assert!(before.keys().eq(after.keys()), "no object was written");
    assert_eq!(
        std::fs::read(metadata(&fixture, "index")).unwrap(),
        index,
        "the index is the same"
    );
    // While the write runs: Git may have looked there, so its result is uncertain.
    edit_at("apply", true, appear());
    let result = run(&mut held.0.clone(), stage.clone(), &root, &cancel);
    assert!(edited());
    assert_eq!(result, Err(GitError::Uncertain.into()));
}

/// A hook, a filter and a file-system monitor the repository names, each with a marker file
/// of its own, never start, through every request in a packed repository whose attributes
/// ask for the filter; plain Git on the same repository starts all three.
#[test]
fn the_repository_configuration_runs_nothing() {
    let Some(fixture) = Fixture::new("runs-nothing") else {
        return;
    };
    fixture.repo_teste();
    pack(&fixture);
    let marker = |name: &str| paths::join(&fixture.base, &format!("ran-{name}.txt"));
    let script = |name: &str, end: &str| {
        let path = paths::join(&fixture.base, &format!("{name}.sh"));
        let text = format!("#!/bin/sh\necho ran >> '{}'\n{end}\n", unix(&marker(name)));
        std::fs::write(&path, text).unwrap();
        path
    };
    let monitor = script("monitor", "exit 1");
    let filter = script("filter", "exec cat");
    let hook = script("hook", "exit 0");
    let hooks = metadata(&fixture, "hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    for name in ["post-index-change", "pre-commit", "reference-transaction"] {
        std::fs::copy(&hook, paths::join(&hooks, name)).unwrap();
    }
    let included = paths::join(&fixture.base, "included.conf");
    let filters = format!("[filter \"x\"]\n\tclean = sh '{}'\n", unix(&filter));
    std::fs::write(&included, filters).unwrap();
    let config = metadata(&fixture, "config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "[core]\n\tfsmonitor = {}\n\thooksPath = {}\n[include]\n\tpath = {}\n",
        unix(&monitor),
        unix(&hooks),
        unix(&included)
    ));
    std::fs::write(&config, text).unwrap();
    std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
    std::fs::write(metadata(&fixture, "info/attributes"), "* filter=x diff=x\n").unwrap();
    fixture.write("src/.gitattributes", "* filter=x\n");
    let root = fixture.root();
    requests(&root);
    let mut store = GitStore::new();
    act(&mut store, &fixture, "src/main.ts", true, SHA1);
    act(&mut store, &fixture, "LEIA-ME.md", false, SHA1);
    act(&mut store, &fixture, "docs/notas.txt", true, SHA1);
    for name in ["monitor", "filter", "hook"] {
        assert!(!exists(&marker(name)).unwrap(), "{name} never started");
    }
    // The control: the same configuration runs outside the boundary.
    fixture.write("src/util.ts", "export const x = 2\n");
    plain(&fixture, &["add", "--", "src/util.ts"]);
    for name in ["monitor", "filter", "hook"] {
        assert!(exists(&marker(name)).unwrap(), "{name} is effective");
    }
}

/// A repository whose objects pass the 64 MiB the private copy may take is read and written
/// like any other: no byte of them is copied.
#[test]
fn a_repository_above_64_mib_gets_a_status() {
    let Some(fixture) = Fixture::new("large") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    // Contents kept without compression, in the history only.
    let mut names = Vec::new();
    for part in 0..5u8 {
        let name = format!("parte-{part}.bin");
        let bytes = vec![b'a' + part; METADATA / 4];
        std::fs::write(paths::join(&fixture.repo, &name), bytes).unwrap();
        names.push(name);
    }
    let quick = ["-c", "core.compression=0"];
    fixture.git(&[&quick[..], &["add", "--all"]].concat(), b"");
    fixture.git(&["commit", "--quiet", "--message=Partes"], b"");
    let removed: Vec<&str> = names.iter().map(String::as_str).collect();
    fixture.git(&[&["rm", "--quiet", "--"][..], &removed].concat(), b"");
    fixture.write("a.txt", "um\n");
    fixture.git(&["add", "--", "a.txt"], b"");
    fixture.git(&["commit", "--quiet", "--message=Texto"], b"");
    fixture.write("a.txt", "dois\n");
    let objects = entries(&metadata(&fixture, "objects"));
    let bytes: u64 = objects.values().map(|(size, _)| size).sum();
    assert!(bytes > METADATA as u64, "{bytes}");
    let root = fixture.root();
    let mut store = GitStore::new();
    let status = status_of(&mut store, &root);
    assert_eq!(rows(&status), [" M a.txt"]);
    assert!(store.take_timing().bytes < 4096);
    let compare = Request::Compare(change(&status, "a.txt").id);
    match run(&mut store, compare, &root, &AtomicBool::new(false)) {
        Ok(Reply::Comparison(c)) => assert_eq!((&*c.original, &*c.modified), ("um\n", "dois\n")),
        other => panic!("compare: {other:?}"),
    }
    assert!(matches!(history_of(&mut store, &root), Ok(Reply::Page(p)) if p.commits.len() == 2));
    act(&mut store, &fixture, "a.txt", true, SHA1);
    assert_eq!(rows(&status_of(&mut store, &root)), ["M  a.txt"]);
    assert_eq!(real_status(&fixture), ["M  a.txt"]);
}

/// Stage and Unstage work in a repository whose objects Git packed with every accelerator, in
/// either object format and ref storage; in each format once with a new and a deleted file
/// too, staged and unstaged. The real Git agrees with the status and finds every object sound.
#[test]
fn a_packed_repository_stages_and_unstages() {
    for format in ObjectFormat::ALL {
        for storage in [RefStorage::Files, RefStorage::Reftable] {
            let tag = format!("packed-{}-{}", format.value(), storage.value());
            let Some(fixture) = Fixture::new(&tag) else {
                return;
            };
            fixture.repo_teste_with(format, storage);
            pack(&fixture);
            std::fs::remove_file(join(&fixture.repo, "src/util.ts")).unwrap();
            // Git renews the time of a pack that already has the content it is given.
            let packs = || {
                let found = entries(&metadata(&fixture, "objects/pack"));
                let sizes = found.into_iter().map(|(path, (size, _))| (path, size));
                sizes.collect::<Vec<_>>()
            };
            let packed = packs();
            let root = fixture.root();
            let mut store = GitStore::new();
            let changed = [("src/main.ts", true), ("LEIA-ME.md", false)];
            let others = [("docs/notas.txt", true), ("src/util.ts", true)];
            let back = [("docs/notas.txt", false), ("src/util.ts", false)];
            let whole = (format == SHA1) == (storage == RefStorage::Files);
            let steps: &[&[(&str, bool)]] = if whole {
                &[&changed, &others, &back]
            } else {
                &[&changed[..1]]
            };
            // The Git programs of an action on a changed file, the write among them.
            let mut programs = [18, 19].into_iter();
            for step in steps {
                for (name, stage) in *step {
                    act(&mut store, &fixture, name, *stage, format);
                    let spent = store.take_timing().programs;
                    assert!(programs.next().is_none_or(|n| n == spent), "{spent}");
                }
                let shown = rows(&status_of(&mut store, &root));
                assert_eq!(shown, real_status(&fixture), "{tag}: {step:?}");
            }
            assert_eq!(packed, packs(), "{tag}");
            fixture.git(&["fsck", "--no-dangling"], b"");
        }
    }
}

/// Every read, and a Stage and an Unstage that stop at the last check before the write, leave
/// the object folder as it was: the same files and folders, sizes and times, in loose objects
/// and in a pack.
#[test]
fn the_object_folder_is_never_touched_before_the_write() {
    let Some(fixture) = Fixture::new("untouched") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let objects = metadata(&fixture, "objects");
    let config = metadata(&fixture, "config");
    let original = std::fs::read(&config).unwrap();
    let changed = [&original[..], b"# changed\n"].concat();
    for packed in [false, true] {
        if packed {
            pack(&fixture);
        }
        // Old times, so a refreshed one shows.
        let old = SystemTime::UNIX_EPOCH + PAST;
        for path in entries(&objects).keys() {
            if std::fs::metadata(path).unwrap().is_file() {
                writable(path);
                let file = std::fs::OpenOptions::new().write(true).open(path);
                file.unwrap().set_modified(old).unwrap();
            }
        }
        let before = entries(&objects);
        requests(&root);
        for stage in [true, false] {
            // A fresh status: the configuration put back has a new time.
            let mut store = GitStore::new();
            let status = status_of(&mut store, &root);
            let request = if stage {
                Request::Stage(change(&status, "src/main.ts").id)
            } else {
                Request::Unstage(change(&status, "LEIA-ME.md").id)
            };
            LATE_WRITES.with(|w| w.borrow_mut().push(("config", changed.clone())));
            let cancel = AtomicBool::new(false);
            let result = run(&mut store, request.clone(), &root, &cancel);
            assert!(LATE_WRITES.with(|w| w.borrow().is_empty()), "{request:?}");
            assert_eq!(result, Err(GitFailure::stale()), "{request:?}");
            std::fs::write(&config, &original).unwrap();
        }
        assert_eq!(before, entries(&objects), "packed: {packed}");
        // The control: a command that writes an object already there renews a file's time.
        fixture.git(&["hash-object", "-w", "--", "package.json"], b"");
        let after = entries(&objects);
        assert!(before.keys().eq(after.keys()) && before != after);
    }
}

/// A loose object that holds another object's content is not shown: Git prints it without a
/// word, and a comparison, a Stage from it and an Unstage back to it refuse, writing nothing.
/// So does a Stage of a file whose new content's name the repository already gives to another
/// content, which Git's write would take as it is, or to something Git cannot read, in a
/// loose object or in a pack.
#[test]
fn an_object_that_does_not_match_its_name_refuses() {
    for format in ObjectFormat::ALL {
        let Some(fixture) = Fixture::new(&format!("mismatch-{}", format.value())) else {
            return;
        };
        fixture.repo_teste_in(format);
        let root = fixture.root();
        let cancel = AtomicBool::new(false);
        let (store, [_, compare, stage, unstage, ..]) = requests(&root);
        let loose = |oid: Vec<u8>| {
            let oid = String::from_utf8(oid).unwrap().trim().to_owned();
            let path = metadata(&fixture, &format!("objects/{}/{}", &oid[..2], &oid[2..]));
            (oid, path)
        };
        let committed = |name: &str| loose(fixture.git(&["rev-parse", name], b""));
        let (_, other) = committed("HEAD:package.json");
        let other = std::fs::read(other).unwrap();
        let index = std::fs::read(metadata(&fixture, "index")).unwrap();
        for (name, requests) in [
            ("HEAD:src/main.ts", vec![compare, stage.clone()]),
            ("HEAD:LEIA-ME.md", vec![unstage]),
        ] {
            let (oid, path) = committed(name);
            let own = std::fs::read(&path).unwrap();
            replace(&path, &other);
            // The control: Git prints the other content.
            let shown = fixture.git(&["cat-file", "blob", &oid], b"");
            assert_eq!(shown, b"{ \"name\": \"repo-teste\" }\n");
            for request in requests {
                let result = run(&mut store.clone(), request.clone(), &root, &cancel);
                assert_eq!(result, Err(REFUSED), "{format:?} {request:?}");
            }
            std::fs::write(&path, own).unwrap();
        }
        let (oid, path) = loose(fixture.git(&["hash-object", "--", "src/main.ts"], b""));
        std::fs::create_dir_all(paths::parent(&path).unwrap()).unwrap();
        // The control, on a copy of the index: Git takes the planted object for the file's
        // content.
        std::fs::write(&path, &other).unwrap();
        let copy = paths::join(&fixture.base, "index");
        // A copy keeps the time Git compares the files' with.
        std::fs::copy(metadata(&fixture, "index"), &copy).unwrap();
        for args in [["add", "src/main.ts"], ["show", ":src/main.ts"]] {
            let output = plain_with(&fixture, &args, &[("GIT_INDEX_FILE", &copy)]);
            assert!(output.status.success(), "{output:?}");
            if args[0] == "show" {
                assert_eq!(output.stdout, b"{ \"name\": \"repo-teste\" }\n");
            }
        }
        for planted in [&other[..], b"nothing Git reads"] {
            replace(&path, planted);
            let result = run(&mut store.clone(), stage.clone(), &root, &cancel);
            assert_eq!(result, Err(REFUSED), "{format:?}");
        }
        // The same from a pack: the name is in its index and the content is damaged.
        std::fs::remove_file(&path).unwrap();
        fixture.git(&["hash-object", "-w", "--", "src/main.ts"], b"");
        let base = ".git/objects/pack/pack";
        let made = fixture.git(&["pack-objects", "--quiet", base], oid.as_bytes());
        let made = String::from_utf8(made).unwrap();
        writable(&path);
        std::fs::remove_file(&path).unwrap();
        let pack = metadata(&fixture, &format!("objects/pack/pack-{}.pack", made.trim()));
        let mut bytes = std::fs::read(&pack).unwrap();
        // The header of the pack and of its one object, and the digest at its end, stay.
        let end = bytes.len() - format.hex_len() / 2;
        bytes[13..end].fill(0xA5);
        replace(&pack, &bytes);
        let result = run(&mut store.clone(), stage.clone(), &root, &cancel);
        assert_eq!(result, Err(REFUSED), "{format:?}, in a pack");
        for path in entries(&metadata(&fixture, "objects/pack")).keys() {
            writable(path);
            std::fs::remove_file(path).unwrap();
        }
        assert_eq!(std::fs::read(metadata(&fixture, "index")).unwrap(), index);
        // The right content already there is taken.
        fixture.git(&["hash-object", "-w", "--", "src/main.ts"], b"");
        assert!(exists(&path).unwrap());
        let result = run(&mut store.clone(), stage.clone(), &root, &cancel);
        assert_eq!(result, Ok(Reply::Mutated));
    }
}

/// Git confirms the object format and the ref storage before it is told where the objects
/// are, for reads too: with a private configuration of the other format a status and a
/// history stop after that run. A confirmed configuration is asked about once, and a refused
/// one neither replaces it nor counts as confirmed.
#[test]
fn a_wrong_private_format_never_names_the_objects() {
    let Some(fixture) = Fixture::new("wrong-format") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let refused = GitFailure::with(GitError::Unsupported, GitReason::Configuration);
    let wrong = "core.repositoryformatversion\n1\0extensions.objectformat\nsha256\0";
    let wrong = RepositoryConfig::parse(wrong).unwrap().render();
    let mut store = GitStore::new();
    status_of(&mut store, &root);
    assert_eq!(store.take_timing().programs, 6);
    for request in [Request::Status, Request::Status, Request::History] {
        PRIVATE_CONFIG.with(|c| *c.borrow_mut() = Some(wrong.clone()));
        let cancel = AtomicBool::new(false);
        let result = run(&mut store, request.clone(), &root, &cancel);
        PRIVATE_CONFIG.with(|c| *c.borrow_mut() = None);
        assert_eq!(result, Err(refused), "{request:?}");
        let spent = store.take_timing();
        assert_eq!((spent.of(Phase::Objects), spent.programs), (0, 1));
    }
    drop(store.revoke());
    status_of(&mut store, &root);
    assert_eq!(store.take_timing().programs, 1);
}

/// A project whose path has characters that end or quote an entry of a path list, and one
/// deep enough for its object files to pass 260 characters, are read and written in place; a
/// file of the project past 260 characters is read and staged too.
#[test]
fn unusual_project_paths_read_in_place() {
    for (tag, format) in [("strange", SHA1), ("deep", SHA256)] {
        let Some(mut fixture) = Fixture::new(&format!("path-{tag}")) else {
            return;
        };
        let accents = String::from_iter(['\u{e7}', '\u{e3}']);
        fixture.repo = paths::join(&fixture.base, &format!("a;b, a{accents}o #1 'x' 100% (c)"));
        if tag == "deep" {
            // An object file is 80 characters below the project's folder.
            let missing = 200usize.saturating_sub(fixture.base.len() + 1);
            fixture.repo = paths::join(&fixture.base, &"p".repeat(missing.clamp(1, 200)));
            assert!(fixture.repo.len() + 80 > 260);
        }
        std::fs::create_dir(&fixture.repo).unwrap();
        fixture.repo_teste_in(format);
        let root = fixture.root();
        requests(&root);
        let mut store = GitStore::new();
        let long = format!("{}/a.txt", "n".repeat(100));
        fixture.write(&long, "um\n");
        for (name, stage) in [("src/main.ts", true), ("LEIA-ME.md", false), (&long, true)] {
            act(&mut store, &fixture, name, stage, format);
        }
        fixture.write(&long, "dois\n");
        let shown = rows(&status_of(&mut store, &root));
        assert!(shown.contains(&format!("AM {long}")), "{shown:?}");
        assert_eq!(shown, real_status(&fixture), "{tag}");
    }
}

/// The file the option of [`a_file_named_like_an_option_is_only_a_file`] names must not be in
/// the private folder, where Git runs, when the request comes to `command`.
fn no_stray_file_at(command: &'static str) {
    edit_at(command, true, || {
        let private = LAST_TEMPORARY.with(|t| t.borrow().clone()).unwrap();
        assert!(!exists(&join(&private, "x.txt")).unwrap(), "{private}");
    });
}

/// A file at the project's root whose name looks like an option of Git, one that would write a
/// file included, is compared, staged and unstaged like any other, new or already committed.
#[test]
fn a_file_named_like_an_option_is_only_a_file() {
    let Some(fixture) = Fixture::new("options") else {
        return;
    };
    fixture.repo_teste();
    let names = ["--output=x.txt", "--cached"];
    let root = fixture.root();
    let cancel = AtomicBool::new(false);
    let mut store = GitStore::new();
    let mut stage_and_unstage = |name: &str| {
        for stage in [true, false] {
            no_stray_file_at("apply");
            act(&mut store, &fixture, name, stage, SHA1);
            assert!(edited(), "{name}: the write ran");
            assert_eq!(rows(&status_of(&mut store, &root)), real_status(&fixture));
        }
    };
    for name in names {
        fixture.write(name, "um\n");
    }
    // Unstaging a new file removes its entry instead of taking `HEAD`'s.
    stage_and_unstage("--cached");
    for name in names {
        fixture.git(&["add", "--", name], b"");
    }
    fixture.git(&["commit", "--quiet", "--message=Nomes"], b"");
    for name in names {
        fixture.write(name, "dois\n");
        stage_and_unstage(name);
        let mut store = GitStore::new();
        let shown = change(&status_of(&mut store, &root), name).id;
        no_stray_file_at("cat-file");
        let compared = run(&mut store, Request::Compare(shown), &root, &cancel);
        assert!(compared.is_ok(), "{name}: {compared:?}");
        assert!(edited(), "{name}: the old content was read");
    }
    assert!(!exists(&join(&fixture.repo, "x.txt")).unwrap());
    // The control: as an option, the name writes that file in the folder Git runs in.
    let git = format!("--git-dir={}", join(&fixture.repo, ".git"));
    let args = [&git, "log", "-1", "-p", names[0]].map(str::to_owned);
    let home = Path::new(&fixture.home);
    let printed = git_process::run(
        &fixture.executable,
        &args,
        home,
        &|| false,
        FIXTURE_BOUNDS,
        Io::default(),
    );
    assert_eq!(printed, Ok(Vec::new()));
    assert!(exists(&join(&fixture.home, "x.txt")).unwrap());
}

/// A junction in the place of the object folder, of its `pack` or of its `info` refuses every
/// request before any program runs, wherever it leads; one in the place of a two-digit
/// folder, one with the name of an object or of something Git leaves there without reading it
/// here, and a link in the place of an object (where the machine lets a test make one) refuse
/// before Git is told where the objects are. A folder replaced while Git reads is caught by
/// the check around the run, or, one level down, by the whole check before the write.
#[test]
fn a_link_in_the_object_folder_is_refused() {
    let Some(fixture) = Fixture::new("links") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let cancel = AtomicBool::new(false);
    let held = requests(&root);
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    let objects = metadata(&fixture, "objects");
    let fan_out = entries(&objects)
        .keys()
        .find(|path| paths::basename(path).len() == 2)
        .cloned()
        .unwrap();
    let pack = paths::join(&objects, "pack");
    let info = paths::join(&objects, "info");
    std::fs::create_dir_all(&info).unwrap();
    for path in [&objects, &pack, &info] {
        redirect(path, &elsewhere);
        assert_all_refuse(&root, &held, path);
        restore(path, &elsewhere);
    }
    let refused_inside = |case: &str| {
        for request in &held.1 {
            let mut store = held.0.clone();
            let result = run(&mut store, request.clone(), &root, &cancel);
            assert_eq!(result, Err(REFUSED), "{case}: {request:?}");
            // A write asks for the version, the configuration and the private copy's formats
            // again; what the store knows of them stands for the others.
            let programs = if request.mutation().is_some() { 3 } else { 0 };
            assert_eq!(
                store.take_timing().programs,
                programs,
                "{case}: {request:?}"
            );
        }
    };
    redirect(&fan_out, &elsewhere);
    refused_inside(&fan_out);
    restore(&fan_out, &elsewhere);
    std::fs::create_dir(&elsewhere).unwrap();
    for link in [
        paths::join(&info, "commit-graphs"),
        paths::join(&pack, "multi-pack-index.d"),
        paths::join(&fan_out, &"0".repeat(38)),
    ] {
        junction(&link, &elsewhere);
        refused_inside(&link);
        std::fs::remove_dir(&link).unwrap();
    }
    std::fs::remove_dir(&elsewhere).unwrap();
    let object = entries(&fan_out).keys().next().cloned().unwrap();
    std::fs::rename(&object, &elsewhere).unwrap();
    if std::os::windows::fs::symlink_file(&elsewhere, &object).is_ok() {
        refused_inside("an object");
        std::fs::remove_file(&object).unwrap();
    }
    std::fs::rename(&elsewhere, &object).unwrap();
    status_of(&mut GitStore::new(), &root);
    // Each of the three replaced during the status: by a junction, then by another plain
    // folder.
    for folder in [&objects, &pack, &info] {
        for linked in [true, false] {
            let (path, away) = (folder.clone(), elsewhere.clone());
            edit_at("status", true, move || {
                std::fs::rename(&path, &away).unwrap();
                if linked {
                    junction(&path, &away);
                } else {
                    std::fs::create_dir(&path).unwrap();
                }
            });
            let result = run(&mut held.0.clone(), Request::Status, &root, &cancel);
            restore(folder, &elsewhere);
            assert!(edited());
            let expected = match linked {
                true => REFUSED,
                false => GitFailure::stale(),
            };
            assert_eq!(result, Err(expected), "{folder}, linked: {linked}");
        }
    }
    // A two-digit folder replaced during a write's preparation.
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    let (path, away) = (fan_out.clone(), elsewhere.clone());
    edit_at("status", true, move || redirect(&path, &away));
    let result = run(&mut held.0.clone(), held.1[2].clone(), &root, &cancel);
    assert!(edited());
    assert_eq!(result, Err(REFUSED));
    restore(&fan_out, &elsewhere);
    assert_eq!(std::fs::read(metadata(&fixture, "index")).unwrap(), index);
    status_of(&mut GitStore::new(), &root);
}

/// The check of the object folder takes nothing from the entry budget, stops when the
/// operation is cancelled or out of time, and admits what Git's own upkeep leaves there: one
/// pack with the files beside it, and the commit graph as a chain of files.
#[test]
fn the_check_has_no_limit_and_stops_on_request() {
    let Some(fixture) = Fixture::new("check") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let cancel = AtomicBool::new(false);
    let few = || Limits {
        nodes: 20,
        ..Limits::default()
    };
    assert!(entries(&metadata(&fixture, "objects")).len() > few().nodes);
    let status = run_with(&mut GitStore::new(), Request::Status, &root, &cancel, few());
    assert!(matches!(status, Ok(Reply::Status(_))), "{status:?}");
    let git = join(&fixture.repo, ".git");
    let check = |deadline: Instant| {
        let mut run = probe(&root, &cancel);
        run.deadline = deadline;
        run.check_objects(&git, SHA1).map(|_| ())
    };
    let later = Instant::now() + Duration::from_secs(60);
    assert_eq!(check(later), Ok(()));
    assert_eq!(check(Instant::now()), Err(GitError::Timeout.into()));
    cancel.store(true, Ordering::SeqCst);
    assert_eq!(check(later), Err(GitFailure::stale()));
    fixture.git(&["-c", "gc.writeCommitGraph=false", "gc", "--quiet"], b"");
    fixture.git(&["commit-graph", "write", "--reachable", "--split"], b"");
    let left = entries(&metadata(&fixture, "objects"));
    for part in [".pack", "commit-graph-chain"] {
        assert!(left.keys().any(|n| n.ends_with(part)), "{part}: {left:?}");
    }
    requests(&root);
}

/// A folder of the object folder is looked at itself before anything in it, and in the short
/// check of a save too: made a junction in its place by a program that keeps it open, the listing
/// still calls it a folder.
#[test]
fn a_folder_that_a_listing_tells_late_is_refused() {
    let Some(fixture) = Fixture::new("in-place-late") else {
        return;
    };
    fixture.repo_teste();
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let run = probe(&root, &cancel);
    let git = join(&fixture.repo, ".git");
    let folder = metadata(&fixture, "objects");
    let names = || std::fs::read_dir(&folder).unwrap().map(Result::unwrap);
    let empty = |n: u8| paths::join(&folder, &format!("{n:02x}"));
    let empty = (0..=u8::MAX).map(empty).find(|path| !exists(path).unwrap());
    let empty = empty.unwrap();
    std::fs::create_dir(&empty).unwrap();
    note();
    let objects = run.check_objects(&git, SHA1).unwrap();
    let whole = noted();
    note();
    assert_eq!(run.check_folders(&objects, SHA1), Ok(()));
    let short = noted();
    for name in names() {
        let path = paths::join(&folder, &name.file_name().to_string_lossy());
        let at = |asked: &[String], path: &str| asked.iter().position(|asked| asked == path);
        let (itself, listed) = (at(&whole, &path), at(&whole, &format!(r"{path}\")));
        assert!(itself.is_some() && itself < listed, "{path}: {whole:?}");
        assert!(at(&short, &path).is_some(), "{path}: {short:?}");
    }
    let beyond = paths::join(&fixture.base, "beyond");
    std::fs::create_dir(&beyond).unwrap();
    for whole in [true, false] {
        let held = in_place(&empty, &beyond);
        let of_empty =
            |entry: &std::fs::DirEntry| empty.ends_with(&*entry.file_name().to_string_lossy());
        let kind = names().find(of_empty).unwrap().file_type().unwrap();
        assert!(kind.is_dir(), "the control: the listing is late");
        note();
        let checked = if whole {
            run.check_objects(&git, SHA1).map(drop)
        } else {
            run.check_folders(&objects, SHA1)
        };
        assert_eq!(checked, Err(REFUSED), "{whole}");
        assert_eq!(below(&empty), Vec::<String>::new());
        drop(held);
        std::fs::remove_dir(&empty).unwrap();
        std::fs::create_dir(&empty).unwrap();
    }
}

/// The content a Stage stores is the one Git stores: line endings and the encoding of the
/// working tree are converted by the repository's attributes. One that passes the limit of a
/// text only once converted refuses.
#[test]
fn a_stage_converts_as_git_does() {
    let Some(fixture) = Fixture::new("converts") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    let wide = |text: &str| {
        let units = std::iter::once(0xFEFF).chain(text.encode_utf16());
        units.flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
    };
    let attributes = "* text=auto\nlargo.txt text working-tree-encoding=UTF-16\n";
    fixture.write(".gitattributes", attributes);
    let largo = join(&fixture.repo, "largo.txt");
    fixture.write("a.txt", "um\n");
    std::fs::write(&largo, wide("um\n")).unwrap();
    fixture.git(&["add", "--all"], b"");
    fixture.git(&["commit", "--quiet", "--message=Textos"], b"");
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    fixture.write("a.txt", "um\r\ndois\r\n");
    std::fs::write(&largo, wide("um\r\ndois\r\n")).unwrap();
    let mut store = GitStore::new();
    for name in ["a.txt", "largo.txt"] {
        act(&mut store, &fixture, name, true, SHA1);
        let stored = plain(&fixture, &["cat-file", "blob", &format!(":{name}")]);
        assert_eq!(stored, "um\ndois\n", "{name}");
    }
    let staged = plain(&fixture, &["ls-files", "--stage"]);
    std::fs::write(metadata(&fixture, "index"), index).unwrap();
    plain(&fixture, &["add", "--", "a.txt", "largo.txt"]);
    assert_eq!(plain(&fixture, &["ls-files", "--stage"]), staged);
    // Two bytes a character in the file, within the limit, and three in the object, past it.
    let long = wide(&String::from_iter(vec!['\u{6f22}'; TEXT / 2 - 1]));
    assert!(long.len() <= TEXT);
    std::fs::write(&largo, long).unwrap();
    let root = fixture.root();
    let status = status_of(&mut store, &root);
    let stage = Request::Stage(change(&status, "largo.txt").id);
    let result = run(&mut store, stage, &root, &AtomicBool::new(false));
    assert!(
        matches!(result, Err(e) if e.kind == GitError::Limit),
        "{result:?}"
    );
    assert_eq!(plain(&fixture, &["ls-files", "--stage"]), staged);
}

/// Metadata that would send Git to another repository, or give a commit other parents,
/// refuses: `info/grafts`, the folder of the replacements, `commondir`, `gitdir`, a junction in
/// the place of `refs`, of `refs/heads` or of `info`, a `HEAD` or an index that another name
/// shares (a hard link), a `.git` that is a file or a junction, a linked worktree, and the
/// extension that reads `config.worktree`. That file alone is not read.
#[test]
fn redirecting_metadata_is_refused() {
    let Some(mut fixture) = Fixture::new("redirect") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let cancel = AtomicBool::new(false);
    let status =
        |root: &Root| run(&mut GitStore::new(), Request::Status, root, &cancel).map(|_| ());
    let refused = |reason| Err(GitFailure::with(GitError::Unsupported, reason));
    std::fs::create_dir_all(metadata(&fixture, "info")).unwrap();
    let commits = lines(&plain(&fixture, &["log", "--format=%H"]));
    let count = |fixture: &Fixture| lines(&plain(fixture, &["log", "--format=%H"])).len();
    let common = |fixture: &Fixture| plain(fixture, &["rev-parse", "--git-common-dir"]);
    let own = common(&fixture);
    let other = paths::join(&fixture.base, "other");
    fixture.git(&["init", "--quiet", "--bare", &other], b"");
    for (name, text, reason) in [
        // `HEAD` with its parent's parent as the only parent.
        (
            "info/grafts",
            format!("{} {}\n", commits[0], commits[2]),
            GitReason::Metadata,
        ),
        (
            "commondir",
            format!("{}\n", unix(&other)),
            GitReason::Layout,
        ),
        // Only a linked worktree's folder has one.
        ("gitdir", "../elsewhere\n".to_owned(), GitReason::Layout),
    ] {
        let path = metadata(&fixture, name);
        std::fs::write(&path, text).unwrap();
        assert_eq!(status(&root), refused(reason), "{name}");
        match name {
            "info/grafts" => assert_eq!(count(&fixture), 2, "the control"),
            "commondir" => assert_ne!(common(&fixture), own, "the control"),
            _ => {}
        }
        std::fs::remove_file(&path).unwrap();
    }
    assert_eq!((count(&fixture), common(&fixture)), (3, own));
    let elsewhere = paths::join(&fixture.base, "elsewhere");
    for name in ["refs", "refs/heads", "info"] {
        let path = metadata(&fixture, name);
        redirect(&path, &elsewhere);
        assert_eq!(status(&root), refused(GitReason::Metadata), "{name}");
        restore(&path, &elsewhere);
    }
    for name in ["HEAD", "index"] {
        std::fs::hard_link(metadata(&fixture, name), &elsewhere).unwrap();
        assert_eq!(status(&root), refused(GitReason::Metadata), "{name}");
        std::fs::remove_file(&elsewhere).unwrap();
    }
    assert_eq!(status(&root), Ok(()));
    let replacements = metadata(&fixture, "refs/replace");
    std::fs::create_dir(&replacements).unwrap();
    assert_eq!(status(&root), refused(GitReason::Metadata), "refs/replace");
    std::fs::remove_dir(&replacements).unwrap();
    // `config.worktree` counts only with its extension, which refuses.
    let own = metadata(&fixture, "config.worktree");
    std::fs::write(&own, "[core]\n\tworktree = C:/elsewhere\n").unwrap();
    assert_eq!(status(&root), Ok(()), "config.worktree");
    let config = metadata(&fixture, "config");
    let original = std::fs::read_to_string(&config).unwrap();
    let extended = original.replace("formatversion = 0", "formatversion = 1");
    let extended = format!("{extended}[extensions]\n\tworktreeConfig = true\n");
    std::fs::write(&config, extended).unwrap();
    assert_eq!(status(&root), refused(GitReason::Configuration));
    std::fs::write(&config, &original).unwrap();
    std::fs::remove_file(&own).unwrap();
    // A linked worktree of this repository: its `.git` is a file.
    let main = fixture.repo.clone();
    let linked = paths::join(&fixture.base, "worktree");
    let add = ["worktree", "add", "--quiet", "--detach", &linked];
    fixture.git(&add, b"");
    fixture.repo = linked;
    assert_eq!(status(&fixture.root()), refused(GitReason::Layout));
    fixture.repo = main;
    // The repository's own `.git` moved away, with a file or a junction in its place.
    let git = paths::join(&fixture.repo, ".git");
    std::fs::rename(&git, &elsewhere).unwrap();
    std::fs::write(&git, format!("gitdir: {}\n", unix(&elsewhere))).unwrap();
    assert_eq!(status(&root), refused(GitReason::Layout), "a file");
    std::fs::remove_file(&git).unwrap();
    junction(&git, &elsewhere);
    assert_eq!(status(&root), refused(GitReason::Layout), "a junction");
    restore(&git, &elsewhere);
    assert_eq!(status(&root), Ok(()));
}

/// A replacement kept where no folder shows it, in `packed-refs` or in `reftable`, changes
/// nothing: the history is the real one, where plain Git shows the replacement.
#[test]
fn a_replacement_without_its_folder_changes_nothing() {
    for storage in [RefStorage::Files, RefStorage::Reftable] {
        let Some(fixture) = Fixture::new(&format!("replace-{}", storage.value())) else {
            return;
        };
        fixture.repo_teste_with(SHA1, storage);
        let real = lines(&plain(&fixture, &["log", "--format=%s"]));
        assert_eq!(real.len(), 3);
        fixture.git(&["replace", "HEAD", "HEAD~2"], b"");
        fixture.git(&["pack-refs", "--all"], b"");
        let folder = metadata(&fixture, "refs/replace");
        if exists(&folder).unwrap() {
            std::fs::remove_dir(&folder).unwrap();
        }
        let shown = lines(&plain(&fixture, &["log", "--format=%s"]));
        assert_eq!(shown, real[2..], "{storage:?}: the control");
        let root = fixture.root();
        let mut store = GitStore::new();
        assert_eq!(subjects(&mut store, &root), real, "{storage:?}");
        assert_eq!(
            rows(&status_of(&mut store, &root)),
            sorted(&["?? docs/notas.txt", " M src/main.ts", "M  LEIA-ME.md"])
        );
    }
}

/// What an index can say about itself steers nothing: the monitor's claim that nothing
/// changed is not believed (plain Git believes it), an entry marked to be skipped is shown as
/// Git shows it with no write offered, and a split index refuses.
#[test]
fn index_features_steer_nothing() {
    let Some(fixture) = Fixture::new("index-features") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    let shown = |store: &mut GitStore| rows(&status_of(store, &root));
    let index = metadata(&fixture, "index");
    let config = metadata(&fixture, "config");
    let original = std::fs::read(&index).unwrap();
    let configured = std::fs::read_to_string(&config).unwrap();
    // The monitor answers that nothing changed since its token.
    let monitor = paths::join(&fixture.base, "monitor.sh");
    std::fs::write(&monitor, "#!/bin/sh\nprintf 'token\\0'\n").unwrap();
    let monitored = format!(
        "{configured}[core]\n\tfsmonitor = {}\n\tfsmonitorHookVersion = 2\n",
        unix(&monitor)
    );
    std::fs::write(&config, monitored).unwrap();
    plain(&fixture, &["update-index", "--fsmonitor"]);
    plain(&fixture, &["status", "--porcelain=v1"]);
    plain(
        &fixture,
        &["update-index", "--fsmonitor-valid", "package.json"],
    );
    fixture.write("package.json", "{ \"name\": \"outro\" }\n");
    let control = plain(&fixture, &["status", "--porcelain=v1"]);
    assert!(!control.contains("package.json"), "the control: {control}");
    assert!(shown(&mut store).contains(&" M package.json".to_owned()));
    std::fs::write(&config, &configured).unwrap();
    std::fs::write(&index, &original).unwrap();
    fixture.write("package.json", "{ \"name\": \"repo-teste\" }\n");
    // An entry marked to be skipped: a change under it is not shown, and nothing is written.
    plain(
        &fixture,
        &["update-index", "--skip-worktree", "src/util.ts"],
    );
    fixture.write("src/util.ts", "export const x = 9\n");
    let status = status_of(&mut store, &root);
    assert_eq!(rows(&status), real_status(&fixture));
    assert!(!rows(&status).iter().any(|r| r.ends_with("util.ts")));
    assert!(
        status
            .changes
            .iter()
            .all(|c| !c.stage && !c.unstage && c.action_reason.is_some())
    );
    fixture.write("src/util.ts", "export const x = 1\n");
    std::fs::write(&index, &original).unwrap();
    // A split index keeps its entries in a file the private copy never takes.
    plain(&fixture, &["update-index", "--split-index"]);
    assert_eq!(
        run(&mut store, Request::Status, &root, &AtomicBool::new(false)),
        Err(GitFailure::with(GitError::Unsupported, GitReason::Index))
    );
    std::fs::write(&index, &original).unwrap();
    assert_eq!(shown(&mut store), real_status(&fixture));
}

/// A cache of untracked files in the index that no longer tells the truth hides a new file
/// from plain Git and not from a status.
#[test]
fn a_stale_untracked_cache_hides_nothing() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let Some(fixture) = Fixture::new("untracked-cache") else {
        return;
    };
    fixture.repo_teste();
    let folder = join(&fixture.repo, "docs");
    let set = |time: SystemTime| {
        // A folder opens for its times only with backup semantics.
        let opened = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(0x0200_0000)
            .open(&folder);
        opened.unwrap().set_modified(time).unwrap();
    };
    let old = SystemTime::UNIX_EPOCH + PAST;
    set(old);
    fixture.git(&["config", "core.untrackedCache", "true"], b"");
    // The cache serves a status that asks for the same files it was made for.
    fixture.git(&["config", "status.showUntrackedFiles", "all"], b"");
    plain(&fixture, &["update-index", "--force-untracked-cache"]);
    let args = ["status", "--porcelain=v1", "--untracked-files=all"];
    let control = |fixture: &Fixture| plain(fixture, &args);
    assert!(control(&fixture).contains("docs/notas.txt"));
    control(&fixture);
    fixture.write("docs/oculto.txt", "novo\n");
    set(old);
    assert!(!control(&fixture).contains("oculto"), "the control");
    let shown = rows(&status_of(&mut GitStore::new(), &fixture.root()));
    assert!(
        shown.contains(&"?? docs/oculto.txt".to_owned()),
        "{shown:?}"
    );
}

fn number(bytes: &[u8]) -> usize {
    bytes.iter().fold(0, |n, b| (n << 8) | usize::from(*b))
}

/// Where the chunk `name` of a commit graph or multi-pack index starts: the table of chunks
/// is at `table`, a name of 4 bytes and an offset of 8 for each.
fn chunk(bytes: &[u8], table: usize, name: &[u8]) -> usize {
    let row = (0..usize::from(bytes[6]))
        .map(|i| &bytes[table + i * 12..table + 12 + i * 12])
        .find(|row| &row[..4] == name);
    number(&row.unwrap()[4..])
}

/// The place of the object `revision` in the sorted list of names at `names`.
fn place(fixture: &Fixture, bytes: &[u8], names: usize, revision: &str) -> usize {
    let oid = String::from_utf8(fixture.git(&["rev-parse", revision], b"")).unwrap();
    let (oid, digest) = (oid.trim(), oid.trim().len() / 2);
    let mut listed = bytes[names..].chunks_exact(digest);
    listed.position(|name| hex(name) == oid).unwrap()
}

/// The commit graph with the first parent of `HEAD` replaced by its parent's parent.
fn forge_graph(fixture: &Fixture, format: ObjectFormat) {
    let path = metadata(fixture, "objects/info/commit-graph");
    let mut bytes = std::fs::read(&path).unwrap();
    let (names, data) = (chunk(&bytes, 8, b"OIDL"), chunk(&bytes, 8, b"CDAT"));
    let tip = place(fixture, &bytes, names, "HEAD");
    let skipped = place(fixture, &bytes, names, "HEAD~2");
    // A commit's row: its tree's name, two parents of 4 bytes, and its date.
    let digest = format.hex_len() / 2;
    let parent = data + tip * (digest + 16) + digest;
    bytes[parent..parent + 4].copy_from_slice(&(skipped as u32).to_be_bytes());
    replace(&path, &bytes);
}

/// The multi-pack index with the place in the pack of `revision` replaced by `other`'s.
fn forge_places(fixture: &Fixture, revision: &str, other: &str) {
    let path = metadata(fixture, "objects/pack/multi-pack-index");
    let mut bytes = std::fs::read(&path).unwrap();
    let (names, places) = (chunk(&bytes, 12, b"OIDL"), chunk(&bytes, 12, b"OOFF"));
    // An object's row: its pack's number and its offset there.
    let row = |revision| places + 8 * place(fixture, &bytes, names, revision);
    let (to, from) = (row(revision), row(other));
    bytes.copy_within(from..from + 8, to);
    replace(&path, &bytes);
}

/// The files Git makes from the objects to read them faster are not read: a forged commit
/// graph hides a commit from plain Git and not from the history, a forged multi-pack index
/// gives it one file's content for another's and not a comparison, and a damaged graph,
/// multi-pack index, reverse index and bitmap change no read and no write.
#[test]
fn accelerator_files_are_not_read() {
    for format in ObjectFormat::ALL {
        let Some(fixture) = Fixture::new(&format!("accelerators-{}", format.value())) else {
            return;
        };
        fixture.repo_teste_in(format);
        let log = ["log", "--first-parent", "--format=%s"];
        let real = lines(&plain(&fixture, &log));
        assert_eq!(real.len(), 3);
        pack(&fixture);
        let root = fixture.root();
        let mut store = GitStore::new();
        forge_graph(&fixture, format);
        let shown = lines(&plain(&fixture, &log));
        assert_eq!(shown, [&*real[0], &*real[2]], "the control");
        assert_eq!(subjects(&mut store, &root), real);
        forge_places(&fixture, "HEAD:src/main.ts", "HEAD:package.json");
        let shown = plain(&fixture, &["cat-file", "blob", "HEAD:src/main.ts"]);
        assert_eq!(shown, "{ \"name\": \"repo-teste\" }\n", "the control");
        // Each comparison is checked against the object's name.
        requests(&root);
        let mut damaged = 0;
        for path in entries(&metadata(&fixture, "objects")).keys() {
            let name = paths::basename(path);
            if name.ends_with(".rev")
                || name.ends_with(".bitmap")
                || name == "multi-pack-index"
                || name == "commit-graph"
            {
                let bytes = std::fs::read(path).unwrap();
                replace(path, &vec![0xA5; bytes.len()]);
                damaged += 1;
            }
        }
        assert_eq!(damaged, 4);
        assert_eq!(subjects(&mut store, &root), real);
        requests(&root);
        act(&mut store, &fixture, "src/main.ts", true, format);
        act(&mut store, &fixture, "LEIA-ME.md", false, format);
        assert_eq!(
            rows(&status_of(&mut store, &root)),
            sorted(&["?? docs/notas.txt", " M LEIA-ME.md", "M  src/main.ts"])
        );
    }
}

/// A clone made from a folder of the same disk shares its object files with it (hard links):
/// it is read and written like any other, and the shared files keep their content.
#[test]
fn a_local_clone_reads() {
    let Some(mut fixture) = Fixture::new("clone") else {
        return;
    };
    fixture.repo_teste();
    let source = metadata(&fixture, "objects");
    let clone = paths::join(&fixture.base, "clone");
    plain(&fixture, &["clone", "--quiet", "--local", ".", &clone]);
    fixture.repo = clone;
    let contents = || {
        let files = entries(&source).into_keys();
        let read = files.map(|path| (std::fs::read(&path).ok(), path));
        read.collect::<Vec<_>>()
    };
    let before = contents();
    let shared = entries(&metadata(&fixture, "objects"))
        .keys()
        .filter(|path| geppio_platform::file_identity(path).is_some_and(|i| i.links == 2))
        .count();
    assert!(shared > 0, "the control");
    fixture.write("LEIA-ME.md", "# Clone\n");
    let mut store = GitStore::new();
    let root = fixture.root();
    let committed = plain(&fixture, &["show", "HEAD:LEIA-ME.md"]);
    let status = status_of(&mut store, &root);
    assert_eq!(rows(&status), [" M LEIA-ME.md"]);
    let compare = Request::Compare(change(&status, "LEIA-ME.md").id);
    assert!(matches!(
        run(&mut store, compare, &root, &AtomicBool::new(false)),
        Ok(Reply::Comparison(c)) if c.original == committed
    ));
    assert!(matches!(history_of(&mut store, &root), Ok(Reply::Page(p)) if p.commits.len() == 3));
    act(&mut store, &fixture, "LEIA-ME.md", true, SHA1);
    act(&mut store, &fixture, "LEIA-ME.md", false, SHA1);
    assert_eq!(rows(&status_of(&mut store, &root)), real_status(&fixture));
    assert!(before == contents(), "the shared objects changed");
}
