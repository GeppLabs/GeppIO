//! What Git is not asked again ([`super::known`]): each thing that decides an answer makes it
//! asked again once it is another one, and nothing else does.
#![cfg(windows)]

use geppio_core::git::config::{RefStorage, RepositoryConfig};
use geppio_core::git::left_out::{Answer, LeftOut};

use super::tests::{Fixture, probe, status_of};
use super::tests_in_place::{change, metadata, plain};
use super::tests_scoped::{programs, said, whole};
use super::*;

const SHA1: ObjectFormat = ObjectFormat::Sha1;
/// The programs of a status that only asks about the files: Git's status.
const FILES: u32 = 1;

/// The files of a program, each with what tells it from others.
type Files = Vec<(String, Stamp)>;

/// The programs that a status of `root` starts, which says what one from the start does.
fn spent(store: &mut GitStore, root: &Root) -> u32 {
    let status = status_of(store, root);
    assert_eq!(said(status), whole(root));
    programs(store)
}

/// A project of the fixture, its folder, and a store that asked Git all that it keeps.
fn asked_once(tag: &str) -> Option<(Fixture, Root, GitStore)> {
    let fixture = Fixture::new(tag)?;
    fixture.repo_teste();
    let root = fixture.root();
    let mut store = GitStore::new();
    // The version, the configuration, the formats, and the branch and the commit of `HEAD`.
    assert_eq!(spent(&mut store, &root), FILES + 5);
    assert_eq!(spent(&mut store, &root), FILES);
    Some((fixture, root, store))
}

/// The version is asked again of any other program: another launcher, another program that it
/// starts, one more or one fewer. Of another version, the configuration and the formats are
/// asked again too.
#[test]
fn another_program_is_asked_again() {
    let Some((_fixture, root, store)) = asked_once("known-program") else {
        return;
    };
    let kept = |store: &mut GitStore, edit: &dyn Fn(&mut Files)| {
        edit(&mut store.known.version.as_mut().unwrap().0.0);
    };
    let files = store.known.version.as_ref().unwrap().0.0.len();
    assert!(files > 1, "the launcher, and the program that it starts");
    for at in 0..files {
        let mut other = store.clone();
        kept(&mut other, &|files| files[at].1.change_time += 1);
        assert_eq!(spent(&mut other, &root), FILES + 1, "{at}");
        assert_eq!(spent(&mut other, &root), FILES, "{at}");
    }
    let mut other = store.clone();
    kept(&mut other, &|files| files.truncate(1));
    assert_eq!(spent(&mut other, &root), FILES + 1);
    kept(&mut other, &|files| files.push(files[0].clone()));
    assert_eq!(spent(&mut other, &root), FILES + 1);
    let mut other = store.clone();
    other.known.version.as_mut().unwrap().1.push('0');
    assert_eq!(spent(&mut other, &root), FILES + 2);
}

