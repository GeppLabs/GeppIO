//! When the trust the person gave a project stays, when it ends, and whom it is answered for.

use super::*;

/// A list with the folder `C:\one\work\app`, trusted, and the chain of the folders above it.
fn trusted() -> Index {
    let mut index = Index::default();
    enter(&mut index, seen(r"C:\one\work\app", APP), 1);
    index.projects[0].trust = Trust::Trusted;
    index
}

const APP: &str = "7:11:11000/7:9:1000/7:8:1000/7:5:1000";

/// The names may all change, and none of the folders above.
#[test]
fn a_renamed_folder_stays_trusted_and_one_inside_other_folders_does_not() {
    for path in [
        r"C:\one\work\web",
        r"C:\one\office\web",
        r"C:\two\work\app",
        r"C:\two\office\web",
    ] {
        let mut index = trusted();
        let renamed = open(&mut index, seen(path, APP), 2);
        let had = path_before(&renamed);
        assert_eq!(had, Some(r"C:\one\work\app"), "{path}");
        assert!(renamed.changed && !renamed.trust_ended, "{path}");
        assert_eq!(
            index.projects()[0].recorded_trust(),
            Trust::Trusted,
            "{path}"
        );
    }
    // Another folder at any level above it, the path the same or not, and one less or more.
    for (path, chain) in [
        (r"C:\one\work\app", "7:11:11000/7:19:1000/7:8:1000/7:5:1000"),
        (r"C:\one\work\app", "7:11:11000/7:9:1000/7:18:1000/7:5:1000"),
        (r"C:\two\work\app", "7:11:11000/7:9:1000/7:18:1000/7:5:1000"),
        (r"C:\one\work\app", "7:11:11000/7:9:1000/7:8:1000/7:5:2000"),
        (r"C:\work\app", "7:11:11000/7:9:1000/7:5:1000"),
        (
            r"C:\one\work\in\app",
            "7:11:11000/7:4:1000/7:9:1000/7:8:1000/7:5:1000",
        ),
    ] {
        let mut index = trusted();
        let inside = open(&mut index, seen(path, chain), 3);
        assert!(
            inside.changed && inside.trust_ended && !inside.added,
            "{chain}"
        );
        assert_eq!(
            index.projects()[0].recorded_trust(),
            Trust::Restricted,
            "{chain}"
        );
    }
}

/// The host ends a trust by the project's id, and nothing else of the list changes.
#[test]
fn a_restricted_project_keeps_all_but_its_trust() {
    let mut index = sample();
    let mut expected = index.clone();
    assert_eq!(index.get(&id(3)).unwrap().recorded_trust(), Trust::Trusted);
    index.restrict(&id(3));
    expected.projects[2].trust = Trust::Restricted;
    assert_eq!(index, expected);
    for other in [id(3), id(1), id(9)] {
        index.restrict(&other);
        assert_eq!(index, expected);
    }
    assert_eq!(index.get(&id(1)), Some(&index.projects()[0]));
    assert_eq!(index.get(&id(9)), None);
}

