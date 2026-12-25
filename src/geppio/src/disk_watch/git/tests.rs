//! What a watch tells for Git: by the words alone, and by the thread of a real folder. What a real
//! Git makes of its repository, and what is told of it, is in `git_fs::tests_watched`.
use super::super::tests::{unopened, woken};
use super::super::{ASKED, Folder, Reach, Watching};
use super::*;
#[cfg(windows)]
use crate::testkit::{Profile, run_command};

/// A status found that Git ignores the folders `names`. Returns whether one of the last ones is not
/// among them.
fn fewer(watching: &Watching, names: &[&str]) -> bool {
    let folders = Arc::new(LeftOut::of(names.iter().copied()));
    !watching.leave_out(folders.clone()).within(&folders)
}

/// The project's folder, where Git ignores `target`; nothing was heard since the last status began.
fn followed() -> Watching {
    let watching = unopened(&[]);
    watching.opens();
    // What happened before nobody knows.
    assert_eq!(watching.told(), Told::Something);
    assert!(woken(&watching));
    watching.status_begins();
    assert_eq!(watching.told(), Told::Nothing);
    assert!(!fewer(&watching, &["target"]));
    watching
}

/// Whatever is written, and however much, the interface is woken once for each status.
#[test]
fn a_change_is_told_once_until_a_status_begins() {
    let watching = followed();
    for _ in 0..2 {
        for n in 0..3 {
            watching.hears(&[
                (What::Added, &format!(r"src\{n}.rs")),
                (What::Modified, "src"),
            ]);
            assert_eq!(watching.told(), Told::Something);
            assert_eq!(woken(&watching), n == 0, "{n}");
        }
        watching.status_begins();
        assert_eq!(watching.told(), Told::Nothing);
        assert!(!woken(&watching));
    }
}

/// What happens in a folder that Git ignores, and what no status reads of the metadata.
#[test]
fn what_no_status_tells_wakes_nothing() {
    let watching = followed();
    let quiet = [
        (What::Added, r"target\debug\main.o"),
        (What::Modified, "target"),
        (What::Added, r".git\index.lock"),
        (What::Removed, r".git\index.lock"),
        (What::Added, r".git\refs\heads\main.lock"),
        (What::Added, r".git\objects\ab\cdef"),
        (What::RenamedFrom, r".git\objects\ab\tmp_obj_x"),
        (What::Modified, r".git\logs\HEAD"),
        (What::Modified, ".git"),
    ];
    for change in quiet {
        watching.hears(&[change]);
        assert_eq!(
            (watching.told(), woken(&watching)),
            (Told::Nothing, false),
            "{change:?}"
        );
    }
    // One that a status tells among them is enough.
    watching.hears(&[quiet[0], (What::RenamedTo, r".git\index"), quiet[1]]);
    assert_eq!((watching.told(), woken(&watching)), (Told::Something, true));
}

/// A folder that changed inside says nothing, a file does. A folder is asked about where it is, and
/// what is gone meanwhile may have been either. Nothing is asked of what a link leads to.
#[cfg(windows)]
#[test]
fn a_folder_that_changed_inside_says_nothing() {
    let place = Profile::create();
    let project = place.0.join("project");
    let folder = Folder {
        path: project.to_str().expect("a Unicode folder").to_owned(),
        ..unopened(&[]).folder().clone()
    };
    let (src, link) = (project.join("src"), project.join("link"));
    std::fs::create_dir_all(src.join("inner")).expect("folders of the test");
    std::fs::write(src.join("a.txt"), "").expect("a file of the test");
    run_command(&["mklink", "/J"], &[&link, &src]);
    let watching = Watching::new(folder, &[], Arc::default());
    watching.opens();
    for (path, told) in [
        ("src", Told::Nothing),
        (r"src\inner", Told::Nothing),
        (r"src\a.txt", Told::Something),
        ("gone", Told::Something),
        ("link", Told::Something),
        (r"link\inner", Told::Something),
    ] {
        watching.status_begins();
        watching.hears(&[(What::Modified, path)]);
        assert_eq!(watching.told(), told, "{path}");
    }
    // What was done to the folder itself is another matter.
    watching.status_begins();
    watching.hears(&[(What::Added, "src")]);
    assert_eq!(watching.told(), Told::Something);
    // An answer has so many asked about, and past them a change counts.
    for (changes, told) in [(3, Told::Nothing), (ASKED, Told::Something)] {
        watching.status_begins();
        watching.hears(&vec![(What::Modified, "src"); changes]);
        assert_eq!(watching.told(), told, "{changes}");
    }
    // The project was moved, which a watch follows, and a link to another folder is at its place.
    let moved = place.0.join("moved");
    std::fs::rename(&project, &moved).expect("the project's folder moved");
    run_command(&["mklink", "/J"], &[&project, &moved]);
    watching.status_begins();
    watching.hears(&[(What::Modified, "src")]);
    assert_eq!(watching.told(), Told::Something);
}