/// A program is the launcher and every `bin\git.exe` in a folder beside its own, each told by
/// its identity, attributes and change time: written over with as many bytes and its write time
/// put back, it is another one. Without the launcher or without any other, there is none to
/// tell.
#[test]
fn a_program_is_told_by_every_file_that_can_run() {
    let Some(fixture) = Fixture::new("known-files") else {
        return;
    };
    let at = |name: &str| join(&fixture.base, &format!("Git/{name}"));
    let place = |name: &str| {
        std::fs::create_dir_all(paths::parent(&at(name)).unwrap()).unwrap();
        std::fs::write(at(name), "programa").unwrap();
    };
    let program = || Program::of(&at("cmd/git.exe"));
    let none = Err(GitFailure::new(GitError::Unavailable));
    place("cmd/git.exe");
    std::fs::create_dir_all(at("etc")).unwrap();
    assert_eq!(program(), none, "only the launcher");
    place("mingw64/bin/git.exe");
    let mut last = program().unwrap();
    assert_eq!(program().as_ref(), Ok(&last));
    for name in ["cmd/git.exe", "mingw64/bin/git.exe"] {
        let time = std::fs::metadata(at(name)).unwrap().modified().unwrap();
        // The system moves the change time by steps of its own: the last one has to be past.
        while time.elapsed().unwrap_or_default() < Duration::from_millis(100) {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::fs::write(at(name), "Programa").unwrap();
        set_modified(&at(name), time).unwrap();
        let now = program().unwrap();
        assert_ne!(now, last, "{name}");
        last = now;
    }
    place("clangarm64/bin/git.exe");
    assert_ne!(program().unwrap(), last);
    std::fs::remove_file(at("cmd/git.exe")).unwrap();
    assert_eq!(program(), none, "no launcher");
}

/// Where the program cannot be told, its version is asked each time and not kept.
#[test]
fn a_version_of_a_program_not_told_is_not_kept() {
    let Some(fixture) = Fixture::new("known-none") else {
        return;
    };
    let (root, cancel) = (fixture.root(), AtomicBool::new(false));
    let mut run = probe(&root, &cancel);
    run.executable.clone_from(&fixture.executable);
    run.temporary = Some(fixture.home.clone());
    let program = Program::of(&fixture.executable).unwrap();
    let mut known = Known::default();
    let version = run.version(&mut known, None).unwrap();
    assert!(known.version.is_none());
    assert_eq!(run.version(&mut known, Some(&program)), Ok(version.clone()));
    assert_eq!(known.version, Some((program.clone(), version.clone())));
    let before = run.timing.record().programs;
    assert_eq!(run.version(&mut known, Some(&program)), Ok(version.clone()));
    assert_eq!(run.timing.record().programs, before);
    assert_eq!(run.version(&mut known, None), Ok(version));
    assert_eq!(run.timing.record().programs, before + 1);
    assert!(known.version.is_none());
}

/// The configuration is read again for any other byte in its file, whatever its size and time
/// say, and the formats are confirmed again only where the private one made from it is another.
#[test]
fn another_configuration_is_asked_again() {
    let Some((fixture, root, mut store)) = asked_once("known-config") else {
        return;
    };
    let path = metadata(&fixture, "config");
    let original = std::fs::read_to_string(&path).unwrap();
    let write = |text: &str| {
        let time = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, text).unwrap();
        set_modified(&path, time).unwrap();
    };
    write(&format!("{original}# um\n"));
    assert_eq!(spent(&mut store, &root), FILES + 1);
    write(&format!("{original}# ab\n"));
    assert_eq!(spent(&mut store, &root), FILES + 1, "of the same size");
    assert_eq!(spent(&mut store, &root), FILES);
    write(&format!("{original}[core]\n\tignorecase = false\n"));
    assert_eq!(spent(&mut store, &root), FILES + 2);
    assert_eq!(spent(&mut store, &root), FILES);
    write(&original);
    assert_eq!(spent(&mut store, &root), FILES + 2, "as it was before");
    // The private one alone, made otherwise.
    let private = store.known.formats[0].clone().unwrap().1;
    PRIVATE_CONFIG.with(|c| *c.borrow_mut() = Some(format!("{private}# outra\n")));
    let counts = [(); 2].map(|()| {
        status_of(&mut store, &root);
        programs(&mut store)
    });
    PRIVATE_CONFIG.with(|c| *c.borrow_mut() = None);
    assert_eq!(counts, [FILES + 1, FILES]);
    assert_eq!(spent(&mut store, &root), FILES + 1);
}

/// That an object is a commit stands for that object alone: after a commit it is asked of the
/// new one, once. Another branch on the same commit is told by the status itself.
#[test]
fn another_commit_is_asked_once() {
    let Some((fixture, root, mut store)) = asked_once("known-commit") else {
        return;
    };
    fixture.git(&["commit", "--quiet", "--message=Quarto"], b"");
    assert_eq!(spent(&mut store, &root), FILES + 2);
    assert_eq!(spent(&mut store, &root), FILES);
    fixture.git(&["branch", "outro"], b"");
    fixture.git(&["symbolic-ref", "HEAD", "refs/heads/outro"], b"");
    assert_eq!(spent(&mut store, &root), FILES);
    assert_eq!(status_of(&mut store, &root).branch, "outro");
    fixture.git(&["update-ref", "refs/heads/outro", "HEAD~1"], b"");
    programs(&mut store);
    assert_eq!(spent(&mut store, &root), FILES + 2);
}

/// That a branch has no commit is never kept, and what a status says of it is not enough: Git
/// takes a reference that it fails to find for one that is not there. The branch, its commit,
/// its reference and the list of all references are asked each time.
#[test]
fn a_branch_without_a_commit_is_asked_each_time() {
    let Some(fixture) = Fixture::new("known-unborn") else {
        return;
    };
    fixture.init(SHA1, RefStorage::Files);
    fixture.write("a.txt", "um\n");
    let root = fixture.root();
    let mut store = GitStore::new();
    assert_eq!(spent(&mut store, &root), FILES + 3 + 4);
    assert_eq!(spent(&mut store, &root), FILES + 4);
    fixture.git(&["add", "--all"], b"");
    fixture.git(&["commit", "--quiet", "--message=Um"], b"");
    assert_eq!(spent(&mut store, &root), FILES + 2);
    assert_eq!(spent(&mut store, &root), FILES);
}

