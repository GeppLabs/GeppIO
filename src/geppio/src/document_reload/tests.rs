#![cfg(windows)]

use std::path::{Path, PathBuf};

use geppio_core::explorer::DirectoryStore;

use super::*;
use crate::host_fs::HostFs;
use crate::testkit::Profile;

/// A project with the file `main.rs` in one of its folders, which a document knows as it is now.
struct Project {
    folder: PathBuf,
    known: Evidence,
    _profile: Profile,
}

impl Project {
    fn new(name: &str) -> Self {
        let profile = Profile::create();
        let folder = profile.0.join("project");
        write(&folder, name, "alpha\n");
        let path = text(&folder.join(name).join("main.rs"));
        let (known, _) = document_fs::read(&path).expect("the file of the test");
        Self {
            folder,
            known,
            _profile: profile,
        }
    }

    /// The place `names` in the project's grant, as the open project gives it.
    fn inside(&self, names: &[&str]) -> Inside {
        let mut store = DirectoryStore::new();
        let root = store.select(&text(&self.folder), &mut HostFs);
        Inside {
            root: root.expect("the project's folder").id,
            grant: store.root_grant(),
            names: names.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    /// The folder `name` is deleted and made again, with another text in the file.
    fn made_again(&self, name: &str) {
        let deleted = std::fs::remove_dir_all(self.folder.join(name));
        deleted.expect("another program's deletion");
        write(&self.folder, name, "beta\n");
    }

    /// The text of the read, or its refusal.
    fn read(&self, inside: Option<&Inside>) -> Result<String, DocumentError> {
        read_from_disk(&self.known, inside).map(|(_, decoded)| decoded.text)
    }
}

fn text(path: &Path) -> String {
    path.to_str().expect("a Unicode folder").to_owned()
}

/// `main.rs` with `text` in the new folder `name` of `project`.
fn write(project: &Path, name: &str, text: &str) {
    let folder = project.join(name);
    std::fs::create_dir_all(&folder).expect("a folder of the project");
    std::fs::write(folder.join("main.rs"), text).expect("a file of the project");
}

/// A folder made again is read only through the same names of the project, however many they are:
/// not for a file without a place in it, nor for one whose place was another one.
#[test]
fn only_the_same_place_of_the_project_is_resolved_again() {
    for (folder, names) in [
        ("src", &["src", "main.rs"][..]),
        (r"src\deep", &["src", "deep", "main.rs"]),
    ] {
        let project = Project::new(folder);
        assert_eq!(project.read(None), Ok("alpha\n".to_owned()));
        project.made_again("src");
        write(&project.folder, folder, "beta\n");
        assert_eq!(project.read(None), Err(DocumentError::Conflict));
        let other = project.inside(&["other", "main.rs"]);
        assert_eq!(project.read(Some(&other)), Err(DocumentError::Conflict));
        let inside = project.inside(names);
        let read = read_from_disk(&project.known, Some(&inside));
        let (now, decoded) = read.expect("the same place");
        assert_eq!(decoded.text, "beta\n");
        assert_eq!(now.path, project.known.path);
        assert_ne!(now.parent_chain(), project.known.parent_chain());
        assert!(document_fs::reload(&now).is_ok(), "known from here on");
    }
}

/// The project's own folder made again is another project: nothing in it is taken.
#[test]
fn a_project_folder_made_again_is_not_the_project() {
    let project = Project::new("src");
    let inside = project.inside(&["src", "main.rs"]);
    let own = &project.folder;
    let away = own.with_extension("away");
    std::fs::rename(own, &away).expect("the project moved");
    write(own, "src", "beta\n");
    let refused = project.read(Some(&inside));
    std::fs::remove_dir_all(own).expect("the other folder");
    std::fs::rename(&away, own).expect("the project moved back");
    assert_eq!(refused, Err(DocumentError::Conflict));
}

/// Git's own folder, made again, is not resolved again, as nothing of it is opened from the
/// project.
#[test]
fn a_file_of_git_s_own_folder_is_not_resolved_again() {
    let project = Project::new(".git");
    project.made_again(".git");
    let inside = project.inside(&[".git", "main.rs"]);
    assert_eq!(project.read(Some(&inside)), Err(DocumentError::Conflict));
}

/// A file that is gone says so, with its folder or without it.
#[test]
fn a_file_that_is_gone_is_missing() {
    let project = Project::new("src");
    let inside = project.inside(&["src", "main.rs"]);
    std::fs::remove_file(&project.known.path).expect("another program's deletion");
    for inside in [None, Some(&inside)] {
        assert_eq!(project.read(inside), Err(DocumentError::Missing));
    }
    std::fs::remove_dir(project.folder.join("src")).expect("its folder");
    for inside in [None, Some(&inside)] {
        assert_eq!(project.read(inside), Err(DocumentError::Missing));
    }
}
