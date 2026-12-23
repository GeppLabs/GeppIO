//! Projects with more changes than the panel lists, or than a snapshot holds
//! ([`super::whole`]), on real repositories: what is counted, which files are read, what a save
//! asks for then, and that a write never starts from an answer that is not whole.
#![cfg(windows)]

use super::tests::{FIXTURE_BOUNDS, Fixture, rows, snapshot_of, status_of};
use super::tests_in_place::{change, metadata};
use super::tests_scoped::{ask, has, programs};
use super::*;
use geppio_core::git::config::RefStorage;
use geppio_core::git::limits::{CHANGES, LISTED};

/// A repository of `files` files, `f00000.txt` on, none of them on disk: as many deleted
/// files, which cost no file to make.
fn deleted(tag: &str, files: usize) -> Option<Fixture> {
    let fixture = Fixture::new(tag)?;
    fixture.init(ObjectFormat::Sha1, RefStorage::Files);
    let blob = blob(&fixture, "igual\n");
    let row = |n: usize| format!("100644 {blob}\tf{n:05}.txt\n");
    let entries: String = (0..files).map(row).collect();
    fixture.git(&["update-index", "--index-info"], entries.as_bytes());
    fixture.git(&["commit", "--quiet", "--message=Muitos"], b"");
    Some(fixture)
}

/// The name of the object of `text`, put in the repository.
fn blob(fixture: &Fixture, text: &str) -> String {
    let made = fixture.git(&["hash-object", "-w", "--stdin"], text.as_bytes());
    String::from_utf8(made).unwrap().trim_end().to_owned()
}

/// The answer about `file` alone, as the store shares it.
fn shared(store: &mut GitStore, root: &Root, file: &str) -> Arc<GitSnapshot> {
    match ask(store, root, &[file]) {
        Reply::Status(status) => status,
        other => panic!("{file}: {other:?}"),
    }
}

/// More changes than the list holds get a status that counts them all. Only the files of the
/// listed ones are read, so only those have an action, and Stage takes no other.
#[test]
fn the_changes_past_the_list_are_counted_and_not_read() {
    for files in [LISTED, LISTED + 1] {
        let Some(fixture) = deleted(&format!("many-{files}"), files) else {
            return;
        };
        let root = fixture.root();
        let mut store = GitStore::new();
        let status = status_of(&mut store, &root);
        assert_eq!((status.changes.len(), status.more), (files, false));
        let decided = |c: &&GitChange| c.stage && c.decided();
        assert_eq!(status.changes.iter().filter(decided).count(), LISTED);
        assert_eq!(store.authority.as_ref().unwrap().files.len(), LISTED);
        let last = status.changes.last().unwrap();
        assert_eq!(last.decided(), files == LISTED, "{last:?}");
        let index = std::fs::read(metadata(&fixture, "index")).unwrap();
        let cancel = AtomicBool::new(false);
        let staged = run(&mut store, Request::Stage(last.id), &root, &cancel);
        let refused = Err(GitFailure::stale());
        assert_eq!(
            staged,
            if last.stage {
                Ok(Reply::Mutated)
            } else {
                refused
            }
        );
        let same = std::fs::read(metadata(&fixture, "index")).unwrap() == index;
        assert_eq!(same, !last.stage);
    }
}

/// An output past its bound gives the changes that came before it and says that there are
/// more. A save then asks about the whole project, as nobody knows what the rest was, and
/// Stage refuses as a limit. With the output whole, both are answered.
#[test]
fn a_save_after_a_cut_answer_asks_for_everything() {
    const FILES: usize = LISTED + 200;
    let Some(fixture) = deleted("many-cut", FILES) else {
        return;
    };
    let root = fixture.root();
    // Each row here takes 124 bytes of the output.
    let short = Limits {
        output: 124 * (LISTED + 100),
        ..Limits::default()
    };
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    let all = rows(&status_of(&mut GitStore::new(), &root));
    for cut in [true, false] {
        let limits = if cut { short } else { Limits::default() };
        let mut store = GitStore::new();
        let status = snapshot_of(&mut store, &root, limits).status().clone();
        assert_eq!(status.more, cut);
        let shown = rows(&status);
        assert!(shown.len() > LISTED && all.starts_with(&shown), "{shown:?}");
        assert_eq!(shown.len() < all.len(), cut);
        fixture.write("f00000.txt", "outro\n");
        let answer = ask(&mut store, &root, &["f00000.txt"]);
        let answered = matches!(answer, Reply::Status(_));
        assert_eq!((answered, programs(&mut store)), (!cut, u32::from(!cut)));
        std::fs::remove_file(join(&fixture.repo, "f00000.txt")).unwrap();
        let status = snapshot_of(&mut store, &root, limits).status().clone();
        let stage = Request::Stage(change(&status, "f00001.txt").id);
        let cancel = AtomicBool::new(false);
        let staged = run_with(&mut store, stage, &root, &cancel, limits);
        let expected = if cut {
            Err(GitError::Limit)
        } else {
            Ok(Reply::Mutated)
        };
        assert_eq!(staged.map_err(|e| e.kind), expected);
        let same = std::fs::read(metadata(&fixture, "index")).unwrap() == index;
        assert_eq!(same, cut);
    }
}