/// Another project, with the same configuration or in the other object format, gets its own
/// answers, and only what it does not share with the last one is asked again.
#[test]
fn another_project_gets_its_own_answers() {
    let Some((_fixture, root, mut store)) = asked_once("known-one") else {
        return;
    };
    for (format, again) in [(SHA1, 2), (ObjectFormat::Sha256, 4)] {
        let Some(other) = Fixture::new(&format!("known-other-{}", format.value())) else {
            return;
        };
        other.repo_teste_in(format);
        other.git(&["commit", "--quiet", "--message=Outro"], b"");
        other.git(&["branch", "--move", "outro"], b"");
        let beside = Root {
            id: NodeId(2),
            ..other.root()
        };
        for _ in 0..2 {
            assert_eq!(spent(&mut store, &beside), FILES + again, "{format:?}");
            assert_eq!(spent(&mut store, &beside), FILES, "{format:?}");
            assert_eq!(status_of(&mut store, &beside).branch, "outro");
            programs(&mut store);
            assert_eq!(spent(&mut store, &root), FILES + again, "{format:?}");
        }
    }
}

/// That an object is a commit stands for the folder it was read from alone: a clone on the same
/// commit is asked about it again, and refuses where its own does not have it.
#[test]
fn a_commit_of_another_object_folder_is_asked_again() {
    let Some((fixture, root, mut store)) = asked_once("known-folder") else {
        return;
    };
    let clone = paths::join(&fixture.base, "clone");
    plain(
        &fixture,
        &["clone", "--quiet", "--no-hardlinks", ".", &clone],
    );
    let beside = Root {
        id: NodeId(2),
        chain: inspect(&clone, Expect::Directory).unwrap(),
        path: clone.clone(),
    };
    // Its configuration has the origin, and gives the same private one.
    assert_eq!(spent(&mut store, &beside), FILES + 3);
    assert_eq!(spent(&mut store, &beside), FILES);
    assert_eq!(spent(&mut store, &root), FILES + 3);
    let commit = plain(&fixture, &["rev-parse", "HEAD"]);
    let object = format!(".git/objects/{}/{}", &commit[..2], commit[2..].trim());
    let object = join(&clone, &object);
    let away = paths::join(&fixture.base, "commit");
    std::fs::rename(&object, &away).expect("the control: a loose object");
    let refused = GitFailure::with(GitError::Unsupported, GitReason::Metadata);
    let cancel = AtomicBool::new(false);
    for mut store in [GitStore::new(), store] {
        let result = run(&mut store, Request::Status, &beside, &cancel);
        assert_eq!(result.map(|_| ()), Err(refused));
    }
}

/// The ignore answers kept have a bound of their own: past it some are left out, to be asked
/// again. What the last status left takes the place of all before it.
#[test]
fn the_answers_kept_have_a_bound() {
    let most = geppio_core::git::limits::ANSWERS / 1024;
    let answers = |count: usize| -> walk::Answers {
        let name = |n: usize| format!("{n:04}{}", "n".repeat(1020));
        let answer = (Some([0; 32]), Answer::Looks);
        (0..count).map(|n| (name(n), answer)).collect()
    };
    let mut known = Known::default();
    for (given, kept) in [(most + 500, most), (most, most), (3, 3), (0, 0)] {
        known.keep(answers(given));
        assert_eq!(known.answers.len(), kept);
    }
}

/// An index write starts from nothing that was kept: with a configuration that stands for the
/// right bytes and says another format, a status refuses the index and Stage does not. The
/// version, the configuration, the formats and the commit it asked stand afterwards, and so do the
/// folders that the last status found left out: the watch of the project goes by them.
#[test]
fn a_write_asks_for_everything_again() {
    let Some((fixture, root, mut store)) = asked_once("known-write") else {
        return;
    };
    let status = status_of(&mut store, &root);
    let kept = store.known.clone();
    let wrong = "core.repositoryformatversion\n1\0extensions.objectformat\nsha256\0";
    let wrong = RepositoryConfig::parse(wrong).unwrap();
    store.known.config.as_mut().unwrap().2 = wrong;
    let cancel = AtomicBool::new(false);
    let shown = run(&mut store.clone(), Request::Status, &root, &cancel);
    assert_eq!(
        shown.map_err(|e| e.kind),
        Err(GitError::Unsupported),
        "the control"
    );
    let stage = Request::Stage(change(&status, "src/main.ts").id);
    store.ignores(&["target"]);
    let staged = run(&mut store, stage, &root, &cancel);
    assert_eq!(staged, Ok(Reply::Mutated));
    assert_eq!(programs(&mut store), 18);
    assert_eq!(*store.left_out(), LeftOut::of(["target"]));
    assert_eq!(store.known.version, kept.version);
    assert_eq!(store.known.config, kept.config);
    assert_eq!(store.known.formats, kept.formats);
    assert!(plain(&fixture, &["status", "--porcelain=v1"]).contains("M  src/main.ts"));
    assert_eq!(spent(&mut store, &root), FILES);
}
