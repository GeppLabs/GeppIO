#![cfg(windows)]

use super::*;
use crate::identity::file_identity;
use crate::tests::Scratch;

/// The folder `name` of `scratch`, made now.
fn made(scratch: &Scratch, name: &str) -> (String, Identity) {
    let path = scratch.path(name);
    std::fs::create_dir(&path).unwrap();
    let identity = file_identity(&path).expect("identity");
    (path, identity)
}

#[test]
fn a_held_folder_hinders_no_other_program() {
    let scratch = Scratch::new("held-hinders");
    let (path, identity) = made(&scratch, "app");
    let held = hold_folder(&path, identity).expect("held");
    let (inside, renamed) = (format!(r"{path}\a.txt"), format!(r"{path}\b.txt"));
    std::fs::write(&inside, b"a").unwrap();
    std::fs::rename(&inside, &renamed).unwrap();
    std::fs::remove_file(&renamed).unwrap();
    assert!(held.path_leads_here());
    let moved = scratch.path("moved");
    std::fs::rename(&path, &moved).expect("the folder itself can be renamed");
    assert!(!held.path_leads_here());
    std::fs::rename(&moved, &path).unwrap();
    assert!(held.path_leads_here(), "it is back");
    std::fs::remove_dir(&path).expect("and deleted");
    assert!(!held.path_leads_here());
}

/// What holding does hinder: the way to the folder keeps its names.
#[test]
fn a_folder_above_a_held_one_is_renamed_only_after_it() {
    let scratch = Scratch::new("held-above");
    let (above, _) = made(&scratch, "above");
    let (path, identity) = made(&scratch, r"above\app");
    let held = hold_folder(&path, identity).expect("held");
    let moved = scratch.path("moved");
    assert!(std::fs::rename(&above, &moved).is_err());
    drop(held);
    std::fs::rename(&above, &moved).expect("nothing keeps it any more");
}

#[test]
fn another_folder_at_the_path_is_not_the_held_one() {
    let scratch = Scratch::new("held-another");
    let (path, identity) = made(&scratch, "app");
    let held = hold_folder(&path, identity).expect("held");
    std::fs::rename(&path, scratch.path("moved")).unwrap();
    let (_, other) = made(&scratch, "app");
    assert!(!held.path_leads_here());
    assert!(hold_folder(&path, identity).is_none());
    assert!(hold_folder(&path, other).is_some());
}

#[test]
fn only_a_plain_folder_is_held() {
    let scratch = Scratch::new("held-plain");
    let file = scratch.path("a.txt");
    std::fs::write(&file, b"a").unwrap();
    assert!(hold_folder(&file, file_identity(&file).unwrap()).is_none());
    let (path, identity) = made(&scratch, "app");
    assert!(hold_folder(&scratch.path("nothing"), identity).is_none());
    assert!(hold_folder(&format!("{path}\0"), identity).is_none());
}

/// It stays the same object of the drive, so its identity does not tell.
#[test]
fn a_held_folder_that_was_made_a_link_in_its_place_is_not_there_any_more() {
    let mut scratch = Scratch::new("held-junction");
    let (path, identity) = made(&scratch, "app");
    made(&scratch, "elsewhere");
    let held = hold_folder(&path, identity).expect("held");
    assert!(held.path_leads_here());
    drop(scratch.junction_in_place("app", "elsewhere"));
    assert_eq!(file_identity(&path), Some(identity));
    assert!(!held.path_leads_here());
    assert!(hold_folder(&path, identity).is_none());
}

/// Such as one that a service keeps in step with another machine: it opens as a project.
#[test]
fn a_folder_with_a_mark_that_names_no_other_object_is_held() {
    let scratch = Scratch::new("held-marked");
    let (path, identity) = made(&scratch, "app");
    scratch.mark_in_place("app");
    let marked = crate::file_status(&path)
        .expect("it is asked")
        .expect("it is there");
    assert_ne!(marked.stamp.attributes & crate::REPARSE_POINT, 0);
    let held = hold_folder(&path, identity).expect("held");
    assert!(held.path_leads_here());
}

/// The file system and the kind of drive (`GetDriveTypeW`: 2 is removable, 3 fixed, 4 of another
/// machine, 5 a disc and 6 in memory), whatever this machine has.
#[test]
fn only_the_numbers_of_ntfs_on_a_drive_of_this_machine_last() {
    use windows::lasting;
    assert!(lasting(Some("NTFS"), Some(2)) && lasting(Some("NTFS"), Some(3)));
    for name in ["FAT32", "exFAT", "ReFS", "ntfs", ""] {
        assert!(!lasting(Some(name), Some(3)), "{name}");
    }
    for kind in [0, 1, 4, 5, 6] {
        assert!(!lasting(Some("NTFS"), Some(kind)), "{kind}");
    }
    assert!(!lasting(None, Some(3)) && !lasting(Some("NTFS"), None));
}

/// The scratch folder is on a drive of this machine; which file system it has is the machine's.
#[test]
fn the_drive_says_which_file_system_it_has() {
    let scratch = Scratch::new("held-drive");
    let (path, identity) = made(&scratch, "app");
    for path in [path, scratch.plain("app")] {
        let held = hold_folder(&path, identity).expect("held");
        let name = held.inner.file_system().expect("the drive has one");
        assert!(!name.is_empty());
        let drive = windows::drive_type(&WideString::path(&path).expect("a path"));
        assert!(matches!(drive, Some(2 | 3 | 6)), "{drive:?}");
        assert_eq!(held.numbers_last(), windows::lasting(Some(&name), drive));
    }
}
