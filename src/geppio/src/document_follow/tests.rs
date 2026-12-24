use geppio_platform::{Identity, Stamp};

use super::*;

/// The evidence of a file at `path`, whose chain is made of one identity for the file and one
/// for each folder above it: 1, 2, 3 and so on.
fn evidence(path: &str) -> Evidence {
    let folders = path.split('\\').count();
    let chain: Vec<String> = (1..=folders).map(|n| format!("7:{n}:100")).collect();
    let identity = Identity {
        volume_serial: 7,
        file_index: 1,
        creation_time: 100,
        links: 1,
    };
    Evidence {
        path: path.to_owned(),
        chain: chain.join("/"),
        stamp: Stamp {
            identity,
            attributes: 0,
            change_time: 100,
        },
        size: 0,
        bytes: Vec::new(),
        fingerprint: None,
    }
}

/// The folder that is watched for a file, which one it is, and the file's path below it.
#[test]
fn a_file_is_followed_from_its_project_or_from_its_own_folder() {
    let project = Some(r"C:\work\app");
    for (path, project, watched) in [
        (
            r"C:\work\app\notes.txt",
            project,
            (r"C:\work\app", 2, Reach::Subtree, "notes.txt"),
        ),
        (
            r"C:\Work\App\src\ui\main.rs",
            project,
            (r"C:\work\app", 4, Reach::Subtree, r"src\ui\main.rs"),
        ),
        (
            r"C:\work\apple\notes.txt",
            project,
            (r"C:\work\apple", 2, Reach::Folder, "notes.txt"),
        ),
        (
            r"C:\work\app\notes.txt",
            None,
            (r"C:\work\app", 2, Reach::Folder, "notes.txt"),
        ),
        (
            r"C:\notes.txt",
            project,
            (r"C:\", 2, Reach::Folder, "notes.txt"),
        ),
        (
            r"C:\src\main.rs",
            Some(r"C:\"),
            (r"C:\", 3, Reach::Subtree, r"src\main.rs"),
        ),
    ] {
        let place = place_of(&evidence(path), project);
        let (folder, file) = place.expect("a file has a folder");
        let found = (folder.path.as_str(), folder.identity.file_index);
        let (own, index, reach, below) = watched;
        assert_eq!(found, (own, index), "{path}");
        assert!(folder.reach == reach, "{path}");
        assert_eq!(file, below, "{path}");
    }
}

/// The rules belong to one confirmed text of the document. With another one they start again,
/// whoever asks for them first: a frame, a look or a refused save.
#[test]
fn another_revision_starts_the_rules_again() {
    let facts = |dirty| Facts {
        dirty,
        uncertain: false,
    };
    let mut file = Followed::default();
    file.at(1).refused(DocumentError::Conflict, facts(true), 0);
    file.at(1).begin();
    let same = file.at(1).read(Found::Other, facts(false), 0);
    assert_eq!(same, Step::Say(DocumentError::Conflict));
    let other = file.at(2).read(Found::Other, facts(false), 0);
    assert_eq!(other, Step::Take { quiet: false });
}

/// A chain that does not reach the folder names none: nothing is watched on a guess.
#[test]
fn a_file_without_its_folders_is_not_followed() {
    let mut file = evidence(r"C:\work\app\src\main.rs");
    file.chain = "7:1:100/7:2:100".to_owned();
    assert!(place_of(&file, Some(r"C:\work\app")).is_none());
}