/// Rules of what Git ignores are more than any other change, and are told even after one.
#[test]
fn other_rules_are_told_besides() {
    let watching = followed();
    watching.hears(&[(What::Modified, "notes.txt")]);
    assert!(woken(&watching));
    for (rules, wakes) in [(".gitignore", true), (r".git\info\exclude", false)] {
        watching.hears(&[(What::Modified, rules), (What::Modified, "notes.txt")]);
        assert_eq!(
            (watching.told(), woken(&watching)),
            (Told::Rules, wakes),
            "{rules}"
        );
    }
    watching.status_begins();
    // Those of an ignored folder count for nothing.
    watching.hears(&[(What::Added, r"target\.gitignore")]);
    assert_eq!((watching.told(), woken(&watching)), (Told::Nothing, false));
}

/// What was lost, and what comes after the end of the watch, may be anything.
#[test]
fn names_that_were_lost_are_told() {
    let watching = followed();
    watching.loses();
    assert_eq!((watching.told(), woken(&watching)), (Told::Something, true));
    watching.status_begins();
    watching.ends();
    assert_eq!((watching.told(), woken(&watching)), (Told::Something, true));
}

/// Git is asked about the project alone: the folder of an open file outside it says nothing.
#[test]
fn another_folder_tells_nothing() {
    let project = unopened(&[]);
    let folder = Folder {
        reach: Reach::Folder,
        ..project.folder().clone()
    };
    let watching = Watching::new(folder, &[], Arc::default());
    watching.opens();
    watching.hears(&[
        (What::Modified, "notes.txt"),
        (What::Modified, ".gitignore"),
    ]);
    watching.loses();
    assert_eq!((watching.told(), woken(&watching)), (Told::Nothing, false));
    assert!(!fewer(&watching, &["target"]) && !fewer(&watching, &[]));
}

/// A folder that Git ignores no more was not listened to until now.
#[test]
fn a_folder_that_is_ignored_no_more_is_said() {
    let watching = followed();
    assert!(!fewer(&watching, &["target", "out"]), "one more");
    watching.hears(&[(What::Added, r"out\x.o")]);
    assert_eq!(watching.told(), Told::Nothing);
    assert!(fewer(&watching, &["target"]), "one less");
    watching.hears(&[(What::Added, r"out\x.o")]);
    assert_eq!(watching.told(), Told::Something);
    assert!(fewer(&watching, &["out"]), "another one");
}

/// A status begins while the thread compares an answer: what that answer says is told, and what was
/// told before it is not told again.
#[test]
fn only_what_an_answer_says_is_told_with_it() {
    let watching = followed();
    watching.hears(&[(What::Modified, "notes.txt")]);
    assert!(woken(&watching));
    for (path, told) in [
        (r"target\debug\main.o", Told::Nothing),
        ("notes.txt", Told::Something),
    ] {
        let begins = std::iter::once_with(|| {
            watching.status_begins();
            Change {
                what: What::Added,
                path,
            }
        });
        watching.shared.hear(begins);
        let heard = (watching.told(), woken(&watching));
        assert_eq!(heard, (told, told > Told::Nothing), "{path}");
    }
}

/// The watch of a real folder, on its thread.
#[cfg(windows)]
mod real {
    use std::collections::HashMap;

    use geppio_core::explorer::NodeId;

    use super::super::super::tests::real::{Followed, write};
    use super::*;

    const FENCES: NodeId = NodeId(1);

    /// A build writes a thousand files in a folder that Git ignores: the thread wakes nothing for
    /// them. A thousand files beside it wake the interface once.
    #[test]
    fn a_build_in_an_ignored_folder_wakes_nothing() {
        let followed = Followed::new();
        let watching = &followed.watching;
        let target = followed.folder().join("target");
        let (out, fences) = (target.join("debug"), target.join("fences"));
        for folder in [&out, &fences] {
            std::fs::create_dir_all(folder).expect("a folder of a build");
        }
        fewer(watching, &["target"]);
        // The tree shows one folder in there, so what comes in it is told of it. The answers come
        // in order: all that was done before is heard by then.
        watching.show(&HashMap::from([(FENCES, r"target\fences".to_owned())]));
        let fence = |name: &str| {
            write(&fences.join(name), "");
            loop {
                followed.heard();
                if watching.take_changed().contains_key(&FENCES) {
                    break;
                }
            }
        };
        fence("first.txt");
        watching.status_begins();
        assert!(followed.is_quiet());
        let before = followed.times();
        for n in 0..1_000 {
            write(&out.join(format!("{n}.o")), "object");
        }
        assert!(followed.is_quiet(), "nothing of it matters");
        fence("second.txt");
        assert_eq!(watching.told(), Told::Nothing);
        assert_eq!(followed.times(), before + 1, "the fence alone");
        // Beside it, the first one is told, and no other.
        assert!(followed.is_quiet());
        write(&followed.folder().join("first.txt"), "text");
        followed.heard();
        assert_eq!(watching.told(), Told::Something);
        assert!(followed.is_quiet());
        let before = followed.times();
        for n in 0..1_000 {
            write(&followed.folder().join(format!("{n}.txt")), "text");
        }
        fence("third.txt");
        assert_eq!(followed.times(), before + 1, "the fence alone");
        followed.ends();
    }
}