/// While the same files are listed, a save is answered by the saved file alone. One that
/// brings another file into the list asks about everything: that file was never read, and
/// nobody looked at the way to it now. A saved file past the list is not read either.
#[test]
fn a_file_that_comes_into_the_list_asks_for_everything() {
    let Some(fixture) = deleted("many-list", LISTED + 1) else {
        return;
    };
    let root = fixture.root();
    let mut store = GitStore::new();
    let last = format!("f{LISTED:05}.txt");
    let status = status_of(&mut store, &root);
    assert!(!change(&status, &last).decided());
    fixture.write(&last, "outro\n");
    let shown = shared(&mut store, &root, &last);
    let row = change(shown.status(), &last);
    assert_eq!((row.working, row.decided()), ('M', false));
    assert!(
        !store
            .authority
            .as_ref()
            .unwrap()
            .files
            .contains_key(&row.id)
    );
    fixture.write("f00000.txt", "outro\n");
    let shown = shared(&mut store, &root, "f00000.txt");
    assert!(has(shown.status(), " M f00000.txt"));
    // As the commit has it, the file is no change and leaves its place to the last one.
    fixture.write("f00000.txt", "igual\n");
    let answer = ask(&mut store, &root, &["f00000.txt"]);
    assert_eq!(answer, Reply::Everything);
    let status = status_of(&mut store, &root);
    assert_eq!(status.changes.len(), LISTED);
    assert!(change(&status, &last).stage);
}

/// An answer that says what the last one said is the same snapshot, by its address: whoever
/// shows it has nothing to make again. One that says another thing is not.
#[test]
fn an_answer_that_changes_nothing_is_the_same_snapshot() {
    let Some(fixture) = Fixture::new("many-same") else {
        return;
    };
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    let first = snapshot_of(&mut store, &root, Limits::default());
    fixture.write("src/main.ts", "um\n");
    let same = shared(&mut store, &root, "src/main.ts");
    assert!(Arc::ptr_eq(&first, &same));
    fixture.write("package.json", "{}\n");
    let other = shared(&mut store, &root, "package.json");
    assert!(!Arc::ptr_eq(&first, &other));
    let (_, held) = store.status.as_ref().unwrap();
    assert!(Arc::ptr_eq(held, &other), "the store shares its own");
}

/// Stage finds the rename its file is part of, however many changes Git prints before it: past
/// the ones that are shown it still refuses, as it does for a rename in the list. Both names
/// have the same content here.
#[test]
fn a_rename_past_the_shown_changes_still_refuses_stage() {
    let Some(fixture) = deleted("many-rename", CHANGES) else {
        return;
    };
    let moved = blob(&fixture, "movido\n");
    let entry = format!("100644 {moved}\ta.txt\n");
    fixture.git(&["update-index", "--index-info"], entry.as_bytes());
    fixture.git(&["commit", "--quiet", "--message=Movido"], b"");
    let entry = format!("100644 {moved}\tz.txt\n");
    fixture.git(&["update-index", "--index-info"], entry.as_bytes());
    fixture.write("z.txt", "movido\n");
    let root = fixture.root();
    let cancel = AtomicBool::new(false);
    let mut store = GitStore::new();
    let status = status_of(&mut store, &root);
    assert_eq!((status.changes.len(), status.more), (CHANGES, true));
    assert!(!has(&status, "A  z.txt"), "past the ones that are shown");
    // A save after it asks about everything: nobody knows here what was left out.
    store.take_timing();
    let mut later = store.clone();
    assert_eq!(ask(&mut later, &root, &["z.txt"]), Reply::Everything);
    assert_eq!(programs(&mut later), 0);
    let row = change(&status, "a.txt");
    assert!(row.stage, "{row:?}");
    let index = std::fs::read(metadata(&fixture, "index")).unwrap();
    let staged = run(&mut store.clone(), Request::Stage(row.id), &root, &cancel);
    assert_eq!(staged.map_err(|e| e.kind), Err(GitError::Unsupported));
    assert_eq!(std::fs::read(metadata(&fixture, "index")).unwrap(), index);
    // The control: another deleted file, which no added one has the content of.
    let row = change(&status, "f00000.txt");
    let staged = run(&mut store, Request::Stage(row.id), &root, &cancel);
    assert_eq!(staged, Ok(Reply::Mutated));
}