/// The drive's letter is a name as any other: the drive and what is in it stay trusted.
#[test]
fn a_drive_with_another_letter_ends_no_trust() {
    let mut index = Index::default();
    enter(&mut index, seen(r"D:\site", "9:12:12000/9:5:1000"), 1);
    enter(&mut index, seen(r"D:\", "9:5:1000"), 2);
    for project in &mut index.projects {
        project.trust = Trust::Trusted;
    }
    let site = seen(r"E:\site", "9:12:12000/9:5:1000");
    let drive = seen(r"E:\", "9:5:1000");
    for (at, folder) in [site, drive].into_iter().enumerate() {
        assert!(index.projects()[at].trusted_at(&folder), "{at}");
        let done = open(&mut index, folder.clone(), 9);
        assert!(done.previous.is_some(), "{at}");
        assert!(!done.trust_ended && !done.added, "{at}");
        assert!(index.projects()[at].trusted_at(&folder), "{at}");
    }
    assert_eq!(index.projects()[1].name(), "E:");
}

#[test]
fn a_moved_folder_keeps_its_project_and_is_asked_about_again() {
    let mut index = trusted();
    index.projects[0].visibility = Visibility::All;
    let moved = seen(r"C:\kept\2026\app-2", "7:11:11000/7:31:1/7:30:1/7:5:1000");
    let done = open(&mut index, moved.clone(), 2);
    assert_eq!(done.id, id(1));
    assert!(done.changed && !done.added);
    let [project] = index.projects() else {
        panic!("one project: {:?}", ids(&index));
    };
    let now = moved.folder();
    assert!(project.folder() == now, "the path and the chain it has now");
    assert_eq!(project.name(), "app-2");
    assert_eq!(project.recorded_trust(), Trust::Restricted);
    assert_eq!(project.visibility(), &Visibility::All);
    assert_eq!(project.created_ms(), NOW);
    let same = open(&mut index, moved, 3);
    assert!(!same.changed, "and nothing to write once it is recorded");
}

/// What the host has to tell the person, and when it has to look for a copied drive.
#[test]
fn a_registration_says_what_moved_and_whether_trust_ended() {
    let same = seen(r"C:\one\work\app", APP);
    let renamed = seen(r"C:\one\work\web", APP);
    let in_capitals = seen(r"C:\One\Work\APP", APP);
    let elsewhere = seen(r"C:\kept\app", "7:11:11000/7:30:1/7:5:1000");
    let others_above = seen(r"C:\one\work\app", "7:11:11000/7:19:1/7:8:1000/7:5:1000");
    for (case, folder, trust, moved, ended, changed) in [
        (
            "nothing changed",
            &same,
            Trust::Trusted,
            false,
            false,
            false,
        ),
        ("its own name", &renamed, Trust::Trusted, true, false, true),
        (
            "its letter case",
            &in_capitals,
            Trust::Trusted,
            false,
            false,
            true,
        ),
        ("moved", &elsewhere, Trust::Trusted, true, true, true),
        (
            "moved and restricted",
            &elsewhere,
            Trust::Restricted,
            true,
            false,
            true,
        ),
        (
            "other folders there",
            &others_above,
            Trust::Trusted,
            false,
            true,
            true,
        ),
    ] {
        for by in [Creator::GeppioCode, Creator::Plugin(plugin(1))] {
            let mut index = trusted();
            index.projects[0].trust = trust;
            let done = index.register(folder.clone(), by, &[], id(2), NOW).unwrap();
            let expected = Registration {
                id: id(1),
                added: false,
                changed,
                previous: moved.then(|| same.folder().clone()),
                trust_ended: ended,
                dropped: Vec::new(),
            };
            assert_eq!(done, expected, "{case}");
        }
    }
    let mut index = Index::default();
    let added = open(&mut index, same, 7);
    assert_eq!((added.previous, added.trust_ended), (None, false));
    assert!(added.added && added.changed);
}

/// The answer is about the folder as it is now, whatever the list still says.
#[test]
fn trust_is_answered_for_the_folder_as_it_is_now() {
    let mut index = trusted();
    let project = &index.projects()[0];
    assert!(project.trusted_at(&seen(r"C:\one\work\app", APP)));
    assert!(project.trusted_at(&seen(r"C:\two\office\web", APP)));
    for (path, chain) in [
        // Moved, and nobody registered it since.
        (r"C:\kept\app", "7:11:11000/7:30:1/7:5:1000"),
        (r"C:\one\work\app", "7:11:11000/7:19:1/7:8:1000/7:5:1000"),
        (r"C:\one\work\app", "7:11:11000/7:9:1000/7:18:1/7:5:1000"),
        // Another folder at its path.
        (r"C:\one\work\app", "7:21:11000/7:9:1000/7:8:1000/7:5:1000"),
        // The folder above it.
        (r"C:\one\work", "7:9:1000/7:8:1000/7:5:1000"),
    ] {
        assert!(!project.trusted_at(&seen(path, chain)), "{path} {chain}");
    }
    index.projects[0].trust = Trust::Restricted;
    let same = seen(r"C:\one\work\app", APP);
    assert!(!index.projects()[0].trusted_at(&same));
}

#[test]
fn a_replaced_folder_is_a_new_restricted_project() {
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    index.projects[0].trust = Trust::Trusted;
    index.projects[0].visibility = Visibility::All;
    let there = folder(r"C:\work\app", 21);
    let replaced = open(&mut index, there.clone(), 2);
    assert!(replaced.added && replaced.dropped.is_empty());
    let new = &index.projects()[1];
    assert_eq!(
        (new.id(), new.recorded_trust()),
        (&id(2), Trust::Restricted)
    );
    assert_eq!(new.visibility(), &Visibility::Core);
    assert!(index.projects().iter().all(|p| !p.trusted_at(&there)));
    let first = index.projects()[0].recorded_trust();
    assert_eq!(first, Trust::Trusted, "should the first folder come back");
}

/// What was decided about a folder goes with it: also to the path of another project.
#[test]
fn a_trusted_folder_at_the_path_of_another_keeps_its_own_trust() {
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    enter(&mut index, folder(r"C:\work\old", 21), 2);
    index.projects[1].trust = Trust::Trusted;
    let there = folder(r"C:\work\app", 21);
    let done = open(&mut index, there.clone(), 3);
    assert_eq!(path_before(&done), Some(r"C:\work\old"));
    assert!(!done.trust_ended);
    assert_eq!((done.id, done.dropped), (id(2), vec![id(1)]));
    assert!(index.projects()[0].trusted_at(&there));
}