/// The bound of a write's question is its own: after an answer that was cut among the new
/// files, a tracked file is staged, as its question has none of them, and a new one is not.
/// Where not even one change came whole, there is no snapshot: it would read as a project
/// without changes.
#[test]
fn a_write_is_refused_by_the_bound_of_its_own_question() {
    let Some(fixture) = Fixture::new("many-new") else {
        return;
    };
    fixture.repo_teste();
    let folder = join(&fixture.repo, "novos");
    std::fs::create_dir(folder).unwrap();
    for n in 0..200 {
        fixture.write(&format!("novos/f{n:03}.txt"), "novo\n");
    }
    let root = fixture.root();
    let of = |output: usize| Limits {
        output,
        ..Limits::default()
    };
    let index = || std::fs::read(metadata(&fixture, "index")).unwrap();
    let before = index();
    let cancel = AtomicBool::new(false);
    let none = run_with(
        &mut GitStore::new(),
        Request::Status,
        &root,
        &cancel,
        of(100),
    );
    assert_eq!(none, Err(GitFailure::limit()));
    // The rows of the tracked files take less than half of this.
    let limits = of(2_000);
    let mut store = GitStore::new();
    let status = snapshot_of(&mut store, &root, limits).status().clone();
    assert!(status.more);
    let stage = |name: &str| {
        let request = Request::Stage(change(&status, name).id);
        run_with(&mut store.clone(), request, &root, &cancel, limits)
    };
    assert_eq!(stage("novos/f000.txt"), Err(GitFailure::limit()));
    assert!(index() == before, "nothing was written");
    assert_eq!(stage("src/main.ts"), Ok(Reply::Mutated));
    assert!(index() != before);
}

/// A command asked for the first part of its output runs to its end: how it ended still
/// decides, and the part is what came before the bound. Not asked, the same output is a limit.
#[test]
fn the_first_part_of_an_output_is_a_run_that_ended() {
    let Some(fixture) = Fixture::new("many-part") else {
        return;
    };
    fixture.repo_teste();
    let line = fixture.git(&["rev-parse", "HEAD"], b"");
    let git = format!("--git-dir={}", join(&fixture.repo, ".git"));
    let objects = metadata(&fixture, "objects");
    let command = |name: &str, last: &str| {
        let mut args = vec![git.clone(), name.to_owned()];
        args.extend((0..99).map(|_| "HEAD".to_owned()));
        args.push(last.to_owned());
        args
    };
    let bounds = |output: usize| Bounds {
        output,
        ..FIXTURE_BOUNDS
    };
    let (executable, home) = (&fixture.executable, Path::new(&fixture.home));
    let part = |args: &[String], output: usize| {
        git_process::first_part(executable, args, home, &|| false, bounds(output), &objects)
    };
    let (args, all) = (command("rev-parse", "HEAD"), line.repeat(100));
    assert_eq!(part(&args, all.len()), Ok((all.clone(), false)));
    assert_eq!(part(&args, 1_000), Ok((all[..1_000].to_vec(), true)));
    let io = Io {
        reads: Some(&objects),
        ..Io::default()
    };
    let whole = git_process::run(executable, &args, home, &|| false, bounds(1_000), io);
    assert_eq!(whole, Err(GitFailure::limit()));
    // It had printed more than the bound when it failed; and a command that writes is refused.
    let failed = part(&command("rev-parse", "nenhum-commit"), 1_000);
    assert_eq!(failed, Err(GitError::Unavailable.into()));
    let writes = part(&command("update-ref", "HEAD"), 1_000);
    assert_eq!(writes, Err(GitError::Invalid.into()));
}
